use super::*;

/// 更新胶囊窗口的形态（胶囊/进度条）与贴边方向，并同步原生圆角区域与命中区域。
///
/// 当前产品仅支持**顶部贴边**（前端恒传 edge="top"）；枚举保留 left/right/bottom
/// 仅为未来扩展预留。胶囊窗口物理尺寸恒定（resizable:false，无任何 setSize 路径），
/// 同步调用即时应用 Region 即可，无延迟兜底。
///
/// `transitioning=true`：pill⇄bar morph 动画开始时由前端立即调用，应用两形态
/// Region 的并集（中间帧不被旧轮廓裁剪）；动画结束后前端再次调用（省略该参数）
/// 切换为目标形态的精确 Region。
///
/// 影子恒关闭（方案 A：`CapsuleForm::wants_shadow` 恒为 false，过渡/精确调用错序时
/// 不会产生原生 DWM 投影，消除错位边框/阴影）。
#[tauri::command]
pub fn set_capsule_geometry(
    app: AppHandle,
    state: tauri::State<'_, EdgeCursorState>,
    form: String,
    edge: String,
    transitioning: Option<bool>,
) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let transitioning = transitioning.unwrap_or(false);
        eprintln!(
            "[PonyClean] set_capsule_geometry: form={form} edge={edge} transitioning={transitioning}"
        );
        let geo = CapsuleGeometry {
            form: match form.as_str() {
                "bar" => CapsuleForm::Bar,
                "pill" => CapsuleForm::Pill,
                _ => return Err(format!("unknown capsule form: {form}")),
            },
            edge: match edge.as_str() {
                "bottom" => ScreenEdge::Bottom,
                "left" => ScreenEdge::Left,
                "right" => ScreenEdge::Right,
                "top" => ScreenEdge::Top,
                _ => return Err(format!("unknown screen edge: {edge}")),
            },
        };
        *state.geo.lock().unwrap() = geo;

        let hwnd = get_hwnd(&app).ok_or("capsule window not found")?;
        unsafe {
            let form_prop: Vec<u16> = GEO_FORM_PROP.encode_utf16().collect();
            let edge_prop: Vec<u16> = GEO_EDGE_PROP.encode_utf16().collect();
            SetPropW(
                hwnd,
                form_prop.as_ptr(),
                match geo.form {
                    CapsuleForm::Bar => FORM_BAR,
                    CapsuleForm::Pill => FORM_PILL,
                },
            );
            SetPropW(
                hwnd,
                edge_prop.as_ptr(),
                match geo.edge {
                    ScreenEdge::Bottom => EDGE_BOTTOM,
                    ScreenEdge::Left => EDGE_LEFT,
                    ScreenEdge::Right => EDGE_RIGHT,
                    ScreenEdge::Top => EDGE_TOP,
                },
            );
            apply_capsule_region(hwnd, transitioning);
        }

        // 不设 40ms 延迟兜底重算（island 路径有，capsule 无）：胶囊窗口
        // resizable:false 且全仓无 setSize，物理尺寸恒定、client rect 不会
        // 迟滞稳定；延迟线程反而是竞态载体——醒来时可能用过期模式覆盖
        // 最新一次同步刚应用的 Region，且无事件纠正（reviewer P2-1）。
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (&app, &state, form, edge, transitioning);
    }

    Ok(())
}

/// 强制指定窗口重算框架并让 DWM 按当前 Region 重投影阴影。
///
/// 用途：island 面板收起（hide）后，其方角 Region 的 CS_DROPSHADOW 投影
/// 可能滞留屏幕（与胶囊贴边条残留同源：DWM 不会仅因窗口隐藏就重绘该
/// 区域，除非有事件把旧覆盖范围标记为脏）。前端在 `island.hide()` 之后
/// 调用本命令清除残影；立即刷新一次 + 24ms 延迟二次兜底。
/// capsule 隐藏路径（island 展开完成时）同样调用，防同类滞留被面板遮蔽。
#[tauri::command]
pub fn refresh_window_shadow(app: AppHandle, label: String) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let hwnd = get_hwnd_for_label(&app, &label).ok_or("window not found")?;
        unsafe {
            refresh_window_frame(hwnd);
        }
        schedule_delayed_frame_refresh(hwnd);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (&app, &label);
    }
    Ok(())
}

/// 胶囊窗口所在显示器的工作区（物理像素，排除任务栏等系统区域）
#[derive(Clone, Serialize)]
pub struct WorkArea {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

/// 返回胶囊窗口所在显示器的工作区（物理像素）。
///
/// 贴边定位使用工作区而非完整显示器，避免胶囊/面板被任务栏遮挡。
#[tauri::command]
pub fn get_monitor_work_area(app: AppHandle) -> Result<WorkArea, String> {
    #[cfg(target_os = "windows")]
    {
        let Some(hwnd) = get_hwnd_for_label(&app, "capsule") else {
            return Err("capsule window not found".into());
        };
        let mut wr = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if unsafe { GetWindowRect(hwnd, &mut wr) } == 0 {
            return Err("GetWindowRect failed".into());
        }
        let center = POINT {
            x: (wr.left + wr.right) / 2,
            y: (wr.top + wr.bottom) / 2,
        };
        let h_mon = unsafe { MonitorFromPoint(center, MONITOR_DEFAULTTONEAREST) };
        if h_mon == 0 {
            return Err("MonitorFromPoint failed".into());
        }
        let mut mi = MONITORINFO {
            cb_size: std::mem::size_of::<MONITORINFO>() as u32,
            rc_monitor: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            rc_work: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            dw_flags: 0,
        };
        if unsafe { GetMonitorInfoW(h_mon, &mut mi) } == 0 {
            return Err("GetMonitorInfoW failed".into());
        }
        eprintln!(
            "[PonyClean] work area: l={} t={} r={} b={}",
            mi.rc_work.left, mi.rc_work.top, mi.rc_work.right, mi.rc_work.bottom
        );
        Ok(WorkArea {
            left: mi.rc_work.left,
            top: mi.rc_work.top,
            right: mi.rc_work.right,
            bottom: mi.rc_work.bottom,
        })
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
        Err("get_monitor_work_area is only supported on Windows".into())
    }
}

#[tauri::command]
pub fn quit_app(app: AppHandle) {
    app.exit(0);
}

/// 前端日志转发（dev 排查用）：把 WebView 的 console 输出到 Rust 终端，
/// 因为 WebView console 默认不显示在 dev:tauri 的终端里。
#[tauri::command]
pub fn log_frontend(level: String, message: String) {
    eprintln!("[PonyClean][frontend:{level}] {message}");
}

/// 切换 island 窗口的概要态/展开态高度，并重算圆角裁剪区域与区域化模糊。
///
/// 窗口物理高度 = 内容高度 + 阴影边距（顶边贴边无上边距）。
/// 展开态用于承载监控/清理面板，概要态仅显示摘要条。
#[tauri::command]
pub fn set_island_expanded(app: AppHandle, expanded: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let window = app
            .get_webview_window("island")
            .ok_or("island window not found")?;
        let h = if expanded {
            ISLAND_EXPANDED_H
        } else {
            LOGICAL_H
        };
        window
            .set_size(tauri::LogicalSize::new(LOGICAL_W, h))
            .map_err(|e| e.to_string())?;
        // 圆角 Region + 无原生阴影（方案 A）：窗口 resize 后客户端矩形可能尚未稳定，
        // 立即应用一次，并延迟 40ms 重算兜底（与胶囊 set_capsule_geometry 同策略）。
        // 毛玻璃为窗口级 SWCA Acrylic（apply_island_vibrancy），无需随尺寸重设。
        // 共享类恒关闭 CS_DROPSHADOW（island 开启会波及 capsule，方案 A 统一去影），
        // apply_island_region 内的 refresh_window_frame 让样式一次生效。
        if let Some(hwnd) = get_hwnd_for_label(&app, "island") {
            unsafe {
                set_native_shadow(hwnd, false);
                apply_island_region(hwnd);
            }
        }
        let app2 = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            if let Some(hwnd) = get_hwnd_for_label(&app2, "island") {
                unsafe {
                    apply_island_region(hwnd);
                }
            }
        });
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (&app, expanded);
    }

    Ok(())
}

#[tauri::command]
pub async fn get_system_idle_ms() -> Result<u64, String> {
    #[cfg(target_os = "windows")]
    {
        let mut li = LastInputInfo {
            cb_size: std::mem::size_of::<LastInputInfo>() as u32,
            dw_time: 0,
        };
        let ret = unsafe { GetLastInputInfo(&mut li) };
        if ret == 0 {
            return Err("GetLastInputInfo failed".into());
        }
        let now = unsafe { GetTickCount() };
        let diff = now.wrapping_sub(li.dw_time);
        Ok(diff as u64)
    }
    #[cfg(not(target_os = "windows"))]
    {
        Err("get_system_idle_ms is only supported on Windows".into())
    }
}
