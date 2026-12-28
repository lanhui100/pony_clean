use super::*;

#[test]
fn test_system_drive_returns_valid() {
    let d = system_drive();
    assert_eq!(d.len(), 2, "system drive should be like 'C:'");
    assert!(d.ends_with(':'), "should end with colon");
}

#[test]
fn test_expand_temp() {
    let result = expand_env("%TEMP%\\test");
    assert!(!result.contains("%TEMP%"), "TEMP should be expanded");
    assert!(result.ends_with("\\test"), "suffix should be preserved");
}

#[test]
fn test_expand_windir() {
    let result = expand_env("%WINDIR%\\Temp");
    assert!(!result.contains("%WINDIR%"), "WINDIR should be expanded");
    assert!(result.ends_with("\\Temp"), "suffix should be preserved");
}

#[test]
fn test_expand_localappdata() {
    let result = expand_env("%LOCALAPPDATA%\\test");
    assert!(!result.contains("%LOCALAPPDATA%"));
}

#[test]
fn test_expand_systemdrive() {
    let result = expand_env("%SYSTEMDRIVE%\\Test");
    assert!(!result.contains("%SYSTEMDRIVE%"));
    assert!(result.ends_with("\\Test"));
}

#[test]
fn test_expand_no_vars() {
    assert_eq!(expand_env("plain path"), "plain path");
}

#[test]
fn test_is_path_protected_system32_config() {
    // config 子路径应受保护
    assert!(is_path_protected(Path::new(
        r"C:\Windows\System32\config\SAM"
    )));
    // System32 根不再有宽保护，但关键子路径受保护
    assert!(
        !is_path_protected(Path::new(r"C:\Windows\System32\LogFiles\some.log")),
        "LogFiles 应允许扫描"
    );
}

#[test]
fn test_is_path_protected_installer() {
    assert!(is_path_protected(Path::new(
        r"C:\Windows\Installer\some.msi"
    )));
}

#[test]
fn test_is_path_protected_winsxs() {
    assert!(is_path_protected(Path::new(r"C:\Windows\WinSxS\amd64_foo")));
}

#[test]
fn test_is_path_protected_tasks() {
    assert!(is_path_protected(Path::new(
        r"C:\Windows\System32\Tasks\SomeTask"
    )));
}

#[test]
fn test_is_path_protected_program_files() {
    assert!(is_path_protected(Path::new(r"C:\Program Files\SomeApp")));
    assert!(is_path_protected(Path::new(
        r"C:\Program Files (x86)\SomeApp"
    )));
}

#[test]
fn test_is_path_protected_windows_apps() {
    assert!(is_path_protected(Path::new(
        r"C:\Program Files\WindowsApps\SomePkg"
    )));
}

#[serial_test::serial]
#[test]
fn test_is_path_not_protected() {
    let temp = std::env::var("TEMP").unwrap_or_else(|_| r"C:\Temp".to_string());
    assert!(!is_path_protected(Path::new(&temp)));
}

#[serial_test::serial]
#[test]
fn test_is_path_allowed_valid() {
    let targets = vec![ScanTarget::new(
        "t".into(),
        "%TEMP%",
        SafetyLevel::Safe,
        Category::Temp,
        "".into(),
    )];
    let temp = std::env::var("TEMP").unwrap();
    let test_path = PathBuf::from(&temp).join("test.txt");
    assert!(is_path_allowed(&test_path, &targets));
}

#[test]
fn test_is_path_allowed_rejected() {
    let targets = vec![ScanTarget::new(
        "t".into(),
        "%TEMP%",
        SafetyLevel::Safe,
        Category::Temp,
        "".into(),
    )];
    assert!(!is_path_allowed(
        Path::new(r"C:\Windows\System32\test.dll".into()),
        &targets,
    ));
}

#[test]
fn test_is_path_allowed_cache_category() {
    let targets = vec![ScanTarget::new(
        "t".into(),
        "%LOCALAPPDATA%\\Google\\Chrome",
        SafetyLevel::Safe,
        Category::Cache,
        "".into(),
    )];
    let local = std::env::var("LOCALAPPDATA").unwrap();
    let test_path = PathBuf::from(&local).join("Google\\Chrome\\Cache\\f_000001");
    assert!(is_path_allowed(&test_path, &targets));
}

#[serial_test::serial]
#[test]
fn test_resolve_targets_excludes_forbidden() {
    // 固定 TEMP 为完整路径：GitHub runner 的 TEMP 是 8.3 短名（RUNNER~1），
    // canonicalize 展开后与原始值不匹配会导致 verify_env_path_inner 失败
    temp_env::with_var("TEMP", Some("C:\\TestTemp"), || {
        let targets = vec![
            ScanTarget::new(
                "temp".into(),
                "%TEMP%",
                SafetyLevel::Safe,
                Category::Temp,
                "".into(),
            ),
            ScanTarget::new(
                "sys32".into(),
                "C:\\Windows\\System32",
                SafetyLevel::Forbidden,
                Category::Temp,
                "".into(),
            ),
        ];
        let resolved = resolve_targets(&targets);
        // 应包含指向 TEMP 的路径（Safe）
        assert!(!resolved.is_empty(), "should include TEMP");
        // 应排除 System32（Forbidden）
        assert!(
            !resolved
                .iter()
                .any(|(p, _)| p.to_string_lossy().to_lowercase().contains("system32")),
            "should NOT include System32"
        );
    });
}

#[test]
fn test_resolve_targets_skips_protected() {
    let sys_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    // 使用 config（在 PROTECTED_PREFIXES 中）作为受保护路径
    let protected = format!("{}\\System32\\config", sys_root);
    let targets = vec![ScanTarget::new(
        "p".into(),
        &protected,
        SafetyLevel::Safe,
        Category::Temp,
        "".into(),
    )];
    let resolved = resolve_targets(&targets);
    assert!(resolved.is_empty(), "protected path should be skipped");
}

#[test]
fn test_safety_level_ordering() {
    assert_ne!(SafetyLevel::Safe, SafetyLevel::Forbidden);
    assert_eq!(SafetyLevel::Safe, SafetyLevel::Safe);
}

#[test]
fn test_get_clean_targets_has_entries() {
    let targets = get_clean_targets();
    assert!(!targets.is_empty(), "should have at least one target");
    assert!(targets.iter().any(|t| t.level != SafetyLevel::Forbidden));
}

#[test]
fn test_cache_category_reassignment() {
    let targets = get_clean_targets();
    let cat = |id: &str| {
        targets
            .iter()
            .find(|t| t.id == id)
            .unwrap_or_else(|| panic!("target {id} missing"))
            .category
            .clone()
    };
    // 浏览器缓存：真浏览器磁盘缓存
    for id in [
        "chrome_code_cache",
        "chrome_cache",
        "chrome_cache_storage",
        "edge_code_cache",
        "edge_cache",
        "edge_cache_storage",
        "firefox_cache",
        "inet_cache",
        "inet_cache_ie",
    ] {
        assert_eq!(cat(id), Category::BrowserCache, "{id} 应为 browser_cache");
    }
    // 系统缓存：驱动备份 / 更新数据库等（不再混入浏览器缓存）
    for id in [
        "wu_download",
        "driver_store",
        "flash_cache",
        "windows_app_cache",
        "ts_client_cache",
        "wmp_cache",
        "explorer_cache",
        "uwp_inet_cache",
        "uwp_local_cache",
        "wu_datastore",
    ] {
        assert_eq!(cat(id), Category::SystemCache, "{id} 应为 system_cache");
    }
    // 内置目标不应再使用旧混合分类
    assert!(
        !targets.iter().any(|t| t.category == Category::Cache),
        "内置目标不应保留旧 cache 分类"
    );
}

#[test]
fn test_dev_cache_targets_aggregate() {
    let targets = get_clean_targets();
    let dev: Vec<&ScanTarget> = targets
        .iter()
        .filter(|t| t.category == Category::DevCache)
        .collect();
    assert_eq!(
        dev.len(),
        6,
        "dev_cache 目标应为 6 个（v0.7.0 新增 uv_cache）"
    );
    for t in &dev {
        assert!(t.aggregate, "{} 应启用聚合模式", t.id);
    }
    // 非 dev_cache 目标不聚合
    assert!(
        targets
            .iter()
            .filter(|t| t.category != Category::DevCache)
            .all(|t| !t.aggregate),
        "只有 dev_cache 目标启用聚合"
    );
}

#[test]
#[cfg(windows)]
fn test_is_file_busy() {
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("busy.bin");
    std::fs::write(&f, vec![0u8; 16]).unwrap();
    // 未占用
    assert!(!is_file_busy(&f), "unlocked file should not be busy");
    // Rust File::open 不共享删除 → 占用
    let handle = std::fs::File::open(&f).unwrap();
    assert!(is_file_busy(&f), "opened file should be busy");
    drop(handle);
    assert!(!is_file_busy(&f), "after close should be free");
}

#[test]
fn test_delete_result_default() {
    let r = DeleteResult::default();
    assert_eq!(r.success, 0);
    assert_eq!(r.failed, 0);
    assert!(r.errors.is_empty());
}

#[test]
fn test_delete_result_construction() {
    let r = DeleteResult {
        success: 5,
        failed: 2,
        errors: vec!["access denied".into()],
    };
    assert_eq!(r.success, 5);
    assert_eq!(r.failed, 2);
    assert_eq!(r.errors.len(), 1);
}

#[test]
fn test_clean_item_construction() {
    let item = CleanItem {
        path: PathBuf::from(r"C:\Temp\test.tmp"),
        size_bytes: 1024,
        level: SafetyLevel::Safe,
        category: "temp".into(),
        label: "用户临时文件".into(),
    };
    assert_eq!(item.size_bytes, 1024);
    assert_eq!(item.category, "temp");
    assert_eq!(item.label, "用户临时文件");
}

#[test]
fn test_scan_event_variants() {
    let p = ScanEvent::Progress {
        scanned: 100,
        current: "scanning...".into(),
    };
    match p {
        ScanEvent::Progress { scanned, .. } => assert_eq!(scanned, 100),
        _ => panic!("wrong variant"),
    }

    let d = ScanEvent::Done {
        total_items: 1000,
        total_bytes: 50_000_000,
        skipped_small: 42,
    };
    match d {
        ScanEvent::Done {
            total_items,
            skipped_small,
            ..
        } => {
            assert_eq!(total_items, 1000);
            assert_eq!(skipped_small, 42);
        }
        _ => panic!("wrong variant"),
    }
}

#[test]
fn test_clean_command_variants() {
    match CleanCommand::EmptyRecycleBin {
        CleanCommand::EmptyRecycleBin => {}
        _ => panic!("wrong variant"),
    }
    match CleanCommand::CancelScan {
        CleanCommand::CancelScan => {}
        _ => panic!("wrong variant"),
    }
}

// ===== S1 新增测试 =====
#[test]
fn test_new_targets_resolve() {
    let targets = get_clean_targets();
    assert_eq!(
        targets.len(),
        60,
        "should have 60 targets (54 + v0.7.0 深度资源清理 6 项；回收站改走 empty_recycle_bin, TASK-028)"
    );
    // 检查一些特定目标存在
    assert!(targets.iter().any(|t| t.id == "sys_logfiles"));
    assert!(targets.iter().any(|t| t.id == "uwp_temp"));
    assert!(targets.iter().any(|t| t.id == "downloads_old"));
    // 回收站不再作为扫描目标（TASK-028）
    assert!(!targets.iter().any(|t| t.id == "recycle_bin"));
}

#[test]
fn test_target_ids_unique() {
    let ids: Vec<String> = get_clean_targets().iter().map(|t| t.id.clone()).collect();
    let mut sorted = ids.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(ids.len(), sorted.len(), "target ids must be unique");
}

#[test]
fn test_category_serde_roundtrip() {
    assert_eq!(
        serde_json::to_value(&Category::Temp).unwrap(),
        serde_json::json!("temp")
    );
    assert_eq!(
        serde_json::to_value(&Category::Cache).unwrap(),
        serde_json::json!("cache")
    );
    assert_eq!(
        serde_json::to_value(&Category::BrowserCache).unwrap(),
        serde_json::json!("browser_cache")
    );
    assert_eq!(
        serde_json::to_value(&Category::SystemCache).unwrap(),
        serde_json::json!("system_cache")
    );
    // 旧 config.json 兼容："cache" 反序列化回 Cache 变体
    assert_eq!(
        serde_json::from_str::<Category>(r#""cache""#).unwrap(),
        Category::Cache
    );
    assert_eq!(
        serde_json::from_str::<Category>(r#""browser_cache""#).unwrap(),
        Category::BrowserCache
    );
    assert_eq!(
        serde_json::from_str::<Category>(r#""system_cache""#).unwrap(),
        Category::SystemCache
    );
    assert_eq!(
        serde_json::to_value(&Category::Logs).unwrap(),
        serde_json::json!("logs")
    );
    assert_eq!(
        serde_json::to_value(&Category::Prefetch).unwrap(),
        serde_json::json!("prefetch")
    );
    assert_eq!(
        serde_json::to_value(&Category::RecycleBin).unwrap(),
        serde_json::json!("recycle_bin")
    );
    assert_eq!(
        serde_json::to_value(&Category::OldInstall).unwrap(),
        serde_json::json!("old_install")
    );
    assert_eq!(
        serde_json::to_value(&Category::AppCache).unwrap(),
        serde_json::json!("app_cache")
    );
    assert_eq!(
        serde_json::to_value(&Category::DevCache).unwrap(),
        serde_json::json!("dev_cache")
    );
}

#[test]
fn test_category_display() {
    assert_eq!(Category::Temp.to_string(), "temp");
    assert_eq!(Category::OldInstall.to_string(), "old_install");
    assert_eq!(Category::AppCache.to_string(), "app_cache");
    assert_eq!(Category::DevCache.to_string(), "dev_cache");
    assert_eq!(Category::BrowserCache.to_string(), "browser_cache");
    assert_eq!(Category::SystemCache.to_string(), "system_cache");
    // 旧分类 Display 保持 "cache"（兼容语义不回退）
    assert_eq!(Category::Cache.to_string(), "cache");
}

#[test]
fn test_min_size_per_category() {
    assert_eq!(Category::Cache.default_min_size(), 512);
    assert_eq!(Category::BrowserCache.default_min_size(), 512);
    assert_eq!(Category::SystemCache.default_min_size(), 512);
    assert_eq!(Category::Logs.default_min_size(), 4096);
    assert_eq!(Category::Temp.default_min_size(), 1024);
    assert_eq!(Category::AppCache.default_min_size(), 1024);
    assert_eq!(Category::DevCache.default_min_size(), 1024);
}

#[test]
fn test_scan_warning_enum_variants() {
    let w1 = ScanWarning::MaxItemsReached {
        target_id: "t".into(),
        items: 100,
    };
    let w2 = ScanWarning::PermissionDenied {
        target_id: "t".into(),
        path: "p".into(),
    };
    match w1 {
        ScanWarning::MaxItemsReached { .. } => {}
        _ => panic!(),
    }
    match w2 {
        ScanWarning::PermissionDenied { .. } => {}
        _ => panic!(),
    }
}

#[test]
fn test_is_path_protected_separator() {
    // 关键子路径受保护
    assert!(is_path_protected(Path::new(
        r"C:\Windows\System32\config\SAM"
    )));
    assert!(is_path_protected(Path::new(
        r"C:\Windows\System32\Tasks\test"
    )));
}

#[test]
fn test_protected_winevt_logs() {
    assert!(is_path_protected(Path::new(
        r"C:\Windows\System32\winevt\Logs\Security.evtx"
    )));
}

#[test]
fn test_protected_sleepstudy_dir() {
    // SleepStudy 目录本身由 is_path_protected 中的特殊代码保护
    assert!(is_path_protected(Path::new(
        r"C:\Windows\System32\sleepstudy"
    )));
}

#[test]
fn test_sleepstudy_subfile_not_protected() {
    // 子文件不再受 System32 总前缀保护
    assert!(!is_path_protected(Path::new(
        r"C:\Windows\System32\sleepstudy\sub.etl"
    )));
}

#[serial_test::serial]
#[test]
fn test_is_path_allowed_trailing_slash() {
    let targets = vec![ScanTarget::new(
        "t".into(),
        "%TEMP%\\",
        SafetyLevel::Safe,
        Category::Temp,
        "".into(),
    )];
    let temp = std::env::var("TEMP").unwrap_or_default();
    if !temp.is_empty() {
        let sub = PathBuf::from(temp.trim_end_matches('\\')).join("test.tmp");
        assert!(
            is_path_allowed(&sub, &targets),
            "trailing \\ in expanded should work"
        );
    }
}

#[test]
fn test_get_filtered_targets_uses_id() {
    let mut config = PonyConfig::default();
    config.disabled_target_ids.push("firefox_cache".into());
    config.disabled_target_ids.push("wu_download".into());
    let filtered = get_filtered_targets(&config);
    assert!(!filtered.iter().any(|t| t.id == "firefox_cache"));
    assert!(!filtered.iter().any(|t| t.id == "wu_download"));
    assert!(filtered.iter().any(|t| t.id == "user_temp"));
}

#[test]
fn test_custom_targets_merged() {
    let mut config = PonyConfig::default();
    config.custom_targets.push(CustomTarget {
        id: "my_app_cache".into(),
        path: "%LOCALAPPDATA%\\MyApp\\Cache".into(),
        level: SafetyLevel::Safe,
        category: Category::AppCache,
        description: "我的应用缓存".into(),
        enabled: true,
    });
    let filtered = get_filtered_targets(&config);
    let custom = filtered.iter().find(|t| t.id == "my_app_cache");
    assert!(custom.is_some(), "custom target should be merged");
    assert_eq!(custom.unwrap().category, Category::AppCache);
    assert_eq!(custom.unwrap().level, SafetyLevel::Safe);
}

#[test]
fn test_custom_targets_disabled_or_forbidden_skipped() {
    let mut config = PonyConfig::default();
    config.custom_targets.push(CustomTarget {
        id: "disabled_one".into(),
        path: "%TEMP%\\X".into(),
        level: SafetyLevel::Safe,
        category: Category::Temp,
        description: "".into(),
        enabled: false,
    });
    config.custom_targets.push(CustomTarget {
        id: "forbidden_one".into(),
        path: "%WINDIR%\\System32".into(),
        level: SafetyLevel::Forbidden,
        category: Category::Temp,
        description: "".into(),
        enabled: true,
    });
    let filtered = get_filtered_targets(&config);
    assert!(!filtered.iter().any(|t| t.id == "disabled_one"));
    assert!(!filtered.iter().any(|t| t.id == "forbidden_one"));
}

#[test]
fn test_custom_targets_id_conflict_skipped() {
    let mut config = PonyConfig::default();
    config.custom_targets.push(CustomTarget {
        id: "user_temp".into(), // 与内置目标冲突
        path: "%TEMP%\\Custom".into(),
        level: SafetyLevel::Safe,
        category: Category::Temp,
        description: "".into(),
        enabled: true,
    });
    let filtered = get_filtered_targets(&config);
    let user_temp = filtered.iter().find(|t| t.id == "user_temp").unwrap();
    assert_eq!(
        user_temp.path, "%TEMP%",
        "builtin target wins on id conflict"
    );
}

#[test]
fn test_custom_target_serde_roundtrip() {
    let ct = CustomTarget {
        id: "roundtrip".into(),
        path: "%TEMP%\\R".into(),
        level: SafetyLevel::Confirm,
        category: Category::Logs,
        description: "往返测试".into(),
        enabled: true,
    };
    let json = serde_json::to_string(&ct).unwrap();
    let back: CustomTarget = serde_json::from_str(&json).unwrap();
    assert_eq!(back.id, "roundtrip");
    assert_eq!(back.level, SafetyLevel::Confirm);
    assert_eq!(back.category, Category::Logs);
    assert!(back.enabled);
}

#[test]
fn test_config_migration_v1_to_v2() {
    let v1 = PonyConfig {
        disabled_targets: vec!["%TEMP%".into(), "%WINDIR%\\Temp".into()],
        custom_exclude_paths: vec!["C:\\MyData".into()],
        ..Default::default()
    };
    let v2 = migrate_v1_to_v2(v1);
    assert_eq!(v2.version, Some(2));
    assert!(v2.disabled_target_ids.contains(&"user_temp".to_string()));
    assert!(v2.disabled_target_ids.contains(&"sys_temp".to_string()));
    assert!(v2.custom_exclude_paths.contains(&"C:\\MyData".to_string()));
    assert!(v2.disabled_targets.is_empty());
}

// ===== TASK-028: DiskScanConfig 兼容性 + clamp =====
#[test]
fn test_disk_scan_config_missing_field_defaults() {
    // 旧 config.json 无 disk_scan 字段 → 默认 (100, 3)
    let cfg: PonyConfig = serde_json::from_str("{}").unwrap();
    assert_eq!(cfg.disk_scan_params(), (100, 3));
    // disk_scan 空对象 → 默认 (100, 3)
    let cfg: PonyConfig = serde_json::from_str(r#"{"disk_scan": {}}"#).unwrap();
    assert_eq!(cfg.disk_scan_params(), (100, 3));
}

#[test]
fn test_disk_scan_config_partial_field() {
    // 只设 min_bytes_mb，dir_depth 缺失 → 深度回退默认
    let cfg: PonyConfig = serde_json::from_str(r#"{"disk_scan": {"min_bytes_mb": 500}}"#).unwrap();
    assert_eq!(cfg.disk_scan_params(), (500, 3));
    // 只设 dir_depth
    let cfg: PonyConfig = serde_json::from_str(r#"{"disk_scan": {"dir_depth": 5}}"#).unwrap();
    assert_eq!(cfg.disk_scan_params(), (100, 5));
}

#[test]
fn test_disk_scan_config_clamp_out_of_range() {
    // 手改配置文件恶意/越界值 → clamp 到合法范围
    let cfg: PonyConfig =
        serde_json::from_str(r#"{"disk_scan": {"min_bytes_mb": 0, "dir_depth": 0}}"#).unwrap();
    assert_eq!(cfg.disk_scan_params(), (50, 1));
    let cfg: PonyConfig =
        serde_json::from_str(r#"{"disk_scan": {"min_bytes_mb": 99999999, "dir_depth": 999}}"#)
            .unwrap();
    assert_eq!(cfg.disk_scan_params(), (10_000, 5));
    // 边界值：合法下限/上限两侧
    let cfg: PonyConfig =
        serde_json::from_str(r#"{"disk_scan": {"min_bytes_mb": 49, "dir_depth": 0}}"#).unwrap();
    assert_eq!(cfg.disk_scan_params(), (50, 1));
    let cfg: PonyConfig =
        serde_json::from_str(r#"{"disk_scan": {"min_bytes_mb": 50, "dir_depth": 1}}"#).unwrap();
    assert_eq!(cfg.disk_scan_params(), (50, 1));
    let cfg: PonyConfig =
        serde_json::from_str(r#"{"disk_scan": {"min_bytes_mb": 10000, "dir_depth": 5}}"#).unwrap();
    assert_eq!(cfg.disk_scan_params(), (10_000, 5));
    let cfg: PonyConfig =
        serde_json::from_str(r#"{"disk_scan": {"min_bytes_mb": 10001, "dir_depth": 6}}"#).unwrap();
    assert_eq!(cfg.disk_scan_params(), (10_000, 5));
}

#[test]
fn test_disk_scan_config_roundtrip() {
    let cfg = PonyConfig {
        disk_scan: Some(DiskScanConfig {
            min_bytes_mb: Some(500),
            dir_depth: Some(4),
        }),
        ..Default::default()
    };
    let json = serde_json::to_string(&cfg).unwrap();
    let back: PonyConfig = serde_json::from_str(&json).unwrap();
    assert_eq!(back.disk_scan_params(), (500, 4));
}

// ===== TASK-028: 自定义 target 文件可删除 =====
#[test]
fn test_delete_custom_target_file_succeeds() {
    // 临时目录作为自定义 target，其下文件应能被删除
    // （修复：删除校验目标集此前只用内置 get_clean_targets，自定义路径被拒）
    let dir = tempfile::tempdir().unwrap();
    let f = dir.path().join("custom_file.bin");
    std::fs::write(&f, vec![0u8; 2048]).unwrap();

    let mut config = PonyConfig::default();
    config.custom_targets.push(CustomTarget {
        id: "my_custom".into(),
        path: dir.path().to_string_lossy().to_string(),
        level: SafetyLevel::Safe,
        category: Category::Temp,
        description: "测试自定义目标".into(),
        enabled: true,
    });
    let filtered = get_filtered_targets(&config);
    assert!(
        filtered.iter().any(|t| t.id == "my_custom"),
        "custom target should be in filtered targets"
    );
    assert!(
        is_path_allowed(&f, &filtered),
        "custom target file should pass scope check"
    );

    let result = delete_files_with_targets(&[f.clone()], &filtered, None);
    assert_eq!(
        result.success, 1,
        "custom target file should be deleted: {:?}",
        result.errors
    );
    assert!(!f.exists());
}

#[test]
fn test_delete_custom_target_file_rejects_outside_path() {
    // 自定义 target 之外的文件仍被拒绝（安全边界不回退）。
    // 注意：tempfile 目录位于 %LOCALAPPDATA%\Temp，属于内置 local_temp 目标，
    // 因此用"仅含自定义目标"的目标集验证自定义目标的边界拒绝逻辑。
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let f = outside.path().join("outside.bin");
    std::fs::write(&f, vec![0u8; 2048]).unwrap();

    let custom_only = vec![ScanTarget::new(
        "my_custom".into(),
        &dir.path().to_string_lossy(),
        SafetyLevel::Safe,
        Category::Temp,
        "".into(),
    )];
    assert!(!is_path_allowed(&f, &custom_only));
    let result = delete_files_with_targets(&[f.clone()], &custom_only, None);
    assert_eq!(result.failed, 1);
    assert!(f.exists(), "file outside custom target must not be deleted");
}

#[test]
fn test_resolve_targets_dedup_same_path() {
    let targets = vec![
        ScanTarget::new(
            "a".into(),
            "%TEMP%",
            SafetyLevel::Safe,
            Category::Temp,
            "".into(),
        ),
        ScanTarget::new(
            "b".into(),
            "%TEMP%",
            SafetyLevel::Safe,
            Category::Temp,
            "".into(),
        ), // 同路径
    ];
    let resolved = resolve_targets(&targets);
    let paths: std::collections::HashSet<_> = resolved.iter().map(|(p, _)| p).collect();
    assert_eq!(paths.len(), resolved.len(), "no duplicate paths");
}

#[test]
fn test_clean_log_append_and_read() {
    let dir = tempfile::tempdir().unwrap();
    let entry = CleanLogEntry {
        timestamp: "2026-01-01T00:00:00Z".into(),
        total_files: 5,
        total_bytes: 10240,
        success: 5,
        failed: 0,
        errors: vec![],
        by_category: HashMap::new(),
    };
    append_clean_log_at(&entry, dir.path()).unwrap();
    let summary = get_clean_logs_at(10, dir.path()).unwrap();
    assert_eq!(summary.entries.len(), 1);
    assert_eq!(summary.entries[0].success, 5);
}

#[test]
fn test_expand_alluserprofile() {
    let val = std::env::var("ALLUSERSPROFILE").ok();
    if val.is_some() {
        let result = expand_env("%ALLUSERSPROFILE%\\test");
        assert!(!result.contains("%ALLUSERSPROFILE%"));
        assert!(result.ends_with("\\test"));
    }
}

#[serial_test::serial]
#[test]
fn test_expand_case_insensitive() {
    temp_env::with_var("TEMP", Some("C:\\TestTemp"), || {
        assert_eq!(expand_env("%temp%\\foo"), r"C:\TestTemp\foo");
        assert_eq!(expand_env("%Temp%\\foo"), r"C:\TestTemp\foo");
    });
}

#[serial_test::serial]
#[test]
fn test_expand_trailing_backslash_fixed() {
    temp_env::with_var("TEMP", Some("C:\\TestTemp"), || {
        let r = expand_env("%TEMP%\\");
        assert!(!r.starts_with('\\'), "should not start with \\");
    });
}

#[test]
fn test_protected_trailing_space() {
    assert!(is_path_protected(Path::new(
        r"C:\Windows\System32\config\SAM "
    )));
}

#[test]
fn test_protected_trailing_dot() {
    assert!(is_path_protected(Path::new(r"C:\Windows\System32\config.")));
}

#[test]
fn test_protected_forward_slash() {
    assert!(is_path_protected(Path::new(
        r"C:/Windows/System32/config/SAM"
    )));
}

#[test]
fn test_protected_win32_namespace() {
    assert!(is_path_protected(Path::new(
        r"\\?\C:\Windows\System32\config\SAM"
    )));
}

#[test]
fn test_protected_system_volume_information() {
    assert!(is_path_protected(Path::new(
        r"C:\System Volume Information\some"
    )));
}

#[serial_test::serial]
#[test]
fn test_allowed_separator_reject_adjacent() {
    temp_env::with_var("TEMP", Some("C:\\Temp"), || {
        let targets = vec![ScanTarget::new(
            "t".into(),
            "%TEMP%",
            SafetyLevel::Safe,
            Category::Temp,
            "".into(),
        )];
        assert!(!is_path_allowed(
            Path::new(r"C:\Temp_malicious\evil.exe".into()),
            &targets
        ));
    });
}

#[test]
fn test_scan_target_block_filters() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("big.log"), vec![0u8; 5000]).unwrap();
    std::fs::write(dir.path().join("small.log"), vec![0u8; 100]).unwrap();
    std::fs::write(dir.path().join("big.txt"), vec![0u8; 5000]).unwrap();

    let target = ScanTarget::new(
        "test".into(),
        "%TEMP%",
        SafetyLevel::Safe,
        Category::Temp,
        "test".into(),
    )
    .with_min_size(4096)
    .with_glob(vec!["*.log".into()]);

    let (tx, _rx) = mpsc::channel::<ScanEvent>();
    let cancel = CancellationToken::new();
    let count = AtomicU64::new(0);
    let hit = AtomicBool::new(false);
    let mut batch = Vec::new();
    let (bytes, skipped, _, _) =
        scan_target_block(&target, dir.path(), &cancel, &count, &hit, &mut batch, &tx);

    assert_eq!(batch.len(), 1, "only big.log should match");
    assert_eq!(batch[0].path, dir.path().join("big.log"));
    assert_eq!(bytes, 5000);
    assert_eq!(skipped, 1, "small.log skipped by min_size");
    assert_eq!(
        count.load(Ordering::SeqCst),
        1,
        "global count = matched files"
    );
}

#[test]
fn test_scan_target_block_parallel_count() {
    // 两个线程共享全局计数并发扫描，验证无丢失/重复
    let dir = tempfile::tempdir().unwrap();
    let sub1 = dir.path().join("a");
    let sub2 = dir.path().join("b");
    std::fs::create_dir_all(&sub1).unwrap();
    std::fs::create_dir_all(&sub2).unwrap();
    for i in 0..10 {
        std::fs::write(sub1.join(format!("f{i}.tmp")), vec![0u8; 2048]).unwrap();
        std::fs::write(sub2.join(format!("g{i}.tmp")), vec![0u8; 2048]).unwrap();
    }

    let target = ScanTarget::new(
        "t".into(),
        "%TEMP%",
        SafetyLevel::Safe,
        Category::Temp,
        "t".into(),
    )
    .with_min_size(1024);

    let count = Arc::new(AtomicU64::new(0));
    let hit = Arc::new(AtomicBool::new(false));
    let cancel = CancellationToken::new();
    let (tx, _rx) = mpsc::channel::<ScanEvent>();
    let mut handles = Vec::new();
    for sub in [sub1, sub2] {
        let count = count.clone();
        let hit = hit.clone();
        let cancel = cancel.clone();
        let target = target.clone();
        let tx = tx.clone();
        handles.push(std::thread::spawn(move || {
            let mut batch = Vec::new();
            scan_target_block(&target, &sub, &cancel, &count, &hit, &mut batch, &tx)
        }));
    }
    let mut total_bytes = 0u64;
    for h in handles {
        total_bytes += h.join().unwrap().0;
    }
    assert_eq!(
        count.load(Ordering::SeqCst),
        20,
        "10 + 10 files counted exactly"
    );
    assert_eq!(total_bytes, 20 * 2048);
}

#[test]
fn test_scan_target_block_aggregate() {
    // 聚合模式：多级小文件只产出 1 个指向目录本身的 CleanItem，体积为全目录合计；
    // min_size/glob 过滤在聚合模式下被忽略（对整目录无意义）
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("nested").join("deep");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(dir.path().join("tiny.bin"), vec![0u8; 10]).unwrap();
    std::fs::write(sub.join("small.bin"), vec![0u8; 20]).unwrap();

    let target = ScanTarget::new(
        "agg_test".into(),
        "%TEMP%",
        SafetyLevel::Safe,
        Category::DevCache,
        "测试聚合缓存".into(),
    )
    .with_aggregate()
    .with_min_size(1024)
    .with_glob(vec!["*.nomatch".into()]);

    let (tx, _rx) = mpsc::channel::<ScanEvent>();
    let cancel = CancellationToken::new();
    let count = AtomicU64::new(0);
    let hit = AtomicBool::new(false);
    let mut batch = Vec::new();
    let (bytes, skipped, _, _) =
        scan_target_block(&target, dir.path(), &cancel, &count, &hit, &mut batch, &tx);

    assert_eq!(bytes, 30, "aggregate size = 全部文件合计（含子目录）");
    assert_eq!(skipped, 0, "聚合模式不做 min_size 过滤");
    assert_eq!(batch.len(), 1, "整目录只产出单个聚合项");
    assert_eq!(batch[0].path, dir.path(), "聚合项指向目录本身");
    assert_eq!(batch[0].size_bytes, 30);
    assert_eq!(batch[0].label, "测试聚合缓存", "label = 目标中文描述");
    assert_eq!(batch[0].category, "dev_cache");
    assert_eq!(count.load(Ordering::SeqCst), 1, "聚合项计 1");
}

#[test]
fn test_scan_target_block_aggregate_empty_dir() {
    // 空目录（total_bytes = 0）不产出 CleanItem、不计全局数
    let dir = tempfile::tempdir().unwrap();
    let target = ScanTarget::new(
        "agg_empty".into(),
        "%TEMP%",
        SafetyLevel::Safe,
        Category::DevCache,
        "空聚合缓存".into(),
    )
    .with_aggregate();
    let (tx, _rx) = mpsc::channel::<ScanEvent>();
    let cancel = CancellationToken::new();
    let count = AtomicU64::new(0);
    let hit = AtomicBool::new(false);
    let mut batch = Vec::new();
    let (bytes, _, _, _) =
        scan_target_block(&target, dir.path(), &cancel, &count, &hit, &mut batch, &tx);
    assert_eq!(bytes, 0);
    assert!(batch.is_empty(), "空目录不应产出聚合项");
    assert_eq!(count.load(Ordering::SeqCst), 0);
}

#[test]
fn test_delete_aggregate_directory() {
    // 端到端：聚合扫描产出目录项 → 删除校验通过 → remove_dir_all 整体移除
    let dir = tempfile::tempdir().unwrap();
    let sub = dir.path().join("_cacache").join("index");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(dir.path().join("a.bin"), vec![0u8; 100]).unwrap();
    std::fs::write(sub.join("b.bin"), vec![0u8; 200]).unwrap();

    // 目标路径按 resolve_targets 生产语义 canonical 化：GitHub runner 的 TEMP 是
    // 8.3 短名（RUNNER~1），而删除校验 expand_env(t.path) 前缀匹配的是
    // canonicalize 后的长路径；canonicalize 返回的 \\?\ verbatim 前缀需剥离
    // （is_path_allowed 只对被检路径一侧剥前缀）
    let canon = std::fs::canonicalize(dir.path()).unwrap();
    let target_path = canon
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_string();

    let targets = vec![
        ScanTarget::new(
            "agg_del".into(),
            &target_path,
            SafetyLevel::Safe,
            Category::DevCache,
            "聚合删除测试".into(),
        )
        .with_aggregate(),
    ];

    let (tx, _rx) = mpsc::channel::<ScanEvent>();
    let cancel = CancellationToken::new();
    let count = AtomicU64::new(0);
    let hit = AtomicBool::new(false);
    let mut batch = Vec::new();
    scan_target_block(
        &targets[0],
        dir.path(),
        &cancel,
        &count,
        &hit,
        &mut batch,
        &tx,
    );
    assert_eq!(batch.len(), 1);

    let result = delete_files_with_targets(&[batch[0].path.clone()], &targets, None);
    assert_eq!(
        result.success, 1,
        "聚合目录应整体删除成功: {:?}",
        result.errors
    );
    assert!(!dir.path().exists(), "整个目录树应被移除");
}

#[test]
fn test_wu_targets_config() {
    let targets = get_clean_targets();
    let dl = targets.iter().find(|t| t.id == "wu_download").unwrap();
    assert_eq!(dl.level, SafetyLevel::Safe, "下载缓存应可安全删除");
    let ds = targets.iter().find(|t| t.id == "wu_datastore").unwrap();
    assert_eq!(ds.level, SafetyLevel::Confirm, "更新数据库需确认");
    assert_eq!(
        ds.requires_service_stop.as_deref(),
        Some("wuauserv"),
        "DataStore 需停 wuauserv"
    );
    assert!(ds.glob_include.is_some(), "DataStore 仅清文件不删目录");
}

#[test]
fn test_downloads_mtime_filters_recent() {
    let targets = get_clean_targets();
    let dl = targets.iter().find(|t| t.id == "downloads_old").unwrap();
    assert_eq!(dl.min_size, 102_400);
}

#[test]
fn test_with_min_size_mb_converts_correctly() {
    let t = ScanTarget::new(
        "test".into(),
        "%TEMP%",
        SafetyLevel::Safe,
        Category::Temp,
        "test".into(),
    )
    .with_min_size_mb(50);
    assert_eq!(t.min_size, 52_428_800, "50MB should be 52_428_800 bytes");
    let t2 = ScanTarget::new(
        "test2".into(),
        "%TEMP%",
        SafetyLevel::Safe,
        Category::Temp,
        "test2".into(),
    )
    .with_min_size_mb(100);
    assert_eq!(
        t2.min_size, 104_857_600,
        "100MB should be 104_857_600 bytes"
    );
}

#[test]
fn test_category_default_min_size() {
    assert_eq!(Category::Cache.default_min_size(), 512);
    assert_eq!(Category::Logs.default_min_size(), 4096);
    assert_eq!(Category::Temp.default_min_size(), 1024);
    assert_eq!(Category::Prefetch.default_min_size(), 1024);
    assert_eq!(Category::RecycleBin.default_min_size(), 1024);
    assert_eq!(Category::OldInstall.default_min_size(), 1024);
    assert_eq!(Category::AppCache.default_min_size(), 1024);
    assert_eq!(Category::DevCache.default_min_size(), 1024);
}

#[test]
fn test_data_dir() {
    let dir = data_dir();
    assert!(
        dir.to_string_lossy().contains("PonyClean"),
        "data_dir should end with PonyClean"
    );
}

#[test]
fn test_protected_globalroot_device() {
    assert!(is_path_protected(Path::new(
        r"\\.\GLOBALROOT\Device\HarddiskVolume1\Windows\System32\config\SAM"
    )));
    assert!(is_path_protected(Path::new(
        r"\\?\GLOBALROOT\Device\Harddisk0\Partition1\Windows\System32"
    )));
}

#[test]
fn test_protected_null_byte_after_path() {
    assert!(is_path_protected(Path::new(
        r"C:\Windows\System32\config\SAM\0..\..\Temp"
    )));
}

#[test]
fn test_protected_mixed_separators() {
    assert!(is_path_protected(Path::new(
        r"C:\Windows/System32\config/SAM"
    )));
}

#[cfg_attr(not(windows), ignore)]
#[serial_test::serial]
#[test]
fn test_env_injection_temp_is_protected() {
    temp_env::with_var("TEMP", Some(r"C:\Windows\System32\config"), || {
        let targets = get_clean_targets();
        let filtered: Vec<_> = targets
            .into_iter()
            .filter(|t| t.id == "user_temp")
            .collect();
        let resolved = resolve_targets(&filtered);
        assert!(
            resolved.is_empty(),
            "TEMP pointing to protected path must be rejected"
        );
    });
}
