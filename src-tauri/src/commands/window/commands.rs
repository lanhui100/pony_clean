use super::*;

/// 更新顶边灵动岛（`capsule`）逻辑内容命中矩形（CSS 逻辑 px）。
///
/// 后端按当前窗口 DPI / 客户区尺寸转换为物理像素矩形，存入窗口属性供
/// `WM_NCHITTEST` 与跨进程穿透监听使用：命中内容矩形切为交互态，其余透明画布
/// 动态启用点击穿透（无 `SetWindowRgn`）。
#[tauri::command]
pub fn set_capsule_hit_rect(
    app: AppHandle,
    state: tauri::State<'_, EdgeCursorState>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
) -> Result<(), String> {
    if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() || w < 0.0 || h < 0.0 {
        return Err(format!("invalid capsule hit rect: ({x}, {y}, {w}, {h})"));
    }

    let rect = LogicalRect { x, y, w, h };
    if let Ok(mut guard) = state.hit_rect.lock() {
        *guard = rect;
    }

    #[cfg(target_os = "windows")]
    {
        let hwnd = get_hwnd(&app).ok_or("capsule window not found")?;
        unsafe {
            apply_capsule_hit_rect(hwnd, rect)?;
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = &app;
    }

    Ok(())
}

/// 同步顶边灵动岛（`capsule`）拖动状态。
///
/// 拖动期间通知跨进程穿透监听线程强制保持交互态（`should_passthrough = false`），
/// 防止高速拖移时鼠标短暂滑出命中区导致脱手。
#[tauri::command]
pub fn set_capsule_dragging(state: tauri::State<'_, EdgeCursorState>, dragging: bool) {
    state.dragging.store(dragging, Ordering::Release);
}

/// 为控制中心窗口（`island`）应用 Win11 Fluent 2 背景材质（`acrylic` / `mica_alt` / `none`）。
#[tauri::command]
pub fn set_island_backdrop(app: AppHandle, mode: String) -> Result<String, String> {
    let parsed = BackdropMode::parse(&mode)?;
    #[cfg(target_os = "windows")]
    {
        let hwnd = get_hwnd_for_label(&app, "island").ok_or("island window not found")?;
        let tier = apply_fluent2_backdrop(hwnd, parsed)?;
        Ok(format!("{}:{}", tier.as_str(), parsed.as_str()))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = &app;
        let tier = apply_fluent2_backdrop(0, parsed)?;
        Ok(format!("{}:{}", tier.as_str(), parsed.as_str()))
    }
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
/// 贴边定位使用工作区而非完整显示器，避免灵动岛/控制中心被任务栏遮挡。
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

/// 前端日志转发（dev/线上排查用）：把 WebView 的日志输出到 Rust 终端并持久化到 `logs/app.log`。
#[tauri::command]
pub fn log_frontend(level: String, message: String) {
    eprintln!("[PonyClean][frontend:{level}] {message}");
    crate::logging::append_app_log("frontend", &level, &message);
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
