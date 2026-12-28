use super::*;

pub fn default_targets() -> Vec<ScanTarget> {
    get_clean_targets()
}

/// 安全扫描路径列表（54 个 target；TASK-028 起回收站不再作为扫描目标，
/// 唯一入口为 `empty_recycle_bin` 命令 + 前端确认弹窗）
pub fn get_clean_targets() -> Vec<ScanTarget> {
    let d = system_drive();
    vec![
        // === 已有 15 目标 ===
        ScanTarget::new(
            "user_temp".into(),
            "%TEMP%",
            SafetyLevel::Safe,
            Category::Temp,
            "用户临时文件".into(),
        ),
        ScanTarget::new(
            "local_temp".into(),
            "%LOCALAPPDATA%\\Temp",
            SafetyLevel::Safe,
            Category::Temp,
            "当前用户临时文件".into(),
        ),
        ScanTarget::new(
            "sys_temp".into(),
            "%WINDIR%\\Temp",
            SafetyLevel::Confirm,
            Category::Temp,
            "系统临时文件".into(),
        ),
        ScanTarget::new(
            "prefetch".into(),
            &format!("{d}\\Windows\\Prefetch"),
            SafetyLevel::Confirm,
            Category::Prefetch,
            "应用启动缓存".into(),
        ),
        ScanTarget::new(
            "chrome_code_cache".into(),
            "%LOCALAPPDATA%\\Google\\Chrome\\User Data\\Default\\Code Cache",
            SafetyLevel::Safe,
            Category::BrowserCache,
            "Chrome JS Code Cache".into(),
        ),
        ScanTarget::new(
            "chrome_cache".into(),
            "%LOCALAPPDATA%\\Google\\Chrome\\User Data\\Default\\Cache",
            SafetyLevel::Safe,
            Category::BrowserCache,
            "Chrome 磁盘缓存".into(),
        ),
        ScanTarget::new(
            "chrome_cache_storage".into(),
            "%LOCALAPPDATA%\\Google\\Chrome\\User Data\\Default\\CacheStorage",
            SafetyLevel::Safe,
            Category::BrowserCache,
            "Chrome CacheStorage".into(),
        ),
        ScanTarget::new(
            "edge_code_cache".into(),
            "%LOCALAPPDATA%\\Microsoft\\Edge\\User Data\\Default\\Code Cache",
            SafetyLevel::Safe,
            Category::BrowserCache,
            "Edge JS Code Cache".into(),
        ),
        ScanTarget::new(
            "edge_cache".into(),
            "%LOCALAPPDATA%\\Microsoft\\Edge\\User Data\\Default\\Cache",
            SafetyLevel::Safe,
            Category::BrowserCache,
            "Edge 磁盘缓存".into(),
        ),
        ScanTarget::new(
            "edge_cache_storage".into(),
            "%LOCALAPPDATA%\\Microsoft\\Edge\\User Data\\Default\\CacheStorage",
            SafetyLevel::Safe,
            Category::BrowserCache,
            "Edge CacheStorage".into(),
        ),
        ScanTarget::new(
            "firefox_cache".into(),
            "%APPDATA%\\Mozilla\\Firefox\\Profiles",
            SafetyLevel::Safe,
            Category::BrowserCache,
            "Firefox 缓存".into(),
        )
        .with_browser(BrowserProfileConfig {
            profile_patterns: vec![
                "default".into(),
                ".default-release".into(),
                ".default-esr".into(),
                ".default-nightly".into(),
                ".dev-edition-default".into(),
            ],
            cache_subdirs: vec![
                "cache2/entries".into(),
                "startupCache".into(),
                "thumbnails".into(),
                "offlineCache".into(),
            ],
        }),
        ScanTarget::new(
            "wu_download".into(),
            "%WINDIR%\\SoftwareDistribution\\Download",
            SafetyLevel::Safe,
            Category::SystemCache,
            "Windows Update 下载缓存".into(),
        ),
        ScanTarget::new(
            "driver_store".into(),
            &format!("{d}\\Windows\\System32\\DriverStore\\FileRepository"),
            SafetyLevel::Confirm,
            Category::SystemCache,
            "旧驱动备份".into(),
        ),
        ScanTarget::new(
            "inet_cache".into(),
            "%LOCALAPPDATA%\\Microsoft\\Windows\\INetCache",
            SafetyLevel::Safe,
            Category::BrowserCache,
            "Internet 临时文件".into(),
        ),
        // 注意（TASK-028）：回收站不再作为扫描目标（$Recycle.Bin 目录扫描基本权限失败），
        // 唯一入口为 empty_recycle_bin 命令 + 前端确认弹窗。
        // === 新增 28 目标 ===
        ScanTarget::new(
            "sys_logfiles".into(),
            "%WINDIR%\\System32\\LogFiles",
            SafetyLevel::Confirm,
            Category::Logs,
            "系统日志文件".into(),
        ),
        ScanTarget::new(
            "sys_logs".into(),
            "%WINDIR%\\Logs",
            SafetyLevel::Confirm,
            Category::Logs,
            "Windows 组件日志".into(),
        ),
        ScanTarget::new(
            "wer_user".into(),
            "%LOCALAPPDATA%\\Microsoft\\Windows\\WER",
            SafetyLevel::Safe,
            Category::Logs,
            "用户错误报告".into(),
        ),
        ScanTarget::new(
            "wer_system".into(),
            "%ALLUSERSPROFILE%\\Microsoft\\Windows\\WER",
            SafetyLevel::Safe,
            Category::Logs,
            "系统错误报告".into(),
        ),
        ScanTarget::new(
            "wer_temp_user".into(),
            "%LOCALAPPDATA%\\Temp",
            SafetyLevel::Safe,
            Category::Logs,
            "Temp 中 WER".into(),
        )
        .with_glob(vec!["*WER*".into()]),
        ScanTarget::new(
            "wer_temp_sys".into(),
            "%WINDIR%\\Temp",
            SafetyLevel::Safe,
            Category::Logs,
            "系统 Temp 中 WER".into(),
        )
        .with_glob(vec!["*WER*".into()]),
        ScanTarget::new(
            "sru".into(),
            "%WINDIR%\\System32\\sru",
            SafetyLevel::Confirm,
            Category::Logs,
            "系统资源使用统计（仅 SRUDB.dat）".into(),
        )
        .with_glob(vec!["SRUDB.dat".into()]),
        ScanTarget::new(
            "inet_cache_ie".into(),
            "%LOCALAPPDATA%\\Microsoft\\Windows\\INetCache\\IE",
            SafetyLevel::Safe,
            Category::BrowserCache,
            "IE/Edge 传统 Internet 缓存".into(),
        ),
        ScanTarget::new(
            "oobe_info".into(),
            "%WINDIR%\\System32\\oobe\\info",
            SafetyLevel::Safe,
            Category::Temp,
            "OOBE 安装信息残留".into(),
        ),
        ScanTarget::new(
            "ntms_data".into(),
            "%WINDIR%\\System32\\NtmsData",
            SafetyLevel::Safe,
            Category::Temp,
            "可移动存储管理数据".into(),
        ),
        ScanTarget::new(
            "downloaded_progs".into(),
            "%WINDIR%\\Downloaded Program Files",
            SafetyLevel::Confirm,
            Category::Temp,
            "已下载程序文件".into(),
        ),
        ScanTarget::new(
            "flash_cache".into(),
            "%WINDIR%\\System32\\Macromed\\Flash",
            SafetyLevel::Safe,
            Category::SystemCache,
            "Flash 共享对象".into(),
        ),
        ScanTarget::new(
            "wu_datastore".into(),
            "%WINDIR%\\SoftwareDistribution\\DataStore",
            SafetyLevel::Confirm,
            Category::SystemCache,
            "Windows 更新数据库（停用更新服务后清理）".into(),
        )
        .with_service_stop("wuauserv".into())
        .with_glob(vec![
            "*.db".into(),
            "*.edb".into(),
            "*.jrs".into(),
            "*.blb".into(),
            "*.log".into(),
        ]),
        ScanTarget::new(
            "spool_servers".into(),
            "%WINDIR%\\System32\\spool\\SERVERS",
            SafetyLevel::Safe,
            Category::Temp,
            "打印服务器临时文件".into(),
        ),
        ScanTarget::new(
            "msdtc_trace".into(),
            "%WINDIR%\\System32\\MsDtc\\Trace",
            SafetyLevel::Safe,
            Category::Logs,
            "分布式事务协调器日志".into(),
        ),
        ScanTarget::new(
            "uwp_temp".into(),
            "%LOCALAPPDATA%\\Packages",
            SafetyLevel::Safe,
            Category::Temp,
            "UWP 临时文件".into(),
        ),
        ScanTarget::new(
            "uwp_inet_cache".into(),
            "%LOCALAPPDATA%\\Packages",
            SafetyLevel::Safe,
            Category::SystemCache,
            "UWP Internet 缓存".into(),
        ),
        ScanTarget::new(
            "uwp_local_cache".into(),
            "%LOCALAPPDATA%\\Packages",
            SafetyLevel::Safe,
            Category::SystemCache,
            "UWP 本地缓存".into(),
        ),
        ScanTarget::new(
            "windows_app_cache".into(),
            "%LOCALAPPDATA%\\Microsoft\\Windows\\AppCache",
            SafetyLevel::Safe,
            Category::SystemCache,
            "Windows App 缓存".into(),
        ),
        ScanTarget::new(
            "ts_client_cache".into(),
            "%LOCALAPPDATA%\\Microsoft\\TerminalServer Client\\Cache",
            SafetyLevel::Safe,
            Category::SystemCache,
            "远程桌面图标缓存".into(),
        ),
        ScanTarget::new(
            "downloads_old".into(),
            "%USERPROFILE%\\Downloads",
            SafetyLevel::Confirm,
            Category::Temp,
            "下载文件夹过时文件".into(),
        )
        .with_min_size(102_400),
        ScanTarget::new(
            "crashdumps".into(),
            "%USERPROFILE%\\AppData\\Local\\CrashDumps",
            SafetyLevel::Safe,
            Category::Logs,
            "应用崩溃转储".into(),
        ),
        ScanTarget::new(
            "etl_logs".into(),
            "%LOCALAPPDATA%\\Temp",
            SafetyLevel::Safe,
            Category::Logs,
            "事件跟踪日志".into(),
        )
        .with_glob(vec!["*.etl".into()]),
        ScanTarget::new(
            "app_logs".into(),
            "%LOCALAPPDATA%\\Temp",
            SafetyLevel::Safe,
            Category::Logs,
            "应用日志".into(),
        )
        .with_glob(vec!["*.log".into()]),
        ScanTarget::new(
            "wmp_cache".into(),
            "%LOCALAPPDATA%\\Microsoft\\Media Player",
            SafetyLevel::Safe,
            Category::SystemCache,
            "WMP 媒体库缓存".into(),
        ),
        ScanTarget::new(
            "explorer_cache".into(),
            "%LOCALAPPDATA%\\Microsoft\\Windows\\Caches",
            SafetyLevel::Safe,
            Category::SystemCache,
            "资源管理器缓存".into(),
        ),
        ScanTarget::new(
            "sys_reset".into(),
            &format!("{d}\\$SysReset"),
            SafetyLevel::Confirm,
            Category::Temp,
            "系统重置备份".into(),
        ),
        ScanTarget::new(
            "win_upgrade_tmp".into(),
            &format!("{d}\\$Windows.~BT"),
            SafetyLevel::Confirm,
            Category::Temp,
            "Windows 升级临时文件".into(),
        ),
        // === 应用缓存分类 ===
        ScanTarget::new(
            "discord_cache".into(),
            "%APPDATA%\\discord\\Cache",
            SafetyLevel::Safe,
            Category::AppCache,
            "Discord 缓存文件".into(),
        ),
        ScanTarget::new(
            "discord_code_cache".into(),
            "%APPDATA%\\discord\\Code Cache",
            SafetyLevel::Safe,
            Category::AppCache,
            "Discord JS Code Cache".into(),
        ),
        ScanTarget::new(
            "steam_cache".into(),
            "%LOCALAPPDATA%\\Steam\\htmlcache",
            SafetyLevel::Safe,
            Category::AppCache,
            "Steam 内置浏览器缓存".into(),
        ),
        ScanTarget::new(
            "wechat_cache".into(),
            "%LOCALAPPDATA%\\WeChat\\XPlugin\\Plugins",
            SafetyLevel::Confirm,
            Category::AppCache,
            "微信插件缓存（清理后自动重建）".into(),
        ),
        ScanTarget::new(
            "wechat_files".into(),
            "%LOCALAPPDATA%\\WeChat\\WeChatApp\\Cache",
            SafetyLevel::Safe,
            Category::AppCache,
            "微信应用缓存".into(),
        ),
        ScanTarget::new(
            "qq_cache".into(),
            "%LOCALAPPDATA%\\Tencent\\QQ\\Temp",
            SafetyLevel::Safe,
            Category::AppCache,
            "QQ 临时缓存".into(),
        ),
        ScanTarget::new(
            "electron_cache".into(),
            "%APPDATA%\\electron\\Cache",
            SafetyLevel::Safe,
            Category::AppCache,
            "Electron 框架缓存（Electron 基础框架缓存）".into(),
        ),
        // === 开发工具缓存分类 ===
        ScanTarget::new(
            "npm_cache".into(),
            "%APPDATA%\\npm-cache",
            SafetyLevel::Safe,
            Category::DevCache,
            "npm 包缓存".into(),
        )
        .with_aggregate(),
        ScanTarget::new(
            "pip_cache".into(),
            "%LOCALAPPDATA%\\pip\\cache",
            SafetyLevel::Safe,
            Category::DevCache,
            "pip 包缓存".into(),
        )
        .with_aggregate(),
        ScanTarget::new(
            "cargo_cache".into(),
            "%USERPROFILE%\\.cargo\\registry",
            SafetyLevel::Safe,
            Category::DevCache,
            "Cargo 注册表缓存（清理后需重新下载 crate）".into(),
        )
        .with_aggregate(),
        ScanTarget::new(
            "cargo_git".into(),
            "%USERPROFILE%\\.cargo\\git",
            SafetyLevel::Safe,
            Category::DevCache,
            "Cargo git 依赖缓存".into(),
        )
        .with_aggregate(),
        ScanTarget::new(
            "gradle_cache".into(),
            "%USERPROFILE%\\.gradle\\caches",
            SafetyLevel::Confirm,
            Category::DevCache,
            "Gradle 构建缓存（清理后构建速度下降）".into(),
        )
        .with_aggregate(),
        // === 深度 Windows 资源清理增补（GPU 着色器 / 蓝屏转储 / 现代开发缓存）===
        ScanTarget::new(
            "dx_shader_cache".into(),
            "%LOCALAPPDATA%\\D3DSCache",
            SafetyLevel::Safe,
            Category::SystemCache,
            "DirectX 着色器缓存".into(),
        ),
        ScanTarget::new(
            "nvidia_dx_cache".into(),
            "%LOCALAPPDATA%\\NVIDIA\\DXCache",
            SafetyLevel::Safe,
            Category::SystemCache,
            "NVIDIA DirectX 着色器缓存".into(),
        ),
        ScanTarget::new(
            "nvidia_gl_cache".into(),
            "%LOCALAPPDATA%\\NVIDIA\\GLCache",
            SafetyLevel::Safe,
            Category::SystemCache,
            "NVIDIA OpenGL 着色器缓存".into(),
        ),
        ScanTarget::new(
            "amd_dx_cache".into(),
            "%LOCALAPPDATA%\\AMD\\DxCache",
            SafetyLevel::Safe,
            Category::SystemCache,
            "AMD DirectX 着色器缓存".into(),
        ),
        ScanTarget::new(
            "win_minidump".into(),
            "%WINDIR%\\Minidump",
            SafetyLevel::Safe,
            Category::Logs,
            "系统蓝屏小转储（Minidump）".into(),
        ),
        ScanTarget::new(
            "uv_cache".into(),
            "%LOCALAPPDATA%\\uv\\cache",
            SafetyLevel::Safe,
            Category::DevCache,
            "uv Python 包缓存".into(),
        )
        .with_aggregate(),
    ]
}
