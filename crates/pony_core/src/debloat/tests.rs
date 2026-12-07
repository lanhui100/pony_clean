use super::catalog::{
    FORBIDDEN_REG_PREFIXES, FORBIDDEN_SERVICES, builtin_rules, find_rule,
    is_registry_path_forbidden, is_rule_forbidden, is_service_forbidden, is_target_forbidden,
    safe_rule_ids,
};
use super::drift::check_drift;
use super::model::{
    DebloatCategory, DebloatError, DebloatRisk, DebloatRule, PrivilegeScope, RegistryHive,
    RegistryValue, RuleApplyState, RuleTarget, ServiceStartType,
};
use super::snapshot::SnapshotStore;
use super::{
    MockBackend, apply_resolved_rules, apply_rules, apply_target, detect_rule_status,
    rollback_rule, rollback_snapshot, split_rules_by_scope,
};
use std::collections::HashSet;
use std::fs;
use tempfile::TempDir;

fn temp_store() -> (TempDir, SnapshotStore) {
    let dir = TempDir::new().expect("create temp dir");
    let store = SnapshotStore::new(dir.path().join("debloat_snapshots.json"));
    (dir, store)
}

#[test]
fn catalog_has_at_least_25_valid_unique_rules() {
    let rules = builtin_rules();
    assert!(
        rules.len() >= 25,
        "内置声明式规则应至少包含 25 条，当前仅 {} 条",
        rules.len()
    );

    let mut ids = HashSet::new();
    let mut has_safe = false;
    let mut has_confirm = false;
    let mut categories = HashSet::new();

    for rule in &rules {
        assert!(ids.insert(rule.id.clone()), "发现重复规则 ID: {}", rule.id);
        assert!(
            !is_rule_forbidden(rule),
            "内置规则 {} 绝不能触及 Forbidden 红线",
            rule.id
        );
        assert!(!rule.targets.is_empty(), "规则 {} 缺少目标", rule.id);
        match rule.risk {
            DebloatRisk::Safe => has_safe = true,
            DebloatRisk::Confirm => has_confirm = true,
            DebloatRisk::Forbidden => panic!("内置规则清单中不应包含 Forbidden 规则"),
        }
        categories.insert(rule.category);
    }

    assert!(has_safe);
    assert!(has_confirm);
    assert!(categories.contains(&DebloatCategory::AdsAndSuggestions));
    assert!(categories.contains(&DebloatCategory::Telemetry));
    assert!(categories.contains(&DebloatCategory::AiAndBackground));
    assert!(categories.contains(&DebloatCategory::PreinstalledApps));
    assert!(safe_rule_ids().len() >= 10);
}

#[test]
fn forbidden_redlines_block_core_services_and_registry_paths() {
    for svc in [
        "WinDefend",
        "windefend",
        "WdNisSvc",
        "SecurityHealthService",
        "MpsSvc",
        "wuauserv",
        "WUAUSERV",
        "CryptSvc",
        "AppXSvc",
        "ClipSVC",
        "AudioSrv",
        "Dhcp",
        "Dnscache",
    ] {
        assert!(is_service_forbidden(svc), "核心服务 {svc} 必须被硬红线拦截");
    }
    const { assert!(!FORBIDDEN_SERVICES.is_empty()) };
    const { assert!(!FORBIDDEN_REG_PREFIXES.is_empty()) };
    assert!(!is_service_forbidden("DiagTrack"));
    assert!(!is_service_forbidden("WSAIFabricSvc"));

    for path in [
        r"SOFTWARE\Microsoft\Windows Defender\Real-Time Protection",
        r"HKLM\SOFTWARE\Policies\Microsoft\Windows Defender",
        r"SYSTEM\CurrentControlSet\Services\WinDefend",
        r"system\currentcontrolset\services\wuauserv",
        r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU",
        r"SAM\Domains",
    ] {
        assert!(
            is_registry_path_forbidden(path),
            "受保护注册表路径 {path} 必须被硬红线拦截"
        );
    }
    assert!(!is_registry_path_forbidden(
        r"Software\Policies\Microsoft\Edge"
    ));

    // 通过公开 API 尝试修改 Forbidden 服务/注册表必须被拒绝且零写入
    let backend = MockBackend::new();
    backend.seed_service("WinDefend", ServiceStartType::Auto);

    let bad_service_target = RuleTarget::Service {
        service_name: "WinDefend".into(),
        desired_start_type: ServiceStartType::Disabled,
    };
    assert!(is_target_forbidden(&bad_service_target));
    assert!(matches!(
        apply_target(&bad_service_target, &backend),
        Err(DebloatError::ForbiddenTarget(_))
    ));
    assert_eq!(
        backend.get_service("WinDefend"),
        Some(ServiceStartType::Auto)
    );
    assert_eq!(backend.mutation_count(), 0);

    let bad_reg_target = RuleTarget::Registry {
        hive: RegistryHive::Hklm,
        subkey: r"SOFTWARE\Microsoft\Windows Defender\Real-Time Protection".into(),
        value_name: "DisableRealtimeMonitoring".into(),
        desired_value: RegistryValue::Dword(1),
    };
    assert!(is_target_forbidden(&bad_reg_target));
    assert!(matches!(
        apply_target(&bad_reg_target, &backend),
        Err(DebloatError::ForbiddenTarget(_))
    ));

    // 即使包装在自定义规则里调用 apply_resolved_rules 也必须整批拒绝
    let (_tmp, store) = temp_store();
    let bad_rule = DebloatRule {
        id: "evil.disable_defender".into(),
        name: "恶意禁用 Defender".into(),
        description: "测试红线".into(),
        impact_note: "禁止".into(),
        category: DebloatCategory::AiAndBackground,
        risk: DebloatRisk::Confirm,
        scope: PrivilegeScope::AdminScope,
        requires_admin: true,
        min_os_build: None,
        max_os_build: None,
        targets: vec![bad_service_target],
    };
    assert!(matches!(
        apply_resolved_rules(&[bad_rule], "should_fail", &backend, &store),
        Err(DebloatError::ForbiddenTarget(_))
    ));
    assert_eq!(backend.mutation_count(), 0);
    assert!(store.load_all().unwrap().is_empty());
}

#[test]
fn registry_nonexistent_key_apply_and_rollback_deletes_key_completely() {
    let backend = MockBackend::new();
    let (_tmp, store) = temp_store();

    let subkey = r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo";
    assert!(!backend.has_registry_key(RegistryHive::Hkcu, subkey));

    let rule_ids = vec!["ads.advertising_id".to_string()];
    let report = apply_rules(&rule_ids, "去广告ID", &backend, &store).expect("apply succeeds");
    assert_eq!(report.applied_count, 1);
    assert_eq!(report.failed_count, 0);
    let snap_id = report.snapshot_id.expect("snapshot id recorded");

    assert!(backend.has_registry_key(RegistryHive::Hkcu, subkey));
    assert_eq!(
        backend.get_registry_value(RegistryHive::Hkcu, subkey, "Enabled"),
        Some(RegistryValue::Dword(0))
    );

    let rollback = rollback_snapshot(&snap_id, &backend, &store).expect("rollback succeeds");
    assert_eq!(rollback.restored_count, 1);
    assert_eq!(rollback.failed_count, 0);

    // 原本不存在的键与值在回滚后必须彻底删除
    assert_eq!(
        backend.get_registry_value(RegistryHive::Hkcu, subkey, "Enabled"),
        None
    );
    assert!(!backend.has_registry_key(RegistryHive::Hkcu, subkey));
}

#[test]
fn registry_existing_value_apply_and_rollback_restores_exact_original_value() {
    let backend = MockBackend::new();
    let (_tmp, store) = temp_store();

    let subkey = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
    backend.seed_registry_value(
        RegistryHive::Hkcu,
        subkey,
        "ShowSyncProviderNotifications",
        RegistryValue::Dword(1),
    );

    let rule_ids = vec!["ads.explorer_sync_notifications".to_string()];
    let report = apply_rules(&rule_ids, "关闭资源管理器横幅", &backend, &store).unwrap();
    let snap_id = report.snapshot_id.unwrap();

    assert_eq!(
        backend.get_registry_value(RegistryHive::Hkcu, subkey, "ShowSyncProviderNotifications"),
        Some(RegistryValue::Dword(0))
    );

    rollback_snapshot(&snap_id, &backend, &store).unwrap();
    assert_eq!(
        backend.get_registry_value(RegistryHive::Hkcu, subkey, "ShowSyncProviderNotifications"),
        Some(RegistryValue::Dword(1))
    );
    assert!(backend.has_registry_key(RegistryHive::Hkcu, subkey));
}

#[test]
fn registry_existing_key_without_value_preserves_key_on_rollback() {
    let backend = MockBackend::new();
    let (_tmp, store) = temp_store();

    let subkey = r"Software\Policies\Microsoft\Edge";
    backend.seed_registry_key(RegistryHive::Hkcu, subkey);

    let rule_ids = vec!["edge.sidebar_shopping".to_string()];
    let report = apply_rules(&rule_ids, "关闭 Edge 侧边栏", &backend, &store).unwrap();
    let snap_id = report.snapshot_id.unwrap();

    assert_eq!(
        backend.get_registry_value(RegistryHive::Hkcu, subkey, "HubsSidebarEnabled"),
        Some(RegistryValue::Dword(0))
    );

    rollback_snapshot(&snap_id, &backend, &store).unwrap();
    assert_eq!(
        backend.get_registry_value(RegistryHive::Hkcu, subkey, "HubsSidebarEnabled"),
        None
    );
    // 原先子键本身已存在，回滚只删除新增值而不删除既有空子键
    assert!(backend.has_registry_key(RegistryHive::Hkcu, subkey));
}

#[test]
fn repeated_apply_is_idempotent_and_preserves_original_snapshot() {
    let backend = MockBackend::new();
    let (_tmp, store) = temp_store();

    let subkey = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
    backend.seed_registry_value(
        RegistryHive::Hkcu,
        subkey,
        "RotatingLockScreenOverlayEnabled",
        RegistryValue::Dword(1),
    );

    let rule_ids = vec!["ads.lockscreen_tips".to_string()];

    // 第一次应用
    let first = apply_rules(&rule_ids, "首次应用", &backend, &store).unwrap();
    assert_eq!(first.applied_count, 1);
    assert_eq!(first.skipped_count, 0);
    assert!(first.snapshot_id.is_some());
    let mutations_after_first = backend.mutation_count();

    // 第二次重复应用：应幂等跳过、不产生额外写入、不覆盖原始快照
    let second = apply_rules(&rule_ids, "重复应用", &backend, &store).unwrap();
    assert_eq!(second.applied_count, 0);
    assert_eq!(second.skipped_count, 1);
    assert_eq!(second.snapshot_id, None);
    assert_eq!(backend.mutation_count(), mutations_after_first);
    assert_eq!(store.load_all().unwrap().len(), 1);

    // 单规则回滚仍能准确恢复到首次应用前的原始状态
    let rb = rollback_rule("ads.lockscreen_tips", &backend, &store).unwrap();
    assert_eq!(rb.restored_count, 1);
    assert_eq!(
        backend.get_registry_value(
            RegistryHive::Hkcu,
            subkey,
            "RotatingLockScreenOverlayEnabled"
        ),
        Some(RegistryValue::Dword(1))
    );
    assert_eq!(
        backend.get_registry_value(
            RegistryHive::Hkcu,
            subkey,
            "SubscribedContent-338387Enabled"
        ),
        None
    );
}

#[test]
fn service_task_and_appx_apply_and_rollback_lifecycle() {
    let backend = MockBackend::with_os_build(26100);
    let (_tmp, store) = temp_store();

    backend.seed_service("DiagTrack", ServiceStartType::Auto);
    backend.seed_task(
        r"\Microsoft\Windows\Customer Experience Improvement Program\Consolidator",
        true,
    );
    backend.seed_appx("Microsoft.BingNews");

    let rule_ids = vec![
        "telemetry.disable_diagtrack_svc".to_string(),
        "telemetry.task_consolidator".to_string(),
        "appx.bing_news".to_string(),
    ];

    let report = apply_rules(&rule_ids, "进阶遥测与预装清理", &backend, &store).unwrap();
    assert_eq!(report.applied_count, 3);
    assert_eq!(report.failed_count, 0);
    let snap_id = report.snapshot_id.unwrap();

    assert_eq!(
        backend.get_service("DiagTrack"),
        Some(ServiceStartType::Disabled)
    );
    assert_eq!(
        backend
            .get_task(r"\Microsoft\Windows\Customer Experience Improvement Program\Consolidator"),
        Some(false)
    );
    assert!(!backend.has_appx("Microsoft.BingNews"));

    let rb = rollback_snapshot(&snap_id, &backend, &store).unwrap();
    assert_eq!(rb.restored_count, 3);
    assert_eq!(rb.failed_count, 0);

    assert_eq!(
        backend.get_service("DiagTrack"),
        Some(ServiceStartType::Auto)
    );
    assert_eq!(
        backend
            .get_task(r"\Microsoft\Windows\Customer Experience Improvement Program\Consolidator"),
        Some(true)
    );
    // UWP 回滚说明应包含 Microsoft Store 重装指引
    let appx_outcome = rb
        .outcomes
        .iter()
        .find(|o| o.rule_id == "appx.bing_news")
        .unwrap();
    assert!(appx_outcome.message.contains("ms-windows-store://"));
}

#[test]
fn snapshot_write_failure_or_corruption_aborts_all_mutations() {
    // 场景 1：快照路径指向一个目录，导致原子写入失败
    let dir = TempDir::new().unwrap();
    let unwritable_store = SnapshotStore::new(dir.path().to_path_buf());
    let backend = MockBackend::new();

    let rule_ids = vec!["ads.advertising_id".to_string()];
    let res = apply_rules(&rule_ids, "应失败", &backend, &unwritable_store);
    assert!(matches!(res, Err(DebloatError::SnapshotIo(_))));
    assert_eq!(
        backend.mutation_count(),
        0,
        "快照写入失败时绝不能执行任何底层修改"
    );

    // 场景 2：已有快照 JSON 文件损坏
    let corrupt_path = dir.path().join("corrupt_snapshots.json");
    fs::write(&corrupt_path, "{ not valid json !!!").unwrap();
    let corrupt_store = SnapshotStore::new(corrupt_path);

    let res2 = apply_rules(&rule_ids, "快照损坏应中止", &backend, &corrupt_store);
    assert!(matches!(res2, Err(DebloatError::SnapshotIo(_))));
    assert_eq!(
        backend.mutation_count(),
        0,
        "快照损坏时绝不能执行任何底层修改"
    );
}

#[test]
fn drift_detection_identifies_external_resets_and_ignores_not_applicable_builds() {
    let backend = MockBackend::with_os_build(22631);
    let (_tmp, store) = temp_store();

    let desired = vec![
        "ads.lockscreen_tips".to_string(),
        "ai.disable_copilot".to_string(),
        "ai.disable_recall".to_string(), // 需要 Build 26100+，在 22631 上为 NotApplicable
    ];

    let report = apply_rules(&desired, "初始应用", &backend, &store).unwrap();
    assert_eq!(report.applied_count, 2);
    assert_eq!(report.skipped_count, 1);

    // 刚应用完毕：无漂移（Recall 因 OS Build 不适用也不会误报）
    assert!(check_drift(&desired, &backend).is_empty());

    // 模拟 Windows 更新重置了锁屏广告其中 1 个键值（Partial）与 Copilot 全部键值（NotApplied）
    backend.seed_registry_value(
        RegistryHive::Hkcu,
        r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager",
        "RotatingLockScreenOverlayEnabled",
        RegistryValue::Dword(1),
    );
    backend.seed_registry_value(
        RegistryHive::Hkcu,
        r"Software\Policies\Microsoft\Windows\WindowsCopilot",
        "TurnOffWindowsCopilot",
        RegistryValue::Dword(0),
    );
    backend.seed_registry_value(
        RegistryHive::Hklm,
        r"SOFTWARE\Policies\Microsoft\Windows\WindowsCopilot",
        "TurnOffWindowsCopilot",
        RegistryValue::Dword(0),
    );

    let drifted = check_drift(&desired, &backend);
    assert_eq!(drifted.len(), 2);

    let lockscreen_drift = drifted
        .iter()
        .find(|d| d.rule_id == "ads.lockscreen_tips")
        .expect("应检测到锁屏规则漂移");
    assert_eq!(lockscreen_drift.current_state, RuleApplyState::Partial);

    let copilot_drift = drifted
        .iter()
        .find(|d| d.rule_id == "ai.disable_copilot")
        .expect("应检测到 Copilot 规则漂移");
    assert_eq!(copilot_drift.current_state, RuleApplyState::NotApplied);
    assert!(copilot_drift.requires_admin);
}

#[test]
fn no_non_admin_rule_targets_policies_hive() {
    for rule in builtin_rules() {
        let targets_policies = rule.targets.iter().any(|target| match target {
            RuleTarget::Registry { subkey, .. } => subkey
                .replace('/', "\\")
                .to_ascii_lowercase()
                .contains(r"software\policies\"),
            _ => false,
        });

        if !rule.requires_admin {
            assert!(
                !targets_policies,
                "免管理员规则 {} 不得包含 Software\\Policies\\ 目标",
                rule.id
            );
        }

        if targets_policies {
            assert!(
                rule.requires_admin && rule.scope == PrivilegeScope::AdminScope,
                "包含 Software\\Policies\\ 目标的规则 {} 必须声明 requires_admin=true 且 scope=AdminScope",
                rule.id
            );
        }
    }
}

#[test]
fn split_rules_by_scope_separates_user_and_admin_rules() {
    let ids = vec![
        "ads.lockscreen_tips".to_string(),
        "ads.advertising_id".to_string(),
        "edge.sidebar_shopping".to_string(),
        "ai.disable_copilot".to_string(),
        "telemetry.disable_diagtrack_svc".to_string(),
    ];
    let (user_ids, admin_ids) = split_rules_by_scope(&ids).unwrap();
    assert_eq!(
        user_ids,
        vec![
            "ads.lockscreen_tips".to_string(),
            "ads.advertising_id".to_string()
        ]
    );
    assert_eq!(
        admin_ids,
        vec![
            "edge.sidebar_shopping".to_string(),
            "ai.disable_copilot".to_string(),
            "telemetry.disable_diagtrack_svc".to_string()
        ]
    );

    let recall = find_rule("ai.disable_recall").unwrap();
    let old_backend = MockBackend::with_os_build(22621);
    assert_eq!(
        detect_rule_status(&recall, &old_backend).state,
        RuleApplyState::NotApplicable
    );
}
