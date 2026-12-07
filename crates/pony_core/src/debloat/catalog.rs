//! 声明式 Win11 瘦身规则清单与 Forbidden 红线硬校验。
//!
//! 所有规则均采用静态强类型声明，不依赖任何外部 PowerShell `.ps1` 脚本。
//! 任何涉及 Defender、Windows Update、防火墙、Store 基础框架、网络/音频等
//! 核心系统组件的目标均在代码层硬拒绝。

use super::model::{
    DebloatCategory, DebloatRisk, DebloatRule, PrivilegeScope, RegistryHive, RegistryValue,
    RuleTarget, ServiceStartType,
};

/// 严禁修改的 Windows 核心系统服务（大小写不敏感匹配）
pub const FORBIDDEN_SERVICES: &[&str] = &[
    // 安全与防病毒
    "WinDefend",
    "WdNisSvc",
    "WdFilter",
    "WdBoot",
    "SecurityHealthService",
    "Sense",
    "wscsvc",
    // 防火墙与网络过滤
    "MpsSvc",
    "BFE",
    // Windows Update 核心服务（不允许永久禁用）
    "wuauserv",
    "UsoSvc",
    "WaaSMedicSvc",
    // 加密、Store 基础框架与许可
    "CryptSvc",
    "AppXSvc",
    "ClipSVC",
    "InstallService",
    "TrustedInstaller",
    // 音频、网络与基础会话
    "AudioSrv",
    "AudioEndpointBuilder",
    "Dhcp",
    "Dnscache",
    "NlaSvc",
    "nsi",
    "RpcSs",
    "DcomLaunch",
    "LSM",
    "SamSs",
    "EventLog",
    "TextInputManagementService",
];

/// 严禁触碰的受保护注册表子键前缀（大小写不敏感，自动剥离 `HKLM\`/`HKCU\` 前缀后比对）
pub const FORBIDDEN_REG_PREFIXES: &[&str] = &[
    r"SOFTWARE\Microsoft\Windows Defender",
    r"SOFTWARE\Policies\Microsoft\Windows Defender",
    r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate",
    r"SYSTEM\CurrentControlSet\Services\WinDefend",
    r"SYSTEM\CurrentControlSet\Services\WdNisSvc",
    r"SYSTEM\CurrentControlSet\Services\SecurityHealthService",
    r"SYSTEM\CurrentControlSet\Services\MpsSvc",
    r"SYSTEM\CurrentControlSet\Services\BFE",
    r"SYSTEM\CurrentControlSet\Services\wuauserv",
    r"SYSTEM\CurrentControlSet\Services\UsoSvc",
    r"SYSTEM\CurrentControlSet\Services\WaaSMedicSvc",
    r"SYSTEM\CurrentControlSet\Services\CryptSvc",
    r"SYSTEM\CurrentControlSet\Services\AppXSvc",
    r"SYSTEM\CurrentControlSet\Services\ClipSVC",
    r"SYSTEM\CurrentControlSet\Services\AudioSrv",
    r"SYSTEM\CurrentControlSet\Services\Dhcp",
    r"SYSTEM\CurrentControlSet\Services\Dnscache",
    r"SYSTEM\CurrentControlSet\Control\Lsa",
    r"SAM",
    r"SECURITY",
];

/// 严禁停用的核心系统计划任务路径前缀
pub const FORBIDDEN_TASK_PREFIXES: &[&str] = &[
    r"\Microsoft\Windows\Windows Defender",
    r"\Microsoft\Windows\WindowsUpdate",
    r"\Microsoft\Windows\UpdateOrchestrator",
    r"\Microsoft\Windows\ExploitGuard",
];

/// 严禁卸载的核心系统 UWP 基础包前缀
pub const FORBIDDEN_APPX_PREFIXES: &[&str] = &[
    "Microsoft.WindowsStore",
    "Microsoft.StorePurchaseApp",
    "Microsoft.DesktopAppInstaller",
    "Microsoft.SecHealthUI",
    "Microsoft.VCLibs",
    "Microsoft.UI.Xaml",
    "Microsoft.Windows.ShellExperienceHost",
    "Microsoft.Windows.StartMenuExperienceHost",
];

/// 规范化注册表路径：统一反斜杠、去除首尾空白与可选根键前缀。
fn normalize_reg_subkey(path: &str) -> String {
    let trimmed = path.trim().replace('/', "\\");
    let stripped = trimmed.trim_start_matches('\\');
    let upper = stripped.to_ascii_uppercase();
    for prefix in [
        "HKEY_LOCAL_MACHINE\\",
        "HKLM\\",
        "HKEY_CURRENT_USER\\",
        "HKCU\\",
    ] {
        if upper.starts_with(prefix) {
            return stripped[prefix.len()..].to_string();
        }
    }
    stripped.to_string()
}

/// 检查服务名是否命中 `Forbidden` 硬红线。
pub fn is_service_forbidden(service_name: &str) -> bool {
    let name = service_name.trim();
    if name.is_empty() {
        return true;
    }
    FORBIDDEN_SERVICES
        .iter()
        .any(|forbidden| forbidden.eq_ignore_ascii_case(name))
}

/// 检查注册表子键是否命中 `Forbidden` 硬红线。
pub fn is_registry_path_forbidden(subkey: &str) -> bool {
    let normalized = normalize_reg_subkey(subkey);
    if normalized.is_empty() {
        return true;
    }
    let lower = normalized.to_ascii_lowercase();
    FORBIDDEN_REG_PREFIXES.iter().any(|prefix| {
        let p = prefix.to_ascii_lowercase();
        lower == p || lower.starts_with(&format!("{p}\\"))
    })
}

/// 检查计划任务路径是否命中 `Forbidden` 硬红线。
pub fn is_task_forbidden(task_path: &str) -> bool {
    let normalized = task_path.trim().replace('/', "\\");
    if normalized.is_empty() {
        return true;
    }
    let with_leading = if normalized.starts_with('\\') {
        normalized
    } else {
        format!("\\{normalized}")
    };
    let lower = with_leading.to_ascii_lowercase();
    FORBIDDEN_TASK_PREFIXES.iter().any(|prefix| {
        let p = prefix.to_ascii_lowercase();
        lower == p || lower.starts_with(&format!("{p}\\"))
    })
}

/// 检查 UWP 包名/家族名是否命中 `Forbidden` 硬红线。
pub fn is_appx_forbidden(package_id: &str) -> bool {
    let trimmed = package_id.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    FORBIDDEN_APPX_PREFIXES
        .iter()
        .any(|prefix| lower.starts_with(&prefix.to_ascii_lowercase()))
}

/// 统一检查单个 `RuleTarget` 是否触及系统红线。
pub fn is_target_forbidden(target: &RuleTarget) -> bool {
    match target {
        RuleTarget::Registry { subkey, .. } => is_registry_path_forbidden(subkey),
        RuleTarget::Service { service_name, .. } => is_service_forbidden(service_name),
        RuleTarget::ScheduledTask { task_path, .. } => is_task_forbidden(task_path),
        RuleTarget::AppxPackage {
            package_family_name,
            package_name_pattern,
            ..
        } => is_appx_forbidden(package_family_name) || is_appx_forbidden(package_name_pattern),
    }
}

/// 检查整条规则是否被禁止（自身标记为 `Forbidden` 或任一目标触及红线）。
pub fn is_rule_forbidden(rule: &DebloatRule) -> bool {
    rule.risk == DebloatRisk::Forbidden || rule.targets.iter().any(is_target_forbidden)
}

fn reg_dword(hive: RegistryHive, subkey: &str, value_name: &str, value: u32) -> RuleTarget {
    RuleTarget::Registry {
        hive,
        subkey: subkey.to_string(),
        value_name: value_name.to_string(),
        desired_value: RegistryValue::Dword(value),
    }
}

fn appx_rule(
    id: &str,
    name: &str,
    description: &str,
    package_family_name: &str,
    package_name_pattern: &str,
    store_id: &str,
) -> DebloatRule {
    DebloatRule {
        id: id.to_string(),
        name: name.to_string(),
        description: description.to_string(),
        impact_note: format!(
            "仅卸载当前用户下的预装应用，如需恢复可通过 Microsoft Store（商品 ID: {store_id}）重新安装。"
        ),
        category: DebloatCategory::PreinstalledApps,
        risk: DebloatRisk::Confirm,
        scope: PrivilegeScope::UserScope,
        requires_admin: false,
        min_os_build: None,
        max_os_build: None,
        targets: vec![RuleTarget::AppxPackage {
            package_family_name: package_family_name.to_string(),
            package_name_pattern: package_name_pattern.to_string(),
            store_id: Some(store_id.to_string()),
            reinstall_hint: format!(
                "可通过 Microsoft Store 重新安装：ms-windows-store://pdp/?ProductId={store_id}"
            ),
        }],
    }
}

/// 返回全部内置声明式 Win11 瘦身规则清单（共 30 条：12 条 Safe + 18 条 Confirm）。
pub fn builtin_rules() -> Vec<DebloatRule> {
    const CDM: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
    const EXPLORER_ADV: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
    const EDGE_POLICY: &str = r"Software\Policies\Microsoft\Edge";

    vec![
        // ===================== Safe 级（12 条，支持一键去广告；涉及 Policies 策略键的规则需按需 UAC） =====================
        DebloatRule {
            id: "ads.lockscreen_tips".into(),
            name: "关闭锁屏界面提示与推荐".into(),
            description: "隐藏锁屏界面的事实、技巧、广告与应用推荐浮层。".into(),
            impact_note: "仅关闭锁屏推荐文字，不影响锁屏壁纸与正常解锁。".into(),
            category: DebloatCategory::AdsAndSuggestions,
            risk: DebloatRisk::Safe,
            scope: PrivilegeScope::UserScope,
            requires_admin: false,
            min_os_build: None,
            max_os_build: None,
            targets: vec![
                reg_dword(
                    RegistryHive::Hkcu,
                    CDM,
                    "RotatingLockScreenOverlayEnabled",
                    0,
                ),
                reg_dword(
                    RegistryHive::Hkcu,
                    CDM,
                    "SubscribedContent-338387Enabled",
                    0,
                ),
            ],
        },
        DebloatRule {
            id: "ads.start_menu_recommendations".into(),
            name: "关闭开始菜单推广应用与建议".into(),
            description: "关闭开始菜单中的推广应用占位符、推荐技巧与账户推广通知。".into(),
            impact_note: "不影响已固定应用与本地文件搜索。".into(),
            category: DebloatCategory::AdsAndSuggestions,
            risk: DebloatRisk::Safe,
            scope: PrivilegeScope::UserScope,
            requires_admin: false,
            min_os_build: None,
            max_os_build: None,
            targets: vec![
                reg_dword(RegistryHive::Hkcu, CDM, "SystemPaneSuggestionsEnabled", 0),
                reg_dword(
                    RegistryHive::Hkcu,
                    CDM,
                    "SubscribedContent-338388Enabled",
                    0,
                ),
                reg_dword(
                    RegistryHive::Hkcu,
                    EXPLORER_ADV,
                    "Start_IrisRecommendations",
                    0,
                ),
                reg_dword(
                    RegistryHive::Hkcu,
                    EXPLORER_ADV,
                    "Start_AccountNotifications",
                    0,
                ),
            ],
        },
        DebloatRule {
            id: "ads.settings_suggestions".into(),
            name: "关闭“设置”首页与内容推荐广告".into(),
            description: "关闭 Windows 设置应用中的 Microsoft 365 推广与建议内容卡片。".into(),
            impact_note: "不影响系统设置项本身的功能与更新检查。".into(),
            category: DebloatCategory::AdsAndSuggestions,
            risk: DebloatRisk::Safe,
            scope: PrivilegeScope::UserScope,
            requires_admin: false,
            min_os_build: None,
            max_os_build: None,
            targets: vec![
                reg_dword(
                    RegistryHive::Hkcu,
                    CDM,
                    "SubscribedContent-338393Enabled",
                    0,
                ),
                reg_dword(
                    RegistryHive::Hkcu,
                    CDM,
                    "SubscribedContent-353694Enabled",
                    0,
                ),
                reg_dword(
                    RegistryHive::Hkcu,
                    CDM,
                    "SubscribedContent-353696Enabled",
                    0,
                ),
            ],
        },
        DebloatRule {
            id: "ads.explorer_sync_notifications".into(),
            name: "关闭资源管理器 OneDrive 推广横幅".into(),
            description: "关闭文件资源管理器顶部的同步提供商通知与 OneDrive 订阅推广横幅。".into(),
            impact_note: "不会卸载 OneDrive 或影响已配置的云盘同步。".into(),
            category: DebloatCategory::AdsAndSuggestions,
            risk: DebloatRisk::Safe,
            scope: PrivilegeScope::UserScope,
            requires_admin: false,
            min_os_build: None,
            max_os_build: None,
            targets: vec![reg_dword(
                RegistryHive::Hkcu,
                EXPLORER_ADV,
                "ShowSyncProviderNotifications",
                0,
            )],
        },
        DebloatRule {
            id: "ads.welcome_and_tips".into(),
            name: "关闭 Windows 欢迎体验与提示通知".into(),
            description: "关闭系统更新后的全屏欢迎推广页与“获取提示和技巧”通知。".into(),
            impact_note: "仅屏蔽提示类弹窗，不影响系统安全通知。".into(),
            category: DebloatCategory::AdsAndSuggestions,
            risk: DebloatRisk::Safe,
            scope: PrivilegeScope::UserScope,
            requires_admin: false,
            min_os_build: None,
            max_os_build: None,
            targets: vec![
                reg_dword(
                    RegistryHive::Hkcu,
                    CDM,
                    "SubscribedContent-310093Enabled",
                    0,
                ),
                reg_dword(
                    RegistryHive::Hkcu,
                    CDM,
                    "SubscribedContent-338389Enabled",
                    0,
                ),
                reg_dword(RegistryHive::Hkcu, CDM, "SoftLandingEnabled", 0),
            ],
        },
        DebloatRule {
            id: "ads.silent_installed_apps".into(),
            name: "阻止静默自动安装推广应用".into(),
            description: "禁止系统在后台静默下载并安装第三方推广类 UWP 应用。".into(),
            impact_note: "不影响用户主动在 Microsoft Store 安装应用。".into(),
            category: DebloatCategory::AdsAndSuggestions,
            risk: DebloatRisk::Safe,
            scope: PrivilegeScope::UserScope,
            requires_admin: false,
            min_os_build: None,
            max_os_build: None,
            targets: vec![
                reg_dword(RegistryHive::Hkcu, CDM, "SilentInstalledAppsEnabled", 0),
                reg_dword(RegistryHive::Hkcu, CDM, "OemPreInstalledAppsEnabled", 0),
                reg_dword(RegistryHive::Hkcu, CDM, "PreInstalledAppsEnabled", 0),
            ],
        },
        DebloatRule {
            id: "ads.advertising_id".into(),
            name: "关闭系统广告 ID 个性化追踪".into(),
            description: "阻止应用使用 Windows 广告 ID 进行跨应用个性化广告投放。".into(),
            impact_note: "纯隐私开关，无任何兼容性副作用。".into(),
            category: DebloatCategory::AdsAndSuggestions,
            risk: DebloatRisk::Safe,
            scope: PrivilegeScope::UserScope,
            requires_admin: false,
            min_os_build: None,
            max_os_build: None,
            targets: vec![reg_dword(
                RegistryHive::Hkcu,
                r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo",
                "Enabled",
                0,
            )],
        },
        DebloatRule {
            id: "ads.tailored_experiences".into(),
            name: "关闭基于诊断数据的定制体验推荐".into(),
            description: "禁止 Microsoft 利用诊断数据向你展示个性化提示、广告与推荐。".into(),
            impact_note: "不影响系统基本功能与错误报告。".into(),
            category: DebloatCategory::AdsAndSuggestions,
            risk: DebloatRisk::Safe,
            scope: PrivilegeScope::UserScope,
            requires_admin: false,
            min_os_build: None,
            max_os_build: None,
            targets: vec![reg_dword(
                RegistryHive::Hkcu,
                r"Software\Microsoft\Windows\CurrentVersion\Privacy",
                "TailoredExperiencesWithDiagnosticDataEnabled",
                0,
            )],
        },
        DebloatRule {
            id: "search.bing_integration".into(),
            name: "关闭开始菜单 Bing 网络搜索集成".into(),
            description: "让开始菜单搜索仅检索本机应用与文件，减少网络请求与卡顿。".into(),
            impact_note: "开始菜单不再显示网页结果，仍可在浏览器正常使用 Bing。".into(),
            category: DebloatCategory::AdsAndSuggestions,
            risk: DebloatRisk::Safe,
            scope: PrivilegeScope::AdminScope,
            requires_admin: true,
            min_os_build: None,
            max_os_build: None,
            targets: vec![
                reg_dword(
                    RegistryHive::Hkcu,
                    r"Software\Policies\Microsoft\Windows\Explorer",
                    "DisableSearchBoxSuggestions",
                    1,
                ),
                reg_dword(
                    RegistryHive::Hkcu,
                    r"Software\Microsoft\Windows\CurrentVersion\Search",
                    "BingSearchEnabled",
                    0,
                ),
            ],
        },
        DebloatRule {
            id: "search.widgets_hide".into(),
            name: "隐藏任务栏 Widgets（小组件/资讯流）".into(),
            description: "隐藏任务栏小组件入口并减少 MSN 资讯流后台刷新占用。".into(),
            impact_note: "隐藏后可在任务栏设置或快照回滚中随时恢复。".into(),
            category: DebloatCategory::AdsAndSuggestions,
            risk: DebloatRisk::Safe,
            scope: PrivilegeScope::UserScope,
            requires_admin: false,
            min_os_build: None,
            max_os_build: None,
            targets: vec![
                reg_dword(RegistryHive::Hkcu, EXPLORER_ADV, "TaskbarDa", 0),
                reg_dword(
                    RegistryHive::Hkcu,
                    r"Software\Microsoft\Windows\CurrentVersion\Feeds",
                    "ShellFeedsTaskbarViewMode",
                    2,
                ),
            ],
        },
        DebloatRule {
            id: "edge.sidebar_shopping".into(),
            name: "关闭 Edge 侧边栏与购物推荐".into(),
            description: "通过官方 Policy 键关闭 Microsoft Edge 侧边栏及购物比价推广。".into(),
            impact_note: "重启 Edge 后生效，不影响浏览历史、扩展与同步功能。".into(),
            category: DebloatCategory::AdsAndSuggestions,
            risk: DebloatRisk::Safe,
            scope: PrivilegeScope::AdminScope,
            requires_admin: true,
            min_os_build: None,
            max_os_build: None,
            targets: vec![
                reg_dword(RegistryHive::Hkcu, EDGE_POLICY, "HubsSidebarEnabled", 0),
                reg_dword(
                    RegistryHive::Hkcu,
                    EDGE_POLICY,
                    "EdgeShoppingAssistantEnabled",
                    0,
                ),
            ],
        },
        DebloatRule {
            id: "edge.startup_boost_and_background".into(),
            name: "关闭 Edge 启动增强与后台驻留".into(),
            description: "阻止 Microsoft Edge 开机静默预加载与关闭窗口后继续常驻内存。".into(),
            impact_note: "冷启动 Edge 可能略慢零点几秒，但可显著减少后台内存占用。".into(),
            category: DebloatCategory::AdsAndSuggestions,
            risk: DebloatRisk::Safe,
            scope: PrivilegeScope::AdminScope,
            requires_admin: true,
            min_os_build: None,
            max_os_build: None,
            targets: vec![
                reg_dword(RegistryHive::Hkcu, EDGE_POLICY, "StartupBoostEnabled", 0),
                reg_dword(RegistryHive::Hkcu, EDGE_POLICY, "BackgroundModeEnabled", 0),
            ],
        },
        // ===================== Confirm 级：AI 与后台（4 条） =====================
        DebloatRule {
            id: "ai.disable_copilot".into(),
            name: "禁用 Windows Copilot".into(),
            description: "通过系统策略关闭 Windows Copilot 侧边栏与后台唤醒入口。".into(),
            impact_note: "关闭后任务栏与快捷键将不再呼出 Copilot，可通过快照一键恢复。".into(),
            category: DebloatCategory::AiAndBackground,
            risk: DebloatRisk::Confirm,
            scope: PrivilegeScope::AdminScope,
            requires_admin: true,
            min_os_build: Some(22621),
            max_os_build: None,
            targets: vec![
                reg_dword(
                    RegistryHive::Hkcu,
                    r"Software\Policies\Microsoft\Windows\WindowsCopilot",
                    "TurnOffWindowsCopilot",
                    1,
                ),
                reg_dword(
                    RegistryHive::Hklm,
                    r"SOFTWARE\Policies\Microsoft\Windows\WindowsCopilot",
                    "TurnOffWindowsCopilot",
                    1,
                ),
            ],
        },
        DebloatRule {
            id: "ai.disable_recall".into(),
            name: "禁用 Windows Recall 快照分析".into(),
            description: "通过 WindowsAI 策略禁止后台周期性截屏与本地 AI 快照索引。".into(),
            impact_note:
                "仅适用于 Windows 11 24H2（Build 26100+），禁用后无法使用 Recall 时间线检索。"
                    .into(),
            category: DebloatCategory::AiAndBackground,
            risk: DebloatRisk::Confirm,
            scope: PrivilegeScope::AdminScope,
            requires_admin: true,
            min_os_build: Some(26100),
            max_os_build: None,
            targets: vec![
                reg_dword(
                    RegistryHive::Hkcu,
                    r"Software\Policies\Microsoft\Windows\WindowsAI",
                    "DisableAIDataAnalysis",
                    1,
                ),
                reg_dword(
                    RegistryHive::Hklm,
                    r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI",
                    "DisableAIDataAnalysis",
                    1,
                ),
            ],
        },
        DebloatRule {
            id: "ai.disable_wsaifabric_svc".into(),
            name: "阻止 WSAIFabricSvc AI 后台服务自启".into(),
            description: "将 Windows AI Fabric 服务启动类型设为禁用，降低空闲内存与 CPU 占用。"
                .into(),
            impact_note: "依赖本地 Windows AI Fabric 的新特性（如部分系统 AI 预览功能）将不可用。"
                .into(),
            category: DebloatCategory::AiAndBackground,
            risk: DebloatRisk::Confirm,
            scope: PrivilegeScope::AdminScope,
            requires_admin: true,
            min_os_build: Some(26100),
            max_os_build: None,
            targets: vec![RuleTarget::Service {
                service_name: "WSAIFabricSvc".into(),
                desired_start_type: ServiceStartType::Disabled,
            }],
        },
        DebloatRule {
            id: "ai.disable_xbox_game_bar".into(),
            name: "关闭 Xbox Game Bar 后台录制覆盖层".into(),
            description: "关闭游戏内 GameDVR 后台录制与叠加层，释放 GPU/内存开销。".into(),
            impact_note: "关闭后 Win+G 录制功能将停用，不影响游戏本体及 Xbox 手柄连接。".into(),
            category: DebloatCategory::AiAndBackground,
            risk: DebloatRisk::Confirm,
            scope: PrivilegeScope::UserScope,
            requires_admin: false,
            min_os_build: None,
            max_os_build: None,
            targets: vec![
                reg_dword(
                    RegistryHive::Hkcu,
                    r"Software\Microsoft\Windows\CurrentVersion\GameDVR",
                    "AppCaptureEnabled",
                    0,
                ),
                reg_dword(
                    RegistryHive::Hkcu,
                    r"System\GameConfigStore",
                    "GameDVR_Enabled",
                    0,
                ),
            ],
        },
        // ===================== Confirm 级：诊断与遥测（7 条） =====================
        DebloatRule {
            id: "telemetry.minimal_level".into(),
            name: "将系统遥测级别降至安全最低档".into(),
            description: "通过 DataCollection 策略将 Windows 诊断数据上报降至最低允许级别。".into(),
            impact_note:
                "家庭版/专业版将降为仅发送基础必需诊断数据，可能限制 Windows 预览体验计划参与。"
                    .into(),
            category: DebloatCategory::Telemetry,
            risk: DebloatRisk::Confirm,
            scope: PrivilegeScope::AdminScope,
            requires_admin: true,
            min_os_build: None,
            max_os_build: None,
            targets: vec![reg_dword(
                RegistryHive::Hklm,
                r"SOFTWARE\Policies\Microsoft\Windows\DataCollection",
                "AllowTelemetry",
                0,
            )],
        },
        DebloatRule {
            id: "telemetry.disable_feedback".into(),
            name: "关闭 Windows 反馈频率弹窗".into(),
            description: "禁止系统定期弹出“您对 Windows 的体验如何”评分反馈请求。".into(),
            impact_note: "纯通知降噪，不影响手动打开反馈中心提交问题。".into(),
            category: DebloatCategory::Telemetry,
            risk: DebloatRisk::Confirm,
            scope: PrivilegeScope::UserScope,
            requires_admin: false,
            min_os_build: None,
            max_os_build: None,
            targets: vec![reg_dword(
                RegistryHive::Hkcu,
                r"Software\Microsoft\Siuf\Rules",
                "NumberOfSIUFInPeriod",
                0,
            )],
        },
        DebloatRule {
            id: "telemetry.disable_diagtrack_svc".into(),
            name: "停用诊断遥测服务（DiagTrack）".into(),
            description:
                "禁用 Connected User Experiences and Telemetry 服务，减少后台磁盘与网络活动。"
                    .into(),
            impact_note:
                "将停止向 Microsoft 上报使用遥测与部分体验诊断数据，可通过快照恢复原启动类型。"
                    .into(),
            category: DebloatCategory::Telemetry,
            risk: DebloatRisk::Confirm,
            scope: PrivilegeScope::AdminScope,
            requires_admin: true,
            min_os_build: None,
            max_os_build: None,
            targets: vec![RuleTarget::Service {
                service_name: "DiagTrack".into(),
                desired_start_type: ServiceStartType::Disabled,
            }],
        },
        DebloatRule {
            id: "telemetry.disable_dmwappush_svc".into(),
            name: "停用 WAP 推送遥测路由服务（dmwappushservice）".into(),
            description: "禁用设备管理无线应用协议推送消息路由服务。".into(),
            impact_note: "企业 MDM 托管设备如需远程策略推送请保持启用；个人设备通常无需使用。"
                .into(),
            category: DebloatCategory::Telemetry,
            risk: DebloatRisk::Confirm,
            scope: PrivilegeScope::AdminScope,
            requires_admin: true,
            min_os_build: None,
            max_os_build: None,
            targets: vec![RuleTarget::Service {
                service_name: "dmwappushservice".into(),
                desired_start_type: ServiceStartType::Disabled,
            }],
        },
        DebloatRule {
            id: "telemetry.task_consolidator".into(),
            name: "停用客户体验改善汇总计划任务（Consolidator）".into(),
            description: "禁用后台定期收集并上传客户体验改善计划（CEIP）数据的计划任务。".into(),
            impact_note: "仅停用遥测汇总任务，不影响系统稳定性。".into(),
            category: DebloatCategory::Telemetry,
            risk: DebloatRisk::Confirm,
            scope: PrivilegeScope::AdminScope,
            requires_admin: true,
            min_os_build: None,
            max_os_build: None,
            targets: vec![RuleTarget::ScheduledTask {
                task_path:
                    r"\Microsoft\Windows\Customer Experience Improvement Program\Consolidator"
                        .into(),
                desired_enabled: false,
            }],
        },
        DebloatRule {
            id: "telemetry.task_usb_ceip".into(),
            name: "停用 USB 客户体验遥测计划任务（UsbCeip）".into(),
            description: "禁用收集 USB 设备使用统计信息的计划任务。".into(),
            impact_note: "不影响任何 USB 设备的正常识别与供电传输。".into(),
            category: DebloatCategory::Telemetry,
            risk: DebloatRisk::Confirm,
            scope: PrivilegeScope::AdminScope,
            requires_admin: true,
            min_os_build: None,
            max_os_build: None,
            targets: vec![RuleTarget::ScheduledTask {
                task_path: r"\Microsoft\Windows\Customer Experience Improvement Program\UsbCeip"
                    .into(),
                desired_enabled: false,
            }],
        },
        DebloatRule {
            id: "telemetry.task_compat_appraiser".into(),
            name: "停用应用兼容性遥测计划任务（Microsoft Compatibility Appraiser）".into(),
            description: "禁用周期性扫描全盘程序兼容性信息的遥测计划任务，减少空闲磁盘 I/O。"
                .into(),
            impact_note: "大版本升级前如需系统自动评估兼容性，可先通过快照重新启用。".into(),
            category: DebloatCategory::Telemetry,
            risk: DebloatRisk::Confirm,
            scope: PrivilegeScope::AdminScope,
            requires_admin: true,
            min_os_build: None,
            max_os_build: None,
            targets: vec![RuleTarget::ScheduledTask {
                task_path:
                    r"\Microsoft\Windows\Application Experience\Microsoft Compatibility Appraiser"
                        .into(),
                desired_enabled: false,
            }],
        },
        // ===================== Confirm 级：白名单预装 UWP 卸载（7 条） =====================
        appx_rule(
            "appx.bing_news",
            "卸载预装 Microsoft News（资讯）",
            "移除系统预装的新闻资讯 UWP 应用及其后台推送。",
            "Microsoft.BingNews_8wekyb3d8bbwe",
            "Microsoft.BingNews",
            "9WZDNCRFHVFW",
        ),
        appx_rule(
            "appx.bing_weather",
            "卸载预装 MSN 天气",
            "移除系统预装的 MSN 天气 UWP 应用。",
            "Microsoft.BingWeather_8wekyb3d8bbwe",
            "Microsoft.BingWeather",
            "9WZDNCRFJ3Q2",
        ),
        appx_rule(
            "appx.clipchamp",
            "卸载预装 Clipchamp 视频编辑器",
            "移除系统预装的 Clipchamp 在线视频编辑器封装应用。",
            "Clipchamp.Clipchamp_yxz26nhyzhsrt",
            "Clipchamp.Clipchamp",
            "9P1J8S7CCWWT",
        ),
        appx_rule(
            "appx.solitaire",
            "卸载预装纸牌合集（Solitaire Collection）",
            "移除系统预装的 Microsoft Solitaire Collection 休闲游戏。",
            "Microsoft.MicrosoftSolitaireCollection_8wekyb3d8bbwe",
            "Microsoft.MicrosoftSolitaireCollection",
            "9WZDNCRFHWD2",
        ),
        appx_rule(
            "appx.microsoft_family",
            "卸载预装 Microsoft Family Safety",
            "移除家庭安全守护预装客户端（无需家长控制时可安全移除）。",
            "MicrosoftCorporationII.MicrosoftFamily_8wekyb3d8bbwe",
            "MicrosoftCorporationII.MicrosoftFamily",
            "9PDJDJS743XF",
        ),
        appx_rule(
            "appx.teams_personal",
            "卸载预装 Microsoft Teams 个人版",
            "移除 Win11 预装的 Teams 个人版聊天客户端（不影响工作/学校版 Teams）。",
            "MicrosoftTeams_8wekyb3d8bbwe",
            "MicrosoftTeams",
            "XP8BT8DW290MPQ",
        ),
        appx_rule(
            "appx.feedback_hub",
            "卸载预装 Windows 反馈中心",
            "移除 Windows 反馈中心预装应用。",
            "Microsoft.WindowsFeedbackHub_8wekyb3d8bbwe",
            "Microsoft.WindowsFeedbackHub",
            "9NBLGGH4R32N",
        ),
    ]
}

/// 按 ID 查找内置声明式瘦身规则。
pub fn find_rule(rule_id: &str) -> Option<DebloatRule> {
    builtin_rules().into_iter().find(|r| r.id == rule_id)
}

/// 返回全部 Safe 级规则 ID（供“一键去广告”快捷入口使用）。
pub fn safe_rule_ids() -> Vec<String> {
    builtin_rules()
        .into_iter()
        .filter(|r| r.risk == DebloatRisk::Safe && !is_rule_forbidden(r))
        .map(|r| r.id)
        .collect()
}
