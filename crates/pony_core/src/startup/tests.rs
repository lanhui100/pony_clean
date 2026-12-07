use super::*;

/// 修复回归：list → 前端 → invoke 回传链路。可选字段在序列化时被省略
/// （skip_serializing_if），反序列化必须容忍缺失，否则关闭启动项时报
/// `invalid args 'item' for command 'disable_startup_item'`。
#[test]
fn startup_item_serde_roundtrip_missing_optional() {
    let src = StartupItem {
        name: "WeChat".into(),
        command: r#""C:\Program Files\Tencent\WeChat\WeChat.exe""#.into(),
        exe_path: r"C:\Program Files\Tencent\WeChat\WeChat.exe".into(),
        source: StartupSource::RegistryUser,
        requires_admin: false,
        enabled: true,
        icon: Some("data:image/x-icon;base64,AAAA".into()),
        reg_name: None,
        expand_sz: false,
    };
    // 序列化契约：reg_name/expand_sz 必须被省略（前端拿到的是缺字段的对象）
    let json = serde_json::to_string(&src).unwrap();
    assert!(!json.contains("reg_name"), "reg_name=None 应被省略: {json}");
    assert!(
        !json.contains("expand_sz"),
        "expand_sz=false 应被省略: {json}"
    );
    // 缺字段反序列化必须成功（修复 invalid args）
    let back: StartupItem = serde_json::from_str(&json).unwrap();
    assert_eq!(back.name, "WeChat");
    assert_eq!(back.reg_name, None);
    assert!(!back.expand_sz);
    assert_eq!(back.source, StartupSource::RegistryUser);
}

/// 含全部字段时反序列化正常（reg_name / expand_sz 有值场景）
#[test]
fn startup_item_serde_roundtrip_full_fields() {
    let src = StartupItem {
        name: "Feishu".into(),
        command: r#""C:\Apps\Feishu\Feishu.exe""#.into(),
        exe_path: r"C:\Apps\Feishu\Feishu.exe".into(),
        source: StartupSource::RegistryMachine,
        requires_admin: true,
        enabled: false,
        icon: None,
        reg_name: Some("Feishu_disabled".into()),
        expand_sz: true,
    };
    let json = serde_json::to_string(&src).unwrap();
    assert!(json.contains("reg_name"));
    assert!(json.contains("expand_sz"));
    let back: StartupItem = serde_json::from_str(&json).unwrap();
    assert_eq!(back.reg_name.as_deref(), Some("Feishu_disabled"));
    assert!(back.expand_sz);
    assert_eq!(back.source, StartupSource::RegistryMachine);
}

#[test]
fn parse_quoted_command() {
    assert_eq!(
        parse_command_exe(r#""C:\Program Files\App\app.exe" --minimized"#).as_deref(),
        Some(r"C:\Program Files\App\app.exe")
    );
}

#[test]
fn parse_unquoted_with_args() {
    assert_eq!(
        parse_command_exe(r"C:\Tools\thing.exe /silent").as_deref(),
        Some(r"C:\Tools\thing.exe")
    );
}

#[test]
fn parse_quoted_path_without_extension() {
    // 含空格路径通常带引号，即使无扩展名也返回引号内整体
    assert_eq!(
        parse_command_exe(r#""C:\Program Files\App\launcher" --flag"#).as_deref(),
        Some(r"C:\Program Files\App\launcher")
    );
}

#[test]
fn parse_empty_returns_none() {
    assert_eq!(parse_command_exe("   "), None);
    assert_eq!(parse_command_exe(""), None);
}

#[test]
fn expand_env_replaces_known_vars() {
    temp_env::with_var("SystemRoot", Some(r"C:\Windows"), || {
        let out = expand_env(r#""%SystemRoot%\System32\svchost.exe" -k"#);
        assert!(!out.contains("%SystemRoot%"));
        assert!(out.starts_with(r#""C:\Windows\System32"#));
    });
    // 大小写不敏感：`%windir%` 等小写变体同样展开
    temp_env::with_var("WINDIR", Some(r"C:\Windows"), || {
        let out = expand_env(r"%windir%\system32\SecurityHealthSystray.exe");
        assert_eq!(out, r"C:\Windows\system32\SecurityHealthSystray.exe");
    });
}

#[test]
fn system_item_by_name() {
    assert!(is_system_item("MicrosoftEdgeAutoLaunch", None));
    assert!(is_system_item(
        "WindowsUpdate",
        Some(r"C:\Windows\system32\wuauclt.exe")
    ));
    assert!(is_system_item(
        "OneDrive",
        Some(r"C:\Users\me\AppData\Local\OneDrive\OneDrive.exe")
    ));
}

#[test]
fn system_item_by_path() {
    assert!(is_system_item("Foo", Some(r"C:\Windows\System32\foo.exe")));
    assert!(is_system_item(
        "Foo",
        Some(r"C:\Program Files\Microsoft\Edge\msedge.exe")
    ));
    assert!(is_system_item(
        "Foo",
        Some(r"C:\Program Files\WindowsApps\App\app.exe")
    ));
}

#[test]
fn third_party_item_kept() {
    assert!(!is_system_item(
        "WeChat",
        Some(r"D:\Tencent\WeChat\WeChat.exe")
    ));
    assert!(!is_system_item(
        "Steam",
        Some(r"C:\Program Files (x86)\Steam\steam.exe")
    ));
}

#[test]
fn lnk_path_extraction() {
    // 构造 UTF-16LE 的 "C:\Tools\app.exe" + 结尾空字符
    let mut bytes = Vec::new();
    for ch in r"C:\Tools\app.exe".encode_utf16() {
        bytes.extend_from_slice(&ch.to_le_bytes());
    }
    bytes.extend_from_slice(&[0, 0]);
    // 前面混入垃圾字节
    let mut data = vec![0xAB, 0xCD, 1, 2, 3, 4];
    data.extend_from_slice(&bytes);
    assert_eq!(lnk_target_path(&data).as_deref(), Some(r"C:\Tools\app.exe"));
}

#[test]
fn restore_reg_name_strips_legacy_suffix() {
    assert_eq!(restore_reg_name("WeChat"), "WeChat");
    assert_eq!(restore_reg_name("WeChat_disabled"), "WeChat");
    // 双重残留后缀循环去掉
    assert_eq!(
        restore_reg_name("AcAppDaemon_disabled_disabled"),
        "AcAppDaemon"
    );
    assert_eq!(restore_reg_name("_disabled"), "_disabled");
}

#[test]
fn same_reg_app_matches_all_variants() {
    assert!(is_same_reg_app("Feishu", "Feishu"));
    assert!(is_same_reg_app("Feishu_disabled", "Feishu"));
    assert!(is_same_reg_app("DeskGo_disabled", "DeskGo"));
    assert!(is_same_reg_app(
        "AcAppDaemon_disabled_disabled",
        "AcAppDaemon"
    ));
    assert!(!is_same_reg_app("OneDrive", "Feishu"));
    assert!(!is_same_reg_app("FeishuDaemon", "Feishu"));
}

#[test]
fn folder_file_name_roundtrip() {
    // 新形态：`.disabled` 作为扩展名（系统不执行）
    assert_eq!(disable_file_name("WeChat.lnk"), "WeChat.lnk.disabled");
    assert_eq!(disable_file_name("App.exe"), "App.exe.disabled");
    assert_eq!(disable_file_name("NoExt"), "NoExt.disabled");
    assert_eq!(enable_file_name("WeChat.lnk.disabled"), "WeChat.lnk");
    assert_eq!(enable_file_name("App.exe.disabled"), "App.exe");
    assert_eq!(enable_file_name("NoExt.disabled"), "NoExt");
    assert!(is_disabled_file("WeChat.lnk.disabled"));
    assert!(is_disabled_file("NoExt.disabled"));
    assert!(!is_disabled_file("WeChat.lnk"));
    // 旧工具中间改名形态（扩展名仍是 .lnk）：系统照常执行，视为启用
    assert!(!is_disabled_file("WeChat.disabled.lnk"));
    // 兼容旧形态的恢复（显示名）
    assert_eq!(enable_file_name("WeChat.disabled.lnk"), "WeChat.lnk");
}

#[test]
fn dedup_keeps_first() {
    let mut items = vec![
        StartupItem {
            name: "AppA".into(),
            command: "cmd1".into(),
            exe_path: "".into(),
            source: StartupSource::RegistryMachine,
            requires_admin: true,
            enabled: true,
            icon: None,
            reg_name: None,
            expand_sz: false,
        },
        StartupItem {
            name: "AppA".into(),
            command: "cmd2".into(),
            exe_path: "".into(),
            source: StartupSource::RegistryMachine,
            requires_admin: true,
            enabled: true,
            icon: None,
            reg_name: None,
            expand_sz: false,
        },
        StartupItem {
            name: "AppB".into(),
            command: "".into(),
            exe_path: "".into(),
            source: StartupSource::FolderUser,
            requires_admin: false,
            enabled: true,
            icon: None,
            reg_name: None,
            expand_sz: false,
        },
    ];
    dedup_items(&mut items);
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].command, "cmd1");
}

#[test]
fn dedup_enabled_wins_when_any_variant_enabled() {
    // `Feishu`（StartupApproved 禁用）与 `Feishu_disabled`（无标记，系统执行）
    // 并存时，合并结果显示启用——与系统真实行为一致
    let mut items = vec![
        StartupItem {
            name: "Feishu".into(),
            command: "cmd1".into(),
            exe_path: "".into(),
            source: StartupSource::RegistryUser,
            requires_admin: false,
            enabled: false,
            icon: None,
            reg_name: Some("Feishu".into()),
            expand_sz: false,
        },
        StartupItem {
            name: "Feishu".into(),
            command: "cmd2".into(),
            exe_path: "".into(),
            source: StartupSource::RegistryUser,
            requires_admin: false,
            enabled: true,
            icon: None,
            reg_name: Some("Feishu_disabled".into()),
            expand_sz: false,
        },
    ];
    dedup_items(&mut items);
    assert_eq!(items.len(), 1);
    assert!(items[0].enabled);
    assert_eq!(items[0].reg_name.as_deref(), Some("Feishu"));
}

#[test]
fn base64_roundtrip() {
    let cases = [
        b"".as_slice(),
        b"a",
        b"ab",
        b"abc",
        b"hello world",
        "开机自启动项测试".as_bytes(),
    ];
    for c in cases {
        let encoded = base64_encode(c);
        assert_eq!(base64_decode(&encoded).as_deref(), Some(c), "case: {c:?}");
    }
}

#[test]
fn base64_rejects_invalid() {
    assert_eq!(base64_decode("!!!"), None);
    assert_eq!(base64_decode("QQ"), Some(b"A".to_vec()));
}

#[test]
fn ico_layout_has_valid_header() {
    // 4x4 BGRA → ICO：头部 + entry + DIB + mask
    let ico = ico_from_bgra(4, 4, &[0u8; 4 * 4 * 4]);
    assert_eq!(&ico[0..6], &[0, 0, 1, 0, 1, 0]);
    assert_eq!(ico[6], 4); // width
    assert_eq!(ico[7], 4); // height
    assert_eq!(u16::from_le_bytes([ico[10], ico[11]]), 1); // planes
    assert_eq!(u16::from_le_bytes([ico[12], ico[13]]), 32); // bpp
    let data_len = u32::from_le_bytes([ico[14], ico[15], ico[16], ico[17]]);
    assert_eq!(data_len as usize, ico.len() - 22);
}
