#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod logging;

use commands::ai::AiState;
use commands::cleaner::CleanerState;
use commands::disk::DiskState;
use commands::monitor::MonitorState;
use commands::window::EdgeCursorState;
use commands::window::install_hit_test_subclass;
use pony_core::monitor;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};
use tauri::Emitter;
use tauri::Manager;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

/// 切换主窗口（胶囊）显示/隐藏，同时隐藏灵动岛
fn toggle_main_window(app: &tauri::AppHandle) {
    if let Some(island) = app.get_webview_window("island") {
        let _ = island.hide();
    }
    let _ = app.emit_to("capsule", "island-collapse-request", ());
    if let Some(capsule) = app.get_webview_window("capsule") {
        if capsule.is_visible().unwrap_or(false) {
            let _ = capsule.hide();
        } else {
            let _ = capsule.show();
            let _ = capsule.set_focus();
        }
    }
}

/// 为控制中心窗口（`island`）应用 Win11 Fluent 2 原生圆角与背景材质（Acrylic / Mica Alt）。
///
/// 内部按系统 Build 号自动分档：Win11 22H2+ 走原生 DWM 圆角 + `DWMWA_SYSTEMBACKDROP_TYPE`；
/// Win11 21H2 走原生圆角 + SWCA 兜底；Win10 优雅降级为前端 CSS 圆角半透明深色卡片。
fn apply_island_vibrancy(app: &tauri::AppHandle) {
    #[cfg(target_os = "windows")]
    {
        use commands::window::{BackdropMode, apply_fluent2_backdrop, get_hwnd_for_label};
        if let Some(hwnd) = get_hwnd_for_label(app, "island")
            && let Err(e) = apply_fluent2_backdrop(hwnd, BackdropMode::Acrylic)
        {
            eprintln!("[PonyClean] Fluent 2 backdrop failed (fallback to CSS glass): {e}");
            logging::append_app_log(
                "window",
                "warn",
                &format!("Fluent 2 backdrop failed (fallback to CSS glass): {e}"),
            );
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
    }
}

/// 托盘专用图标：按主屏 DPI 缩放选择最合适的预渲染尺寸，
/// 避免 default_window_icon 大图被 GDI 缩小导致的模糊。
fn load_tray_icon(app: &tauri::App) -> tauri::Result<tauri::image::Image<'static>> {
    const CANDIDATES: &[(u32, &[u8])] = &[
        (16, include_bytes!("../icons/tray/tray-16.png")),
        (20, include_bytes!("../icons/tray/tray-20.png")),
        (24, include_bytes!("../icons/tray/tray-24.png")),
        (32, include_bytes!("../icons/tray/tray-32.png")),
    ];
    // 托盘基准 16px × 主屏缩放（100%→16 / 125%→20 / 150%→24 / 200%→32）
    let scale = app
        .primary_monitor()?
        .map(|m| m.scale_factor())
        .unwrap_or(1.0);
    let target = (16.0 * scale).round() as u32;
    let (_, bytes) = CANDIDATES
        .iter()
        .find(|(size, _)| *size >= target)
        .unwrap_or(&CANDIDATES[CANDIDATES.len() - 1]);
    Ok(tauri::image::Image::from_bytes(bytes)?.to_owned())
}

fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let trim_now = MenuItem::with_id(app, "trim_now", "一键释放内存", true, None::<&str>)?;
    let toggle_guard =
        MenuItem::with_id(app, "toggle_guard", "切换自动内存守护", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let scene_office =
        MenuItem::with_id(app, "scene_office", "场景：办公省电", true, None::<&str>)?;
    let scene_creator =
        MenuItem::with_id(app, "scene_creator", "场景：高性能创作", true, None::<&str>)?;
    let scene_gaming =
        MenuItem::with_id(app, "scene_gaming", "场景：游戏免打扰", true, None::<&str>)?;
    let sep_scene = PredefinedMenuItem::separator(app)?;
    let power_saver =
        MenuItem::with_id(app, "power_saver", "电源计划：节能模式", true, None::<&str>)?;
    let power_balanced = MenuItem::with_id(
        app,
        "power_balanced",
        "电源计划：平衡模式",
        true,
        None::<&str>,
    )?;
    let power_high = MenuItem::with_id(
        app,
        "power_high",
        "电源计划：高性能模式",
        true,
        None::<&str>,
    )?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let reset_pos = MenuItem::with_id(app, "reset_pos", "重置胶囊位置", true, None::<&str>)?;
    let show_hide = MenuItem::with_id(app, "toggle", "显示/隐藏", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[
            &trim_now,
            &toggle_guard,
            &sep1,
            &scene_office,
            &scene_creator,
            &scene_gaming,
            &sep_scene,
            &power_saver,
            &power_balanced,
            &power_high,
            &sep2,
            &reset_pos,
            &show_hide,
            &quit,
        ],
    )?;

    let tray = TrayIconBuilder::new()
        .icon(load_tray_icon(app)?)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "scene_office" | "scene_creator" | "scene_gaming" => {
                let preset = match event.id.as_ref() {
                    "scene_office" => pony_core::sentinel::ScenePreset::OfficeSaver,
                    "scene_creator" => pony_core::sentinel::ScenePreset::CreatorPerf,
                    _ => pony_core::sentinel::ScenePreset::GamingDnd,
                };
                match commands::config::apply_scene_preset_sync(
                    preset,
                    app.state::<MonitorState>().cmd_tx.as_ref(),
                ) {
                    Ok(_) => logging::append_app_log(
                        "tray",
                        "info",
                        &format!("Tray applied scene preset -> {}", preset.display_zh()),
                    ),
                    Err(e) => logging::append_app_log(
                        "tray",
                        "warn",
                        &format!("Tray apply scene preset failed: {e}"),
                    ),
                }
            }
            "trim_now" => {
                if let Some(tx) = app.state::<MonitorState>().cmd_tx.clone() {
                    let app_handle = app.clone();
                    tauri::async_runtime::spawn(async move {
                        let (resp_tx, resp_rx) = tokio::sync::oneshot::channel();
                        if tx
                            .send(monitor::MonitorCommand::Trim { resp: resp_tx })
                            .is_ok()
                            && let Ok(Ok(res)) = resp_rx.await
                        {
                            logging::append_app_log(
                                "tray",
                                "info",
                                &format!(
                                    "Tray quick trim: freed {:.1} MB ({} procs)",
                                    res.freed_mb, res.success
                                ),
                            );
                            let _ = app_handle.emit("tray-trim-done", res);
                        }
                    });
                }
            }
            "toggle_guard" => {
                let mut cfg = pony_core::cleaner::load_config();
                cfg.memory_guard.enabled = !cfg.memory_guard.enabled;
                let enabled = cfg.memory_guard.enabled;
                if pony_core::cleaner::save_config(&cfg).is_ok() {
                    if let Some(ref tx) = app.state::<MonitorState>().cmd_tx {
                        let _ = tx.send(monitor::MonitorCommand::UpdateMemoryGuard {
                            config: cfg.memory_guard,
                        });
                    }
                    logging::append_app_log(
                        "tray",
                        "info",
                        &format!("Tray toggled auto memory guard -> {enabled}"),
                    );
                }
            }
            "power_saver" | "power_balanced" | "power_high" => {
                let kind = match event.id.as_ref() {
                    "power_saver" => pony_core::process_ctrl::PowerPlanKind::PowerSaver,
                    "power_balanced" => pony_core::process_ctrl::PowerPlanKind::Balanced,
                    _ => pony_core::process_ctrl::PowerPlanKind::HighPerformance,
                };
                match pony_core::process_ctrl::set_power_plan(kind) {
                    Ok(info) => logging::append_app_log(
                        "tray",
                        "info",
                        &format!("Tray switched power plan -> {}", info.label),
                    ),
                    Err(e) => logging::append_app_log(
                        "tray",
                        "warn",
                        &format!("Tray switch power plan failed: {e}"),
                    ),
                }
            }
            "toggle" => toggle_main_window(app),
            "reset_pos" => {
                // 通知前端把胶囊重置到主屏顶部居中（找回跑丢的胶囊）
                if let Some(capsule) = app.get_webview_window("capsule") {
                    let _ = capsule.emit("reset-capsule-position", ());
                    let _ = capsule.show();
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_main_window(tray.app_handle());
            }
        })
        .build(app)?;

    // 持有托盘引用，防止被 drop 后图标消失
    app.manage(tray);
    Ok(())
}

fn main() {
    // 提权子进程早期分发：不创建任何窗口，执行后立即退出
    {
        let args: Vec<String> = std::env::args().collect();
        // 单次 UAC 瘦身/回滚事务入口（SPEC-038）
        if args.len() >= 3 && args[1] == "--elevated-tx" {
            let code = commands::debloat::run_elevated_tx_entry(&args[2]);
            std::process::exit(code);
        }
        // 自启动项管理员提权入口
        if args.len() >= 5 && args[1] == "--elevated-startup" {
            let code = pony_core::startup::run_elevated_startup(&args[2], &args[3], &args[4]);
            std::process::exit(code);
        }
    }

    // 本地 Debug 日志落盘：接管全局 tracing 订阅器并输出至 %LOCALAPPDATA%\PonyClean\logs\app.log
    logging::init_logging();

    tauri::Builder::default()
        // 单实例守卫（唤起式，非 kill）：第二实例启动时回调此处并自行退出，
        // 已有实例的胶囊窗口置前获焦。必须是第一个注册的插件。
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            eprintln!("[PonyClean] Second instance detected, activating existing window");
            logging::append_app_log(
                "startup",
                "info",
                "Second instance detected, activating existing window",
            );
            if let Some(capsule) = app.get_webview_window("capsule") {
                let _ = capsule.show();
                let _ = capsule.set_focus();
            }
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(EdgeCursorState::new())
        .setup(|app| {
            eprintln!("[PonyClean] Rust backend starting up...");
            logging::append_app_log("startup", "info", "Rust backend starting up...");

            let snapshot = Arc::new(RwLock::new(None));
            let (cmd_tx, handle) = monitor::start_shared(snapshot.clone());
            app.manage(MonitorState {
                snapshot,
                cmd_tx: Some(cmd_tx),
                thread: Some(handle),
            });
            app.manage(CleanerState {
                is_scanning: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                cancel_token: Arc::new(std::sync::Mutex::new(None)),
            });
            app.manage(DiskState {
                is_scanning: Arc::new(AtomicBool::new(false)),
                cancel_flag: Arc::new(Mutex::new(None)),
                scan_root: Arc::new(Mutex::new(None)),
            });
            app.manage(AiState::new());

            if let Err(e) = setup_tray(app) {
                eprintln!("[PonyClean] Failed to setup tray: {e}");
                logging::append_app_log("startup", "error", &format!("Failed to setup tray: {e}"));
            }

            eprintln!("[PonyClean] Setup complete, opening window...");
            logging::append_app_log("startup", "info", "Setup complete, opening window...");

            if let Some(island) = app.get_webview_window("island") {
                let _ = island.hide();
            }

            // Install WM_NCHITTEST subclass for click-through on transparent areas
            if let Err(e) = install_hit_test_subclass(app.handle()) {
                eprintln!("[PonyClean] Failed to install hit-test subclass: {e}");
                logging::append_app_log(
                    "window",
                    "error",
                    &format!("Failed to install hit-test subclass: {e}"),
                );
            }

            // 控制中心材质：Win11 原生 DWM 圆角 + Acrylic/Mica Alt，必须在 hit-test 之后应用
            apply_island_vibrancy(app.handle());

            // 延迟二次清理标题栏：Tauri/WebView2 可能在窗口显示后重置窗口样式
            // （decorations 处理、WebView 初始化等），800ms 后强制再清理一次。
            {
                let app = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(800));
                    #[cfg(target_os = "windows")]
                    {
                        use commands::window::{get_hwnd_for_label, strip_title_bar};
                        for label in ["capsule", "island"] {
                            if let Some(hwnd) = get_hwnd_for_label(&app, label) {
                                unsafe { strip_title_bar(hwnd) };
                            }
                        }
                        eprintln!("[PonyClean] Title bar stripped (delayed pass)");
                        logging::append_app_log(
                            "window",
                            "info",
                            "Title bar stripped (delayed pass)",
                        );
                    }
                    #[cfg(not(target_os = "windows"))]
                    {
                        let _ = &app;
                    }
                });
            }

            // DevTools 已移除 — 自动打开 DevTools 窗口会导致右上角短暂闪烁"分辨率"信息

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::monitor::get_processes,
            commands::monitor::kill_process,
            commands::monitor::trim_memory,
            commands::monitor::trim_process,
            commands::monitor::trim_processes_by_name,
            commands::monitor::set_process_efficiency_mode,
            commands::monitor::set_process_priority,
            commands::monitor::get_power_plan,
            commands::monitor::set_power_plan,
            commands::monitor::set_monitor_active,
            commands::monitor::dismiss_sentinel_alert,
            commands::monitor::revert_sentinel_action,
            commands::monitor::get_process_icon,
            commands::cleaner::start_scan,
            commands::cleaner::cancel_scan,
            commands::cleaner::execute_clean,
            commands::cleaner::empty_recycle_bin,
            commands::cleaner::get_clean_logs,
            commands::disk::start_user_scan,
            commands::disk::cancel_disk_scan,
            commands::disk::delete_large_files,
            commands::disk::get_system_footprint,
            commands::window::quit_app,
            commands::window::get_system_idle_ms,
            commands::window::set_capsule_hit_rect,
            commands::window::set_capsule_bounds,
            commands::window::set_capsule_dragging,
            commands::window::set_island_backdrop,
            commands::window::get_monitor_work_area,
            commands::window::log_frontend,
            commands::config::get_config,
            commands::config::set_config,
            commands::config::apply_scene_preset,
            commands::startup::list_startup_items,
            commands::startup::disable_startup_item,
            commands::startup::enable_startup_item,
            commands::debloat::list_debloat_rules,
            commands::debloat::apply_debloat_rules,
            commands::debloat::rollback_debloat_snapshot,
            commands::debloat::rollback_debloat_rule,
            commands::debloat::list_debloat_snapshots,
            commands::debloat::check_debloat_drift,
            commands::ai::ai_list_provider_presets,
            commands::ai::ai_get_config,
            commands::ai::ai_save_profile,
            commands::ai::ai_delete_profile,
            commands::ai::ai_set_enabled,
            commands::ai::ai_set_active_profile,
            commands::ai::ai_fetch_models,
            commands::ai::ai_test_connection,
            commands::ai::ai_preview_redacted_context,
            commands::ai::ai_send_prompt,
            commands::ai::ai_diagnose_alert,
            commands::ai::ai_cancel,
            commands::ai::ai_approve_plan,
            commands::ai::ai_reject_plan,
            commands::ai::ai_revert_plan,
            logging::open_logs_dir,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
