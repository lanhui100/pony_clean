use super::*;

#[cfg(any(target_os = "windows", test))]
pub(super) fn lparam_screen_point(lparam: isize) -> POINT {
    let raw = lparam as i32;
    POINT {
        x: (raw as u16) as i16 as i32,
        y: ((raw >> 16) as u16) as i16 as i32,
    }
}

/// 读取胶囊窗口当前的形态/贴边方向（窗口属性）
#[cfg(target_os = "windows")]
pub(super) unsafe fn read_capsule_geometry(hwnd: isize) -> CapsuleGeometry {
    let form_prop: Vec<u16> = GEO_FORM_PROP.encode_utf16().collect();
    let edge_prop: Vec<u16> = GEO_EDGE_PROP.encode_utf16().collect();
    let form = match unsafe { GetPropW(hwnd, form_prop.as_ptr()) } {
        FORM_BAR => CapsuleForm::Bar,
        _ => CapsuleForm::Pill,
    };
    let edge = match unsafe { GetPropW(hwnd, edge_prop.as_ptr()) } {
        EDGE_BOTTOM => ScreenEdge::Bottom,
        EDGE_LEFT => ScreenEdge::Left,
        EDGE_RIGHT => ScreenEdge::Right,
        _ => ScreenEdge::Top,
    };
    CapsuleGeometry { form, edge }
}

/// 窗口逻辑尺寸：竖边（左/右）旋转为 56×192，横边为 192×56
#[cfg(any(target_os = "windows", test))]
pub(super) fn capsule_logical_size(edge: ScreenEdge) -> (i32, i32) {
    match edge {
        ScreenEdge::Left | ScreenEdge::Right => (CAPSULE_H_LOGICAL, CAPSULE_W_LOGICAL),
        _ => (CAPSULE_W_LOGICAL, CAPSULE_H_LOGICAL),
    }
}

/// 内容矩形（逻辑 px，相对窗口左上角）：胶囊居中，进度条贴边细条。
#[cfg(any(target_os = "windows", test))]
pub(super) fn capsule_content_logical(geo: CapsuleGeometry) -> (i32, i32, i32, i32) {
    let (lw, lh) = capsule_logical_size(geo.edge);
    match geo.form {
        CapsuleForm::Pill => {
            // 竖边（左/右）时胶囊旋转：宽高互换（40 宽 × 160 高）
            let (pw, ph) = match geo.edge {
                ScreenEdge::Left | ScreenEdge::Right => (PILL_H, PILL_W),
                _ => (PILL_W, PILL_H),
            };
            let x = (lw - pw) / 2;
            let y = (lh - ph) / 2;
            (x, y, pw, ph)
        }
        CapsuleForm::Bar => match geo.edge {
            ScreenEdge::Top => (0, 0, lw, STRIP_THICK),
            ScreenEdge::Bottom => (0, lh - STRIP_THICK, lw, STRIP_THICK),
            ScreenEdge::Left => (0, 0, STRIP_THICK, lh),
            ScreenEdge::Right => (lw - STRIP_THICK, 0, STRIP_THICK, lh),
        },
    }
}

/// 计算胶囊窗口内容矩形（物理像素，相对窗口客户区），按实际客户区与逻辑尺寸换算 DPR
#[cfg(target_os = "windows")]
pub(super) unsafe fn capsule_content_phys(
    hwnd: isize,
    geo: CapsuleGeometry,
) -> Option<(i32, i32, i32, i32)> {
    let mut cr = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { GetClientRect(hwnd, &mut cr) } == 0 {
        return None;
    }
    let phys_w = cr.right - cr.left;
    let phys_h = cr.bottom - cr.top;
    if phys_w <= 0 || phys_h <= 0 {
        return None;
    }
    let (lw, lh) = capsule_logical_size(geo.edge);
    let dpr_x = phys_w as f32 / lw as f32;
    let dpr_y = phys_h as f32 / lh as f32;
    let (lx, ly, cw, ch) = capsule_content_logical(geo);
    let x = (lx as f32 * dpr_x).round() as i32;
    let y = (ly as f32 * dpr_y).round() as i32;
    let w = (cw as f32 * dpr_x).round() as i32;
    let h = (ch as f32 * dpr_y).round() as i32;
    let x = x.max(0).min(phys_w);
    let y = y.max(0).min(phys_h);
    let w = w.min(phys_w - x);
    let h = h.min(phys_h - y);
    Some((x, y, w, h))
}

/// 构建单一形态的内容 Region（物理像素矩形 x/y/w/h）。
///
/// - Pill：四角半圆（悬浮胶囊），角椭圆直径取短边；
/// - Bar：**贴边侧两角方角、远端两角半圆**。贴边细条与屏幕边缘齐平，贴边侧
///   若仍是圆角，会在角落留下透明缺口（"翘边/被咬一口"的观感）。做法：以
///   基础圆角矩形为底，用覆盖贴边侧半边的矩形做 RGN_OR 并集填平该侧缺口。
///
/// 返回 GDI 区域句柄（0 表示失败）；中间产物已释放，最终句柄交由调用方处理。
#[cfg(target_os = "windows")]
pub(super) unsafe fn build_capsule_form_region(
    geo: CapsuleGeometry,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
) -> isize {
    // 两端半圆（胶囊/进度条）：角椭圆直径取短边，横竖排均正确
    let radius = w.min(h);
    let base = unsafe { CreateRoundRectRgn(x, y, x + w, y + h, radius, radius) };
    if base == 0 || geo.form == CapsuleForm::Pill {
        return base;
    }
    // Bar：贴边侧半边矩形（覆盖该侧两个圆角缺口）
    let (rx1, ry1, rx2, ry2) = match geo.edge {
        ScreenEdge::Bottom => (x, y + h / 2, x + w, y + h),
        ScreenEdge::Left => (x, y, x + w / 2, y + h),
        ScreenEdge::Right => (x + w / 2, y, x + w, y + h),
        ScreenEdge::Top => (x, y, x + w, y + h / 2),
    };
    let flat = unsafe { CreateRectRgn(rx1, ry1, rx2, ry2) };
    if flat == 0 {
        // 退化为基础圆角矩形（贴边缺口复现），记日志便于定位 GDI 资源问题
        eprintln!("[PonyClean] CreateRectRgn failed, bar falls back to full round corners");
        return base;
    }
    // MSDN：CombineRgn 失败返回 ERROR(0) 且目标区域内容未定义，必须弃用
    if unsafe { CombineRgn(base, base, flat, RGN_OR) } == 0 {
        unsafe {
            DeleteObject(base);
            DeleteObject(flat);
        }
        eprintln!("[PonyClean] CombineRgn failed building bar region");
        return 0;
    }
    unsafe { DeleteObject(flat) };
    base
}

/// 计算指定形态的内容 Region（按实际客户区换算物理像素）。失败返回 None。
#[cfg(target_os = "windows")]
pub(super) unsafe fn capsule_form_region(hwnd: isize, geo: CapsuleGeometry) -> Option<isize> {
    let (x, y, w, h) = (unsafe { capsule_content_phys(hwnd, geo) })?;
    if w <= 0 || h <= 0 {
        return None;
    }
    let region = unsafe { build_capsule_form_region(geo, x, y, w, h) };
    if region == 0 { None } else { Some(region) }
}

/// 为胶囊窗口应用与当前形态/贴边方向匹配的区域（点击穿透 + 形状裁剪）。
///
/// `transitioning=true` 时应用 **pill 与 bar 两形态 Region 的并集**：morph 动画
/// 期间原生 Region 尚未切到目标形态（SPEC-029 的延迟同步），若继续用旧形态
/// Region 裁剪，正在变形的内容会被旧轮廓啃出双曲率缺口、结束时再突变为目标
/// 形状（收缩时左右端尤其明显）。并集覆盖动画全程的扫掠区域，结束后由延迟
/// 同步切到目标形态的精确 Region。
///
/// 不加阴影外扩：阴影恒关（方案 A，取代 SPEC-036 方向化决策）——CS_DROPSHADOW
/// 为 tao 所有窗口共享的类样式，island 端显式开影会同步波及 capsule；CSS 圆角壳层
/// 无阴影边距，关闭原生投影可彻底消除并集/偏移 Region 上的错位投影与残影。
/// 开关经 set_native_shadow（共享类安全见其文档），样式变化由随后的
/// refresh_window_frame（SWP_FRAMECHANGED）一次生效。
/// 注意：SetWindowRgn 成功后 region 归系统所有，不得 DeleteObject。
#[cfg(target_os = "windows")]
pub(super) unsafe fn apply_capsule_region(hwnd: isize, transitioning: bool) {
    let geo = unsafe { read_capsule_geometry(hwnd) };
    let region = if transitioning {
        let pill_geo = CapsuleGeometry {
            form: CapsuleForm::Pill,
            edge: geo.edge,
        };
        let bar_geo = CapsuleGeometry {
            form: CapsuleForm::Bar,
            edge: geo.edge,
        };
        let Some(r_pill) = (unsafe { capsule_form_region(hwnd, pill_geo) }) else {
            return;
        };
        let Some(r_bar) = (unsafe { capsule_form_region(hwnd, bar_geo) }) else {
            unsafe { DeleteObject(r_pill) };
            return;
        };
        // MSDN：CombineRgn 失败返回 ERROR(0) 且目标区域内容未定义；
        // 此时保持当前 Region 不变（保留旧轮廓优于应用未定义区域）
        if unsafe { CombineRgn(r_pill, r_pill, r_bar, RGN_OR) } == 0 {
            unsafe {
                DeleteObject(r_pill);
                DeleteObject(r_bar);
            }
            eprintln!("[PonyClean] CombineRgn failed building transition union region");
            return;
        }
        unsafe { DeleteObject(r_bar) };
        r_pill
    } else {
        let Some(region) = (unsafe { capsule_form_region(hwnd, geo) }) else {
            return;
        };
        region
    };
    unsafe {
        // 成功后 region 归系统所有，不得删除；失败时所有权仍在调用方，
        // 必须释放，否则每次失败调用泄漏一个 GDI Region（reviewer P3-1）。
        // 失败后直接返回：旧 Region 配新阴影会撕裂（SPEC-036 变更 2），
        // 保持旧 Region + 旧阴影一致优于半更新。
        if SetWindowRgn(hwnd, region, 1) == 0 {
            DeleteObject(region);
            eprintln!("[PonyClean] SetWindowRgn failed, keeping previous region+shadow");
            return;
        }
        // 方案 A 恒关原生阴影：wants_shadow 恒 false，过渡/精确调用错序时
        // 影子恒为关，无跳变、无并集 Region 错位投影（见 set_native_shadow 文档）。
        let want_shadow = geo.form.wants_shadow();
        set_native_shadow(hwnd, want_shadow);
        // 阴影残留修复（用户反馈：收起为贴边条后右侧灰黑污迹持续存在）：
        // Region 缩小后必须强制 DWM 重投影 CS_DROPSHADOW。本窗口客户区吞掉
        // 整个窗口矩形（WM_NCCALCSIZE 返回 0），非客户区面积为零，
        // RedrawWindow(RDW_FRAME) 无框架可重绘、实测无法触发 DWM 更新；
        // SWP_FRAMECHANGED 强制 WM_NCCALCSIZE 往返（tao 样式刷新同路径），
        // DWM 据当前 Region 重建阴影，旧形态投影立即清除。
        refresh_window_frame(hwnd);
        // 兜底（reviewer P2-1）：仅精确 Region 同步路径补延迟二次刷新，
        // morph 起点（transitioning=true）不刷两次，避免投影先胀后缩的闪烁。
        if !transitioning {
            schedule_delayed_frame_refresh(hwnd);
        }
    }
}

#[cfg(target_os = "windows")]
pub(super) unsafe fn refresh_window_frame(hwnd: isize) {
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_FRAMECHANGED: u32 = 0x0020;
    let ok = unsafe {
        SetWindowPos(
            hwnd,
            0,
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )
    };
    if ok == 0 {
        // 失败时阴影残留会无声复现，留一行诊断便于远程定位（reviewer P3-1）
        eprintln!("[PonyClean] refresh_window_frame: SetWindowPos(FRAMECHANGED) failed");
    }
}

/// 精确 Region 同步后的延迟二次框架刷新兜底。
///
/// 个别 Windows 版本上 `SWP_FRAMECHANGED` 后 DWM 投影重建需要一次额外的
/// 框架事件才落地；此处 24ms 后幂等重放同一刷新（频率仅形态切换档位，
/// 开销可忽略）。跨线程操作窗口过程与 `main.rs` 的 +800ms 延迟
/// `strip_title_bar` 为同一先例，安全。
#[cfg(target_os = "windows")]
pub(super) fn schedule_delayed_frame_refresh(hwnd: isize) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(24));
        // 句柄失效/复用守卫（reviewer P3-1）：销毁后不再触碰
        if unsafe { IsWindow(hwnd) } == 0 {
            return;
        }
        unsafe { refresh_window_frame(hwnd) };
    });
}

pub struct EdgeCursorState {
    pub geo: Mutex<CapsuleGeometry>,
}

impl EdgeCursorState {
    pub fn new() -> Self {
        Self {
            geo: Mutex::new(CapsuleGeometry::default()),
        }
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

/// 为 island 窗口应用**方角**区域：整个窗口矩形（面板=窗口）。
///
/// SPEC-029 终版（用户裁决）：SWCA Acrylic 是窗口级效果、铺满整个方形窗口且
/// 不被 Region 裁剪——若 Region/CSS 用圆角，四角必然露出底层 SWCA 的直角毛玻璃
/// （"两层不重叠"）。故面板采用**方角毛玻璃**：Region 方角 = SWCA 方角 = CSS
/// 方角，四角彻底一致、无分层。阴影由原生 DWM（CS_DROPSHADOW）按方角 Region 投影。
#[cfg(target_os = "windows")]
pub(super) unsafe fn apply_island_region(hwnd: isize) {
    let mut cr = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    if unsafe { GetClientRect(hwnd, &mut cr) } == 0 {
        return;
    }
    let phys_w = cr.right - cr.left;
    let phys_h = cr.bottom - cr.top;
    if phys_w <= 0 || phys_h <= 0 {
        return;
    }
    // 方角：椭圆直径 0 = 矩形区域（四角与 SWCA 直角一致，无分层）
    let region = unsafe { CreateRoundRectRgn(0, 0, phys_w, phys_h, 0, 0) };
    if region != 0 {
        unsafe {
            // 失败时 region 所有权仍在调用方：释放 + 返回，与 apply_capsule_region
            // 对称（SPEC-036 A-P3-1），避免旧 Region 配新阴影撕裂。
            if SetWindowRgn(hwnd, region, 1) == 0 {
                DeleteObject(region);
                eprintln!("[PonyClean] SetWindowRgn failed for island, keeping previous region");
                return;
            }
            // 同 apply_capsule_region：SWP_FRAMECHANGED 强制 DWM 按 Region
            // 重投影阴影，避免概要态⇄展开态高度切换后残留旧投影。
            refresh_window_frame(hwnd);
        }
    }
}

// ─── WM_NCHITTEST subclass ───

/// Window subclass procedure that handles WM_NCHITTEST.
/// The actual click-through behavior is provided by SetWindowRgn. Returning
/// HTNOWHERE here is only a defensive fallback for stale or failed regions.
#[cfg(target_os = "windows")]
unsafe extern "system" fn hit_test_subclass(
    hwnd: isize,
    msg: u32,
    wparam: usize,
    lparam: isize,
    _u_id: usize,
    _dw_ref: usize,
) -> isize {
    const WM_NCHITTEST: u32 = 0x0084;
    const WM_NCCALCSIZE: u32 = 0x0083;
    const WM_NCACTIVATE: u32 = 0x0086;
    const WM_NCPAINT: u32 = 0x0085;
    const WM_ERASEBKGND: u32 = 0x0014;
    const HTCLIENT: isize = 1;
    // HTNOWHERE silently drops the click without passing it through. Do not rely
    // on it for click-through; SetWindowRgn must match the visible surface.
    // Using HTTRANSPARENT would trigger Windows 11 to show a title-bar
    // preview on always-on-top windows when they lose focus.
    const HTNOWHERE: isize = -2;

    // Prevent Windows from painting the default window background.
    // Without this, the OS fills the window with the class background
    // brush (typically gray/white), which shows through the transparent
    // WebView2 corners.
    if msg == WM_ERASEBKGND {
        return 1;
    }

    // WM_NCACTIVATE：阻止激活/失焦时 DWM 绘制标题栏激活态
    if msg == WM_NCACTIVATE {
        return 1;
    }

    // WM_NCPAINT：阻止非客户区（标题栏/边框）绘制
    if msg == WM_NCPAINT {
        return 0;
    }

    // WM_NCCALCSIZE = 0：客户区覆盖整个窗口（含标题栏区域）。
    // 保留 WS_CAPTION 样式位（Win11 上 SWCA Acrylic 依赖它生效），
    // 但通过让客户区吞掉非客户区，系统标题栏在视觉上完全隐藏。
    if msg == WM_NCCALCSIZE {
        return 0;
    }

    if msg == WM_NCHITTEST {
        // Get current hit-test mode
        let prop_name: Vec<u16> = HT_MODE_PROP.encode_utf16().collect();
        let mode = unsafe { GetPropW(hwnd, prop_name.as_ptr()) };

        if mode == HT_MODE_FULL {
            return HTCLIENT;
        }

        // Capsule mode: only the content rect (pill / edge strip) is interactive.
        // The rest of the window is click-through thanks to SetWindowRgn.
        let geo = unsafe { read_capsule_geometry(hwnd) };
        let Some((x, y, w, h)) = (unsafe { capsule_content_phys(hwnd, geo) }) else {
            return unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
        };
        let mut pt = lparam_screen_point(lparam);
        if unsafe { ScreenToClient(hwnd, &mut pt) } == 0 {
            return unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) };
        }
        if pt.x >= x && pt.x < x + w && pt.y >= y && pt.y < y + h {
            return HTCLIENT;
        }
        return HTNOWHERE;
    }

    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

/// 设置原生 Windows 阴影（CS_DROPSHADOW 类样式）开/关（幂等，变化时记日志）。
///
/// 方案 A（2026-10-11）：阴影恒关。tao 默认所有窗口共享同一窗口类
/// （tauri-runtime-wry 未覆写 window_classname），CS_DROPSHADOW 是进程级一位——
/// island 端显式开影会同步波及 capsule 窗口，DWM 按（并集/偏移）Region 投影即
/// 表现为胶囊态与磁吸进度条态的错位边框/阴影。CSS 圆角壳层用不透明渐变色绘制
/// 实体且无阴影边距，关闭原生投影视觉零损失。所有调用点恒传 false；本函数仅
/// 保留幂等关闭能力，作为未来如需恢复阴影时仅改一处的钩子。
///
/// 类样式变化后需 SWP_FRAMECHANGED 才能生效，由调用方 refresh_window_frame 覆盖。
#[cfg(target_os = "windows")]
pub(super) unsafe fn set_native_shadow(hwnd: isize, enable: bool) {
    const GCLP_STYLE: i32 = -26;
    const CS_DROPSHADOW: isize = 0x0002_0000;
    let style = unsafe { GetClassLongPtrW(hwnd, GCLP_STYLE) };
    let new_style = if enable {
        style | CS_DROPSHADOW
    } else {
        style & !CS_DROPSHADOW
    };
    if new_style != style {
        unsafe {
            SetClassLongPtrW(hwnd, GCLP_STYLE, new_style);
        }
        eprintln!(
            "[PonyClean] native shadow {}",
            if enable { "enabled" } else { "disabled" }
        );
    }
}

/// Prepare the floating windows for transparent, borderless rendering.
///
/// 面板即窗口（SPEC-029 二次修订）：无阴影边距，CSS 面板占满窗口；毛玻璃由
/// 窗口级 SWCA Acrylic（apply_island_vibrancy）铺满整个窗口（不被 Region 裁剪），
/// 因此窗口尺寸 = 面板尺寸、无外圈直角毛玻璃。圆角 Region + CSS 圆角壳层对齐；
/// 原生 CS_DROPSHADOW 恒关闭（方案 A：共享窗口类样式，开启会波及 capsule，见 set_native_shadow 文档）。
#[cfg(target_os = "windows")]
pub fn install_hit_test_subclass(app: &AppHandle) -> Result<(), String> {
    // 胶囊窗口：命中/裁剪区域由 set_capsule_geometry 按形态+贴边动态维护，
    // 这里只安装 subclass 并设置默认几何（胶囊/顶边）。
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
            let form_prop: Vec<u16> = GEO_FORM_PROP.encode_utf16().collect();
            SetPropW(hwnd, form_prop.as_ptr(), FORM_PILL);
            let edge_prop: Vec<u16> = GEO_EDGE_PROP.encode_utf16().collect();
            SetPropW(hwnd, edge_prop.as_ptr(), EDGE_TOP);

            remove_dwm_border(hwnd);
            strip_title_bar(hwnd);

            const GWL_EXSTYLE: i32 = -20;
            const WS_EX_TOOLWINDOW: isize = 0x00000080;
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            if (ex_style & WS_EX_TOOLWINDOW) == 0 {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style | WS_EX_TOOLWINDOW);
            }

            // 胶囊窗口默认不开启原生阴影（方案 A：无阴影极简贴合）
            set_native_shadow(hwnd, false);
            apply_capsule_region(hwnd, false);
            eprintln!("[PonyClean] Prepared floating window: capsule");
        }
    }

    // island 窗口：整窗圆角（16px）区域，命中区域为全窗口，无原生阴影
    // （方案 A：CS_DROPSHADOW 为共享类样式，任何窗口开启都会影响 capsule，恒关闭）
    for label in ["island"] {
        if let Some(window) = app.get_webview_window(label) {
            let _ = window.set_decorations(false);
            let _ = window.set_effects(None);
        }

        let Some(hwnd) = get_hwnd_for_label(app, label) else {
            continue;
        };

        unsafe {
            if SetWindowSubclass(hwnd, hit_test_subclass as SUBCLASSPROC, 0, 0) == 0 {
                return Err(format!("SetWindowSubclass failed for {label}"));
            }
            let prop_name: Vec<u16> = HT_MODE_PROP.encode_utf16().collect();
            SetPropW(hwnd, prop_name.as_ptr(), HT_MODE_FULL);

            remove_dwm_border(hwnd);
            strip_title_bar(hwnd);

            const GWL_EXSTYLE: i32 = -20;
            const WS_EX_TOOLWINDOW: isize = 0x00000080;
            let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            if (ex_style & WS_EX_TOOLWINDOW) == 0 {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex_style | WS_EX_TOOLWINDOW);
            }

            // 方案 A：island 亦不开启原生阴影（共享类安全，恒关闭）
            set_native_shadow(hwnd, false);
            apply_island_region(hwnd);
            eprintln!("[PonyClean] Prepared floating window: {label}");
        }
    }

    Ok(())
}

/// 彻底移除窗口标题栏（样式位 + DWM 渲染策略）。
///
/// 组合拳（社区验证的完整方案）：
/// 1. 移除 WS_CAPTION 样式位（标题栏的样式基础）
/// 2. DWMWA_NCRENDERING_POLICY = DISABLED（DWM 不渲染非客户区）
/// 3. SWP_FRAMECHANGED 触发框架重算
///
/// 视觉拦截由 subclass 的 WM_NCACTIVATE / WM_NCPAINT / WM_NCCALCSIZE 负责。
#[cfg(target_os = "windows")]
pub unsafe fn strip_title_bar(hwnd: isize) {
    const GWL_STYLE: i32 = -16;
    const WS_CAPTION: isize = 0x00C00000;
    const WS_THICKFRAME: isize = 0x00040000;
    const WS_SYSMENU: isize = 0x00080000;
    const WS_MINIMIZEBOX: isize = 0x00020000;
    const WS_MAXIMIZEBOX: isize = 0x00010000;
    let style = unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
    let new_style =
        style & !(WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX);
    if new_style != style {
        unsafe { SetWindowLongPtrW(hwnd, GWL_STYLE, new_style) };
        const SWP_FRAMECHANGED: u32 = 0x0020;
        const SWP_NOMOVE: u32 = 0x0002;
        const SWP_NOSIZE: u32 = 0x0001;
        const SWP_NOZORDER: u32 = 0x0004;
        unsafe {
            SetWindowPos(
                hwnd,
                0,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
            );
        }
    }
}

/// Use DwmSetWindowAttribute to make the window border transparent.
#[cfg(target_os = "windows")]
pub(super) unsafe fn remove_dwm_border(hwnd: isize) {
    const DWMWA_COLOR_NONE: u32 = 0xFFFFFFFE;

    // DWMWA_BORDER_COLOR = 34 — suppress the DWM frame border.
    const DWMWA_BORDER_COLOR: u32 = 34;
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &DWMWA_COLOR_NONE as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }

    // DWMWA_CAPTION_COLOR = 35 — keep any cached caption repaint dark.
    const DWMWA_CAPTION_COLOR: u32 = 35;
    let caption_color: u32 = 0x00000000;
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            &caption_color as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }

    // DWMWA_USE_IMMERSIVE_DARK_MODE = 20
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    let dark_mode: i32 = 1;
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &dark_mode as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }

    // DWMWA_NCRENDERING_POLICY = 2 — DWM 不渲染非客户区（标题栏/边框）。
    // 这是无边框窗口隐藏标题栏的标准开关：WM_NCCALCSIZE 返回值被 Win11 DWM
    // 忽略，必须显式禁用非客户区渲染。WS_CAPTION 样式位保留（SWCA Acrylic 依赖）。
    const DWMWA_NCRENDERING_POLICY: u32 = 2;
    const DWMNCRP_DISABLED: i32 = 2;
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_NCRENDERING_POLICY,
            &DWMNCRP_DISABLED as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn install_hit_test_subclass(_app: &AppHandle) -> Result<(), String> {
    Ok(())
}
