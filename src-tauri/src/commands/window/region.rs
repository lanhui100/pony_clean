use super::*;

#[cfg(any(target_os = "windows", test))]
pub(super) fn lparam_screen_point(lparam: isize) -> POINT {
    let raw = lparam as i32;
    POINT {
        x: (raw as u16) as i16 as i32,
        y: ((raw >> 16) as u16) as i16 as i32,
    }
}

/// 将 `capsule` 透明画布内的逻辑内容矩形（CSS px）按指定逻辑画布尺寸与当前客户区物理尺寸
/// 转换为物理像素矩形，并钳制在客户区边界内，供 `WM_NCHITTEST` 与跨进程穿透监听进行精确命中判定。
#[cfg(any(target_os = "windows", test))]
pub(super) fn logical_rect_to_phys_with_canvas(
    rect: LogicalRect,
    canvas_w: f64,
    canvas_h: f64,
    client_w: i32,
    client_h: i32,
) -> Option<PhysicalRect> {
    if client_w <= 0
        || client_h <= 0
        || !canvas_w.is_finite()
        || !canvas_h.is_finite()
        || canvas_w <= 0.0
        || canvas_h <= 0.0
    {
        return None;
    }
    let dpr_x = client_w as f64 / canvas_w;
    let dpr_y = client_h as f64 / canvas_h;
    let raw_x = (rect.x * dpr_x).round() as i32;
    let raw_y = (rect.y * dpr_y).round() as i32;
    let raw_w = (rect.w.max(0.0) * dpr_x).round() as i32;
    let raw_h = (rect.h.max(0.0) * dpr_y).round() as i32;

    let x = raw_x.clamp(0, client_w);
    let y = raw_y.clamp(0, client_h);
    let w = raw_w.clamp(0, client_w - x);
    let h = raw_h.clamp(0, client_h - y);

    Some(PhysicalRect { x, y, w, h })
}

/// 按默认顶边画布尺寸（420×72）转换逻辑内容矩形。
#[cfg(any(target_os = "windows", test))]
#[allow(dead_code)]
pub(super) fn logical_rect_to_phys(
    rect: LogicalRect,
    client_w: i32,
    client_h: i32,
) -> Option<PhysicalRect> {
    logical_rect_to_phys_with_canvas(
        rect,
        CAPSULE_CANVAS_W as f64,
        CAPSULE_CANVAS_H as f64,
        client_w,
        client_h,
    )
}

/// 判断客户区物理坐标点是否命中内容矩形。
#[cfg(any(target_os = "windows", test))]
pub(super) fn hit_test_point(pt: POINT, rect: PhysicalRect) -> bool {
    rect.w > 0
        && rect.h > 0
        && pt.x >= rect.x
        && pt.x < rect.x.saturating_add(rect.w)
        && pt.y >= rect.y
        && pt.y < rect.y.saturating_add(rect.h)
}

/// 计算当前帧 `capsule` 窗口是否应处于跨进程点击穿透态（`true` = 穿透，`false` = 交互）。
///
/// 规则：
/// - **拖动防脱手**：当 `dragging == true`，或当前处于交互态（`!currently_passthrough`）且
///   鼠标左键按下（`lbutton_down == true`）时，强制返回 `false`（保持交互态），防止高速拖动脱手。
/// - **滞回防丢 `mouseleave`**：
///   - 当前为穿透态（`currently_passthrough == true`）时，光标进入精确 `rect` 即切回交互态（`false`）；
///   - 当前为交互态（`currently_passthrough == false`）时，光标移出 `rect` 外扩 `exit_margin_px` 后才切回穿透态（`true`），
///     确保前端 DOM 稳定收到 `mouseleave` 事件、悬停快捷条不会卡死不收起。
#[cfg(any(target_os = "windows", test))]
pub(super) fn decide_clickthrough(
    pt: POINT,
    rect: PhysicalRect,
    currently_passthrough: bool,
    dragging: bool,
    lbutton_down: bool,
    exit_margin_px: i32,
) -> bool {
    if dragging || (!currently_passthrough && lbutton_down) {
        return false;
    }
    if currently_passthrough && lbutton_down {
        return true;
    }

    if currently_passthrough {
        !hit_test_point(pt, rect)
    } else {
        if rect.w <= 0 || rect.h <= 0 {
            return true;
        }
        let margin = exit_margin_px.max(0);
        let expanded = PhysicalRect {
            x: rect.x.saturating_sub(margin),
            y: rect.y.saturating_sub(margin),
            w: rect.w.saturating_add(margin.saturating_mul(2)),
            h: rect.h.saturating_add(margin.saturating_mul(2)),
        };
        !hit_test_point(pt, expanded)
    }
}

/// 灵动岛窗口状态（保存前端上报的最新逻辑内容命中矩形、逻辑画布尺寸与拖动锁定状态）。
pub struct EdgeCursorState {
    pub hit_rect: Mutex<LogicalRect>,
    pub canvas_size: Mutex<(f64, f64)>,
    pub dragging: Arc<AtomicBool>,
}

impl EdgeCursorState {
    pub fn new() -> Self {
        Self {
            hit_rect: Mutex::new(DEFAULT_CAPSULE_HIT_RECT),
            canvas_size: Mutex::new((CAPSULE_CANVAS_W as f64, CAPSULE_CANVAS_H as f64)),
            dragging: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl Default for EdgeCursorState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_os = "windows")]
pub(super) fn get_hwnd(app: &AppHandle) -> Option<isize> {
    get_hwnd_for_label(app, "capsule")
}

#[cfg(target_os = "windows")]
pub fn get_hwnd_for_label(app: &AppHandle, label: &str) -> Option<isize> {
    let window = app.get_webview_window(label)?;
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get()),
        _ => None,
    }
}

/// 将当前逻辑画布宽高写入 `capsule` 窗口属性，供跨进程穿透监听线程无锁换算 DPI。
#[cfg(target_os = "windows")]
pub(super) unsafe fn store_capsule_canvas_size_prop(hwnd: isize, canvas_w: f64, canvas_h: f64) {
    let prop_w: Vec<u16> = CANVAS_LOGICAL_W_PROP.encode_utf16().collect();
    let prop_h: Vec<u16> = CANVAS_LOGICAL_H_PROP.encode_utf16().collect();
    unsafe {
        SetPropW(hwnd, prop_w.as_ptr(), canvas_w.round().max(1.0) as isize);
        SetPropW(hwnd, prop_h.as_ptr(), canvas_h.round().max(1.0) as isize);
    }
}

/// 读取 `capsule` 窗口当前逻辑画布宽高；若未设置则返回默认顶边画布尺寸（420×72）。
#[cfg(target_os = "windows")]
unsafe fn read_capsule_canvas_size_prop(hwnd: isize) -> (f64, f64) {
    let prop_w: Vec<u16> = CANVAS_LOGICAL_W_PROP.encode_utf16().collect();
    let prop_h: Vec<u16> = CANVAS_LOGICAL_H_PROP.encode_utf16().collect();
    let w = unsafe { GetPropW(hwnd, prop_w.as_ptr()) } as i32;
    let h = unsafe { GetPropW(hwnd, prop_h.as_ptr()) } as i32;
    if w > 0 && h > 0 {
        (w as f64, h as f64)
    } else {
        (CAPSULE_CANVAS_W as f64, CAPSULE_CANVAS_H as f64)
    }
}

/// 将物理像素命中矩形写入 `capsule` 窗口属性，供 `WM_NCHITTEST` 与穿透监听无锁读取。
#[cfg(target_os = "windows")]
pub(super) unsafe fn store_capsule_hit_rect_phys(hwnd: isize, rect: PhysicalRect) {
    let prop_x: Vec<u16> = HIT_RECT_X_PROP.encode_utf16().collect();
    let prop_y: Vec<u16> = HIT_RECT_Y_PROP.encode_utf16().collect();
    let prop_w: Vec<u16> = HIT_RECT_W_PROP.encode_utf16().collect();
    let prop_h: Vec<u16> = HIT_RECT_H_PROP.encode_utf16().collect();
    let prop_ready: Vec<u16> = HIT_RECT_READY_PROP.encode_utf16().collect();
    unsafe {
        SetPropW(hwnd, prop_x.as_ptr(), rect.x as isize);
        SetPropW(hwnd, prop_y.as_ptr(), rect.y as isize);
        SetPropW(hwnd, prop_w.as_ptr(), rect.w as isize);
        SetPropW(hwnd, prop_h.as_ptr(), rect.h as isize);
        SetPropW(hwnd, prop_ready.as_ptr(), 1);
    }
}

/// 读取 `capsule` 窗口当前物理命中矩形；若前端尚未上报则按当前客户区换算默认 `compact` 矩形。
#[cfg(target_os = "windows")]
unsafe fn read_capsule_hit_rect_phys(hwnd: isize) -> Option<PhysicalRect> {
    let prop_ready: Vec<u16> = HIT_RECT_READY_PROP.encode_utf16().collect();
    if unsafe { GetPropW(hwnd, prop_ready.as_ptr()) } != 0 {
        let prop_x: Vec<u16> = HIT_RECT_X_PROP.encode_utf16().collect();
        let prop_y: Vec<u16> = HIT_RECT_Y_PROP.encode_utf16().collect();
        let prop_w: Vec<u16> = HIT_RECT_W_PROP.encode_utf16().collect();
        let prop_h: Vec<u16> = HIT_RECT_H_PROP.encode_utf16().collect();
        return Some(PhysicalRect {
            x: unsafe { GetPropW(hwnd, prop_x.as_ptr()) } as i32,
            y: unsafe { GetPropW(hwnd, prop_y.as_ptr()) } as i32,
            w: unsafe { GetPropW(hwnd, prop_w.as_ptr()) } as i32,
            h: unsafe { GetPropW(hwnd, prop_h.as_ptr()) } as i32,
        });
    }

    let mut cr = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { GetClientRect(hwnd, &mut cr) } == 0 {
        return None;
    }
    let (canvas_w, canvas_h) = unsafe { read_capsule_canvas_size_prop(hwnd) };
    logical_rect_to_phys_with_canvas(
        DEFAULT_CAPSULE_HIT_RECT,
        canvas_w,
        canvas_h,
        cr.right - cr.left,
        cr.bottom - cr.top,
    )
}

/// 按当前 `capsule` 客户区物理尺寸与逻辑画布尺寸应用逻辑内容命中矩形。
#[cfg(target_os = "windows")]
pub(super) unsafe fn apply_capsule_hit_rect(
    hwnd: isize,
    logical: LogicalRect,
    canvas_w: f64,
    canvas_h: f64,
) -> Result<(), String> {
    let mut cr = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { GetClientRect(hwnd, &mut cr) } == 0 {
        return Err("GetClientRect failed for capsule".into());
    }
    let phys = logical_rect_to_phys_with_canvas(
        logical,
        canvas_w,
        canvas_h,
        cr.right - cr.left,
        cr.bottom - cr.top,
    )
    .ok_or("capsule client rect is empty")?;
    unsafe {
        store_capsule_canvas_size_prop(hwnd, canvas_w, canvas_h);
        store_capsule_hit_rect_phys(hwnd, phys);
    }
    Ok(())
}

/// 原子设置 `capsule` 窗口的物理位置与尺寸，并同步更新逻辑画布尺寸与物理命中矩形（零闪烁、零竞态）。
#[cfg(target_os = "windows")]
pub(super) unsafe fn apply_capsule_bounds_win32(
    hwnd: isize,
    x: i32,
    y: i32,
    phys_w: i32,
    phys_h: i32,
    canvas_w: f64,
    canvas_h: f64,
    logical_hit: LogicalRect,
) -> Result<(), String> {
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    if unsafe {
        SetWindowPos(
            hwnd,
            0,
            x,
            y,
            phys_w,
            phys_h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    } == 0
    {
        return Err("SetWindowPos failed for capsule".into());
    }
    let phys = logical_rect_to_phys_with_canvas(logical_hit, canvas_w, canvas_h, phys_w, phys_h)
        .ok_or("capsule bounds are empty")?;
    unsafe {
        store_capsule_canvas_size_prop(hwnd, canvas_w, canvas_h);
        store_capsule_hit_rect_phys(hwnd, phys);
    }
    Ok(())
}

/// 启动 `capsule` 透明画布跨进程动态点击穿透监听线程（每 25ms 轮询一次）。
///
/// 通过 Tauri 原生 `set_ignore_cursor_events` 边沿触发切换穿透态，绝不手动强加
/// `WS_EX_LAYERED` 破坏 WebView2 DirectComposition 透明渲染。
#[cfg(target_os = "windows")]
fn spawn_capsule_clickthrough_watcher(app: &AppHandle, hwnd: isize) {
    const POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(25);
    const EXIT_MARGIN_LOGICAL_PX: f64 = 6.0;
    const VK_LBUTTON: i32 = 0x01;

    let Some(capsule_window) = app.get_webview_window("capsule") else {
        return;
    };
    let dragging = app.state::<EdgeCursorState>().dragging.clone();

    // 启动初始态设为穿透，防止刚启动时透明画布两侧挡住下层桌面/应用
    let _ = capsule_window.set_ignore_cursor_events(true);

    let spawn_res = std::thread::Builder::new()
        .name("capsule-clickthrough".into())
        .spawn(move || {
            let mut passthrough = true;

            loop {
                std::thread::sleep(POLL_INTERVAL);

                if unsafe { IsWindow(hwnd) } == 0 {
                    break;
                }

                if unsafe { IsWindowVisible(hwnd) } == 0 {
                    if !passthrough {
                        passthrough = true;
                        let _ = capsule_window.set_ignore_cursor_events(true);
                    }
                    continue;
                }

                let Some(rect) = (unsafe { read_capsule_hit_rect_phys(hwnd) }) else {
                    continue;
                };

                let mut pt = POINT { x: 0, y: 0 };
                if unsafe { GetCursorPos(&mut pt) } == 0 {
                    continue;
                }
                if unsafe { ScreenToClient(hwnd, &mut pt) } == 0 {
                    continue;
                }

                let mut cr = RECT {
                    left: 0,
                    top: 0,
                    right: 0,
                    bottom: 0,
                };
                let (canvas_w, _) = unsafe { read_capsule_canvas_size_prop(hwnd) };
                let exit_margin_px =
                    if unsafe { GetClientRect(hwnd, &mut cr) } != 0 && (cr.right - cr.left) > 0 {
                        let dpr = (cr.right - cr.left) as f64 / canvas_w;
                        (EXIT_MARGIN_LOGICAL_PX * dpr).round().max(1.0) as i32
                    } else {
                        EXIT_MARGIN_LOGICAL_PX as i32
                    };

                let is_dragging = dragging.load(Ordering::Acquire);
                // 最高位 0x8000 为 1（i16 < 0）表示左键当前按下
                let lbutton_down = unsafe { GetAsyncKeyState(VK_LBUTTON) } < 0;

                let should_passthrough = decide_clickthrough(
                    pt,
                    rect,
                    passthrough,
                    is_dragging,
                    lbutton_down,
                    exit_margin_px,
                );

                if should_passthrough != passthrough {
                    passthrough = should_passthrough;
                    let _ = capsule_window.set_ignore_cursor_events(should_passthrough);
                }
            }
        });

    if let Err(e) = spawn_res {
        eprintln!("[PonyClean] Failed to spawn capsule-clickthrough thread: {e}");
    }
}

// ─── WM_NCHITTEST subclass（零 SetWindowRgn / 零 CS_DROPSHADOW） ───

/// 窗口子类化过程：
/// - `capsule`：命中前端上报的内容矩形返回 `HTCLIENT`，其余透明画布返回 `HTTRANSPARENT` 穿透点击。
/// - `island`（控制中心）：全客户区返回 `HTCLIENT`，保留 Win11 原生 DWM 圆角与材质。
#[cfg(target_os = "windows")]
unsafe extern "system" fn hit_test_subclass(
    hwnd: isize,
    msg: u32,
    wparam: usize,
    lparam: isize,
    _u_id: usize,
    _dw_ref: usize,
) -> isize {
    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_NCCALCSIZE: u32 = 0x0083;
    const WM_NCHITTEST: u32 = 0x0084;
    const WM_NCPAINT: u32 = 0x0085;
    const WM_NCACTIVATE: u32 = 0x0086;
    const HTCLIENT: isize = 1;
    const HTTRANSPARENT: isize = -1;

    if msg == WM_ERASEBKGND {
        return 1;
    }

    if msg == WM_NCACTIVATE {
        return 1;
    }

    if msg == WM_NCPAINT {
        return 0;
    }

    // 客户区吞掉非客户区，彻底隐藏系统标题栏；Win11 上 DWM 仍可按
    // DWMWA_WINDOW_CORNER_PREFERENCE 与 DWMWA_SYSTEMBACKDROP_TYPE 渲染原生圆角与材质。
    if msg == WM_NCCALCSIZE {
        return 0;
    }

    if msg == WM_NCHITTEST {
        let prop_name: Vec<u16> = HT_MODE_PROP.encode_utf16().collect();
        let mode = unsafe { GetPropW(hwnd, prop_name.as_ptr()) };

        if mode == HT_MODE_FULL {
            return HTCLIENT;
        }

        let Some(rect) = (unsafe { read_capsule_hit_rect_phys(hwnd) }) else {
            return HTTRANSPARENT;
        };
        let mut pt = lparam_screen_point(lparam);
        if unsafe { ScreenToClient(hwnd, &mut pt) } == 0 {
            return unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
        }
        if hit_test_point(pt, rect) {
            return HTCLIENT;
        }
        return HTTRANSPARENT;
    }

    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// 初始化悬浮窗口（双层差异化渲染：纯透明灵动岛画布 + Win11 原生 Fluent 2 控制中心）。
#[cfg(target_os = "windows")]
pub fn install_hit_test_subclass(app: &AppHandle) -> Result<(), String> {
    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_TOOLWINDOW: isize = 0x0000_0080;

    // 1. 灵动岛（capsule）：纯透明动态画布（顶边 420×72 / 侧边 360×140），零 SetWindowRgn、零原生阴影、动态跨进程点击穿透
    if let Some(window) = app.get_webview_window("capsule") {
        let _ = window.set_decorations(false);
        let _ = window.set_effects(None);
    }
    if let Some(hwnd) = get_hwnd_for_label(app, "capsule") {
        unsafe {
            if SetWindowSubclass(hwnd, hit_test_subclass as SUBCLASSPROC, 0, 0) == 0 {
                return Err("SetWindowSubclass failed for capsule".into());
            }
            let prop_name: Vec<u16> = HT_MODE_PROP.encode_utf16().collect();
            SetPropW(hwnd, prop_name.as_ptr(), HT_MODE_CAPSULE);

            remove_capsule_dwm_chrome(hwnd);
            strip_title_bar(hwnd);

            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            if (ex_style & WS_EX_TOOLWINDOW) == 0 {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style | WS_EX_TOOLWINDOW);
            }

            let _ = apply_capsule_hit_rect(
                hwnd,
                DEFAULT_CAPSULE_HIT_RECT,
                CAPSULE_CANVAS_W as f64,
                CAPSULE_CANVAS_H as f64,
            );
            eprintln!("[PonyClean] Prepared dynamic island canvas: capsule");
        }
        spawn_capsule_clickthrough_watcher(app, hwnd);
    }

    // 2. 控制中心（island）：460×560，保留 DWM 非客户区合成能力以启用 Win11 原生圆角 + Acrylic/Mica
    if let Some(window) = app.get_webview_window("island") {
        let _ = window.set_decorations(false);
        let _ = window.set_effects(None);
    }
    if let Some(hwnd) = get_hwnd_for_label(app, "island") {
        unsafe {
            if SetWindowSubclass(hwnd, hit_test_subclass as SUBCLASSPROC, 0, 0) == 0 {
                return Err("SetWindowSubclass failed for island".into());
            }
            let prop_name: Vec<u16> = HT_MODE_PROP.encode_utf16().collect();
            SetPropW(hwnd, prop_name.as_ptr(), HT_MODE_FULL);

            strip_title_bar(hwnd);

            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            if (ex_style & WS_EX_TOOLWINDOW) == 0 {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style | WS_EX_TOOLWINDOW);
            }

            eprintln!("[PonyClean] Prepared Fluent 2 control center: island");
        }
    }

    Ok(())
}

/// 移除窗口标题栏相关样式位并触发框架重算。
#[cfg(target_os = "windows")]
pub unsafe fn strip_title_bar(hwnd: isize) {
    const GWL_STYLE: i32 = -16;
    const WS_CAPTION: isize = 0x00C0_0000;
    const WS_THICKFRAME: isize = 0x0004_0000;
    const WS_SYSMENU: isize = 0x0008_0000;
    const WS_MINIMIZEBOX: isize = 0x0002_0000;
    const WS_MAXIMIZEBOX: isize = 0x0001_0000;
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
    let new_style =
        style & !(WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX);
    if new_style != style {
        unsafe { SetWindowLongPtrW(hwnd, GWL_STYLE, new_style) };
        const SWP_FRAMECHANGED: u32 = 0x0020;
        const SWP_NOMOVE: u32 = 0x0002;
        const SWP_NOSIZE: u32 = 0x0001;
        const SWP_NOZORDER: u32 = 0x0004;
        const SWP_NOACTIVATE: u32 = 0x0010;
        unsafe {
            SetWindowPos(
                hwnd,
                0,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

/// 仅用于 `capsule` 纯透明画布：彻底关闭 DWM 边框与非客户区投影，避免画布矩形出现隐形边线。
#[cfg(target_os = "windows")]
unsafe fn remove_capsule_dwm_chrome(hwnd: isize) {
    const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
    const DWMWA_BORDER_COLOR: u32 = 34;
    const DWMWA_CAPTION_COLOR: u32 = 35;
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_NCRENDERING_POLICY: u32 = 2;
    const DWMNCRP_DISABLED: i32 = 2;

    let caption_color: u32 = 0x0000_0000;
    let dark_mode: i32 = 1;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &DWMWA_COLOR_NONE as *const u32 as *const std::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            &caption_color as *const u32 as *const std::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_mode as *const i32 as *const std::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            &DWMNCRP_DISABLED as *const i32 as *const std::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn install_hit_test_subclass(_app: &AppHandle) -> Result<(), String> {
    Ok(())
}
