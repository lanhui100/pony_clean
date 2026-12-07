use super::*;
use std::path::PathBuf;
use windows::Win32::UI::WindowsAndMessaging::HICON;
use winreg::RegKey;
use winreg::enums::{
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_SET_VALUE, RegType,
};
use winreg::reg_key::HKEY;
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_KEY_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
/// 禁用项存放子键（Run 键的子键不会被系统执行，因此禁用不会失效）
const DISABLED_SUBKEY: &str = "PonyCleanDisabled";

pub(super) fn list() -> Vec<StartupItem> {
    // 任务管理器式禁用标记（StartupApproved，首字节 0x03 = 禁用）：
    // Windows 只认这里的标记，`_disabled` 后缀等改名方式不会被系统执行豁免
    let disabled_names = startup_approved_disabled();
    let mut items = Vec::new();
    for (root, sub, source, admin) in [
        (
            HKEY_CURRENT_USER,
            RUN_KEY,
            StartupSource::RegistryUser,
            false,
        ),
        (
            HKEY_LOCAL_MACHINE,
            RUN_KEY,
            StartupSource::RegistryMachine,
            true,
        ),
        (
            HKEY_LOCAL_MACHINE,
            RUN_KEY_32,
            StartupSource::RegistryMachine,
            true,
        ),
    ] {
        collect_registry(root, sub, source, admin, &disabled_names, &mut items);
        collect_registry_disabled(root, sub, source, admin, &mut items);
    }
    if let Ok(dir) = startup_folder(StartupSource::FolderUser) {
        collect_folder(
            &dir,
            StartupSource::FolderUser,
            false,
            &disabled_names,
            &mut items,
        );
    }
    if let Ok(dir) = startup_folder(StartupSource::FolderMachine) {
        collect_folder(
            &dir,
            StartupSource::FolderMachine,
            true,
            &disabled_names,
            &mut items,
        );
    }
    dedup_items(&mut items);
    items.sort_by_key(|a| a.name.to_lowercase());
    // 提取应用微缩图标
    for item in &mut items {
        if !item.exe_path.is_empty() {
            item.icon = extract_icon_data_url(&item.exe_path);
        }
    }
    items
}

pub(super) fn disable(item: &StartupItem) -> Result<(), String> {
    match item.source {
        StartupSource::RegistryUser => registry_move(HKEY_CURRENT_USER, RUN_KEY, item),
        StartupSource::RegistryMachine => {
            // 两处（64 位 / 32 位视角）都尝试
            let mut done = false;
            let mut last_err = None;
            for sub in [RUN_KEY, RUN_KEY_32] {
                match registry_move(HKEY_LOCAL_MACHINE, sub, item) {
                    Ok(()) => done = true,
                    Err(e) => last_err = Some(e),
                }
            }
            if done {
                Ok(())
            } else {
                Err(last_err.unwrap_or_else(|| admin_required_msg(&item.name, "关闭")))
            }
        }
        StartupSource::FolderUser | StartupSource::FolderMachine => {
            let dir = startup_folder(item.source)?;
            let fname = item.reg_name.as_deref().unwrap_or(&item.name);
            let src = dir.join(fname);
            if !src.exists() {
                return Err(format!("未找到「{}」的开机自启动项", item.name));
            }
            let dst = dir.join(disable_file_name(fname));
            std::fs::rename(&src, &dst).map_err(|e| {
                if item.requires_admin {
                    admin_required_msg(&item.name, "关闭")
                } else {
                    format!("关闭「{}」的开机自启动失败: {e}", item.name)
                }
            })?;
            Ok(())
        }
    }
}

pub(super) fn enable(item: &StartupItem) -> Result<(), String> {
    match item.source {
        StartupSource::RegistryUser => registry_restore(HKEY_CURRENT_USER, RUN_KEY, item),
        StartupSource::RegistryMachine => {
            let mut done = false;
            let mut last_err = None;
            for sub in [RUN_KEY, RUN_KEY_32] {
                match registry_restore(HKEY_LOCAL_MACHINE, sub, item) {
                    Ok(()) => done = true,
                    Err(e) => last_err = Some(e),
                }
            }
            if done {
                Ok(())
            } else {
                Err(last_err.unwrap_or_else(|| admin_required_msg(&item.name, "打开")))
            }
        }
        StartupSource::FolderUser | StartupSource::FolderMachine => {
            let dir = startup_folder(item.source)?;
            let fname = item.reg_name.as_deref().unwrap_or(&item.name);
            let src = dir.join(fname);
            if !src.exists() {
                return Err(format!("未找到「{}」的开机自启动项", item.name));
            }
            let dst = dir.join(enable_file_name(fname));
            std::fs::rename(&src, &dst).map_err(|e| {
                if item.requires_admin {
                    admin_required_msg(&item.name, "打开")
                } else {
                    format!("打开「{}」的开机自启动失败: {e}", item.name)
                }
            })?;
            Ok(())
        }
    }
}

/// 注册表项：从 Run 键移入 `Run\PonyCleanDisabled` 子键（禁用）。
///
/// 同名应用的多种注册形态（原名与 `_disabled` 后缀变体）都会被执行，
/// 因此一次性全部清除，再以规范名写入禁用子键，避免残留值导致禁用失效。
fn registry_move(root: HKEY, run_subkey: &str, item: &StartupItem) -> Result<(), String> {
    // 删除 Run 键下该应用的全部变体值（原名与 `_disabled` 后缀变体）
    let run = RegKey::predef(root)
        .open_subkey_with_flags(run_subkey, KEY_QUERY_VALUE | KEY_SET_VALUE)
        .map_err(|e| format!("打开 Run 键失败: {e}"))?;
    let to_delete: Vec<String> = run
        .enum_values()
        .flatten()
        .map(|(name, _)| name)
        .filter(|name| super::is_same_reg_app(name, &item.name))
        .collect();
    for name in &to_delete {
        match run.delete_value(name) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("关闭「{}」的开机自启动失败: {e}", item.name)),
        }
    }
    // 写入禁用子键（先清理该应用旧变体，再以规范名写入，保持幂等）
    let disabled_path = format!(r"{run_subkey}\{DISABLED_SUBKEY}");
    let disabled = RegKey::predef(root)
        .create_subkey_with_flags(&disabled_path, KEY_QUERY_VALUE | KEY_SET_VALUE)
        .map_err(|e| format!("创建禁用存储失败: {e}"))?
        .0;
    let stale: Vec<String> = disabled
        .enum_values()
        .flatten()
        .map(|(name, _)| name)
        .filter(|name| super::is_same_reg_app(name, &item.name))
        .collect();
    for name in stale {
        let _ = disabled.delete_value(&name);
    }
    disabled
        .set_raw_value(&item.name, &reg_value(&item.command, item.expand_sz))
        .map_err(|e| format!("关闭「{}」的开机自启动失败: {e}", item.name))?;
    // 清除 StartupApproved 残留标记（该标记与值名绑定，禁用后已无意义）
    remove_startup_approved_marker(&item.name);
    Ok(())
}

/// 注册表项：从 `Run\PonyCleanDisabled` 子键移回 Run 键（重新打开）。
///
/// 先清理禁用子键与 Run 键中的全部同名变体，再以规范名写回，
/// 并删除 StartupApproved 中的禁用标记（否则系统仍会跳过该值）。
fn registry_restore(root: HKEY, run_subkey: &str, item: &StartupItem) -> Result<(), String> {
    // 清理禁用子键中该应用的全部变体（幂等）。
    // 注意：枚举值需要 KEY_QUERY_VALUE，仅 KEY_SET_VALUE 会导致
    // RegEnumValueW 持续返回 ACCESS_DENIED，winreg 迭代器无限重试。
    let disabled_path = format!(r"{run_subkey}\{DISABLED_SUBKEY}");
    if let Ok(disabled) =
        RegKey::predef(root).open_subkey_with_flags(&disabled_path, KEY_QUERY_VALUE | KEY_SET_VALUE)
    {
        let stale: Vec<String> = disabled
            .enum_values()
            .flatten()
            .map(|(name, _)| name)
            .filter(|name| super::is_same_reg_app(name, &item.name))
            .collect();
        for name in stale {
            let _ = disabled.delete_value(&name);
        }
    }
    // 清理 Run 键中残留的同名变体（防止恢复后双重启动）
    if let Ok(run) =
        RegKey::predef(root).open_subkey_with_flags(run_subkey, KEY_QUERY_VALUE | KEY_SET_VALUE)
    {
        let stale: Vec<String> = run
            .enum_values()
            .flatten()
            .map(|(name, _)| name)
            .filter(|name| super::is_same_reg_app(name, &item.name))
            .collect();
        for name in stale {
            match run.delete_value(&name) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("打开「{}」的开机自启动失败: {e}", item.name)),
            }
        }
    }
    // 写回 Run（规范名）
    let run = RegKey::predef(root)
        .open_subkey_with_flags(run_subkey, KEY_SET_VALUE)
        .map_err(|e| format!("打开 Run 键失败: {e}"))?;
    run.set_raw_value(&item.name, &reg_value(&item.command, item.expand_sz))
        .map_err(|e| format!("打开「{}」的开机自启动失败: {e}", item.name))?;
    // 删除 StartupApproved 禁用标记（否则系统仍跳过该值，恢复失效）
    remove_startup_approved_marker(&item.name);
    Ok(())
}

/// 构造注册表字符串值（保留 REG_EXPAND_SZ 类型，避免环境变量不展开）
fn reg_value(command: &str, expand: bool) -> winreg::RegValue {
    let mut bytes: Vec<u8> = command
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    bytes.extend_from_slice(&[0, 0]); // 以 \0 结尾
    winreg::RegValue {
        bytes,
        vtype: if expand {
            RegType::REG_EXPAND_SZ
        } else {
            RegType::REG_SZ
        },
    }
}

/// 系统级启动项（HKLM / 公共启动文件夹）在无管理员权限时的统一提示
fn admin_required_msg(name: &str, verb: &str) -> String {
    format!(
        "{verb}「{}」的开机自启动需要管理员权限：请以管理员身份运行 PonyClean 后重试，\
         或在「任务管理器 → 启动应用」中操作",
        name
    )
}

/* ─── 自动提权（ShellExecute runas 子进程） ─── */

const ELEVATED_FLAG: &str = "--elevated-startup";
const ELEVATED_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// 以管理员权限执行关闭/打开：启动提权子进程并等待其结果
pub(super) fn elevated_run(action: StartupAction, item: &StartupItem) -> Result<(), String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
    use windows::core::{PCWSTR, w};

    // 请求与结果文件（结果文件名同时充当本次提权的 token）
    let request = serde_json::to_string(item).map_err(|e| format!("序列化请求失败: {e}"))?;
    let request_b64 = base64_encode(request.as_bytes());
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let token = format!("{}_{}", std::process::id(), nanos);
    let result_file = std::env::temp_dir().join(format!("ponyclean_elevate_{token}.json"));
    let result_file_str = result_file.to_string_lossy().into_owned();

    let exe = std::env::current_exe().map_err(|e| format!("获取程序路径失败: {e}"))?;
    let params = format!(
        "{ELEVATED_FLAG} {} {request_b64} \"{result_file_str}\"",
        action.as_str()
    );

    // 参数转 UTF-16（exe 与 params 均含非 ASCII 时需宽字符）
    let exe_wide: Vec<u16> = exe.to_string_lossy().encode_utf16().collect();
    let params_wide: Vec<u16> = params.encode_utf16().collect();

    let ret = unsafe {
        ShellExecuteW(
            HWND(0),
            PCWSTR(w!("runas").as_ptr()),
            PCWSTR(exe_wide.as_ptr()),
            PCWSTR(params_wide.as_ptr()),
            PCWSTR::null(),
            SW_HIDE,
        )
    };
    let code = ret.0 as isize;
    if code <= 32 {
        // 1223 = ERROR_CANCELLED（用户在 UAC 弹窗中拒绝）
        if code == 1223 {
            return Err("未获得管理员授权，操作已取消".to_string());
        }
        return Err(format!("启动管理员进程失败（错误码 {code}）"));
    }

    // 轮询等待提权子进程写入结果文件
    let deadline = std::time::Instant::now() + ELEVATED_TIMEOUT;
    loop {
        if result_file.exists() {
            break;
        }
        if std::time::Instant::now() >= deadline {
            return Err("等待管理员授权超时，请重试".to_string());
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }

    let outcome = std::fs::read_to_string(&result_file)
        .map_err(|e| format!("读取提权结果失败: {e}"))
        .and_then(|data| {
            let v: serde_json::Value =
                serde_json::from_str(&data).map_err(|e| format!("解析提权结果失败: {e}"))?;
            if v.get("ok").and_then(|b| b.as_bool()).unwrap_or(false) {
                Ok(())
            } else {
                Err(v
                    .get("error")
                    .and_then(|e| e.as_str())
                    .unwrap_or("未知错误")
                    .to_string())
            }
        });
    let _ = std::fs::remove_file(&result_file);
    outcome
}

/// 提权子进程主体：解码请求 → 按动作执行 → 写入结果文件
pub(super) fn run_elevated_startup(action: &str, b64_request: &str, result_file: &str) -> i32 {
    let outcome = StartupAction::parse(action)
        .ok_or_else(|| "未知动作".to_string())
        .and_then(|action| {
            base64_decode(b64_request)
                .ok_or_else(|| "请求解码失败".to_string())
                .and_then(|bytes| {
                    serde_json::from_slice::<StartupItem>(&bytes).map_err(|e| e.to_string())
                })
                .and_then(|item| match action {
                    StartupAction::Disable => disable(&item),
                    StartupAction::Enable => enable(&item),
                })
        });

    let payload = match &outcome {
        Ok(()) => serde_json::json!({ "ok": true }),
        Err(e) => serde_json::json!({ "ok": false, "error": e }),
    };
    let _ = std::fs::write(result_file, payload.to_string());
    if outcome.is_ok() { 0 } else { 1 }
}

/// 读取一个 Run 键下的第三方启动项（启用项；遗留 `xxx_disabled` 值按其真实
/// 执行状态展示：StartupApproved 标记为禁用的值不执行，其余一律执行）
fn collect_registry(
    root: HKEY,
    subkey: &str,
    source: StartupSource,
    admin: bool,
    disabled_names: &std::collections::HashSet<String>,
    out: &mut Vec<StartupItem>,
) {
    let Ok(root) = RegKey::predef(root).open_subkey(subkey) else {
        return;
    };
    for entry in root.enum_values() {
        let Ok((reg_name, value)) = entry else {
            continue;
        };
        if reg_name.trim().is_empty() {
            continue;
        }
        // 仅处理字符串值（REG_SZ / REG_EXPAND_SZ）；
        // 注册表字符串为 UTF-16LE，必须经 winreg Display 解码（UTF-8 直读会乱码）
        let command = match value.vtype {
            RegType::REG_SZ | RegType::REG_EXPAND_SZ => {
                value.to_string().trim_end_matches('\0').to_string()
            }
            _ => continue,
        };
        // 显示名：循环去掉其他工具遗留的 `_disabled` 后缀（如 `Feishu_disabled`）
        let name = super::restore_reg_name(&reg_name);
        // 启用判定：以 StartupApproved 禁用标记为准；`_disabled` 后缀只是
        // 其他工具的无效残留，Windows 登录时照样执行该值
        let enabled = !disabled_names.contains(&reg_name);
        let exe = parse_command_exe(&command);
        if is_system_item(&name, exe.as_deref()) {
            continue;
        }
        out.push(StartupItem {
            name,
            command,
            exe_path: exe.unwrap_or_default(),
            source,
            requires_admin: admin,
            enabled,
            icon: None,
            reg_name: Some(reg_name),
            expand_sz: value.vtype == RegType::REG_EXPAND_SZ,
        });
    }
}

/// 读取 `Run\PonyCleanDisabled` 子键下的已关闭项
fn collect_registry_disabled(
    root: HKEY,
    run_subkey: &str,
    source: StartupSource,
    admin: bool,
    out: &mut Vec<StartupItem>,
) {
    let disabled_path = format!(r"{run_subkey}\{DISABLED_SUBKEY}");
    let Ok(disabled) = RegKey::predef(root).open_subkey(&disabled_path) else {
        return;
    };
    for entry in disabled.enum_values() {
        let Ok((reg_name, value)) = entry else {
            continue;
        };
        if reg_name.trim().is_empty() {
            continue;
        }
        let command = match value.vtype {
            RegType::REG_SZ | RegType::REG_EXPAND_SZ => {
                value.to_string().trim_end_matches('\0').to_string()
            }
            _ => continue,
        };
        let name = super::restore_reg_name(&reg_name);
        let exe = parse_command_exe(&command);
        if is_system_item(&name, exe.as_deref()) {
            continue;
        }
        out.push(StartupItem {
            name,
            command,
            exe_path: exe.unwrap_or_default(),
            source,
            requires_admin: admin,
            enabled: false,
            icon: None,
            reg_name: Some(reg_name),
            expand_sz: value.vtype == RegType::REG_EXPAND_SZ,
        });
    }
}

/// 读取一个启动文件夹下的第三方启动项（.lnk 会尽力解析目标路径）
fn collect_folder(
    dir: &Path,
    source: StartupSource,
    admin: bool,
    disabled_names: &std::collections::HashSet<String>,
    out: &mut Vec<StartupItem>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy().into_owned();
        if fname.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        let is_disabled = is_disabled_file(&fname);
        // 显示名 = 原始文件名去 `.disabled` 段、再去扩展名
        let clean = if is_disabled {
            enable_file_name(&fname)
        } else {
            fname.clone()
        };
        let name = Path::new(&clean)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| clean.clone());
        let exe = if path
            .extension()
            .map(|e| e.eq_ignore_ascii_case("lnk"))
            .unwrap_or(false)
        {
            std::fs::read(&path)
                .ok()
                .and_then(|bytes| lnk_target_path(&bytes))
        } else {
            Some(path.to_string_lossy().into_owned())
        };
        if is_system_item(&name, exe.as_deref()) {
            continue;
        }
        // 禁用判定：扩展名为 `.disabled`（改名后不执行），或
        // 任务管理器在 StartupApproved\StartupFolder 中标记为禁用
        let enabled = !is_disabled && !disabled_names.contains(&fname);
        out.push(StartupItem {
            name,
            command: String::new(),
            exe_path: exe.unwrap_or_default(),
            source,
            requires_admin: admin,
            enabled,
            icon: None,
            reg_name: Some(fname),
            expand_sz: false,
        });
    }
}

/// 启动文件夹路径（按来源区分用户级 / 公共级）
fn startup_folder(source: StartupSource) -> Result<PathBuf, String> {
    let base = match source {
        StartupSource::FolderUser => {
            std::env::var("APPDATA").map_err(|_| "无法获取 %APPDATA%".to_string())?
        }
        StartupSource::FolderMachine => std::env::var("ProgramData")
            .or_else(|_| std::env::var("ALLUSERSPROFILE"))
            .map_err(|_| "无法获取 %ProgramData%".to_string())?,
        _ => return Err("非文件夹来源".to_string()),
    };
    Ok(PathBuf::from(base).join(r"Microsoft\Windows\Start Menu\Programs\Startup"))
}

/// 读取 Explorer\StartupApproved 下被标记为"禁用"的值名集合。
///
/// 任务管理器/设置禁用启动项的机制：Run 值与启动文件夹文件保留原名，
/// 在 `StartupApproved\{Run,Run32,StartupFolder}` 写入同名 REG_BINARY 值，
/// 12 字节中首字节为 0x03（奇数）表示禁用、0x02 表示启用、缺失默认启用。
/// 系统登录时据此跳过对应项——这是 Windows 唯一识别的禁用标记。
fn startup_approved_disabled() -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for sub in ["Run", "Run32", "StartupFolder"] {
            let path = format!(
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\{sub}"
            );
            let Ok(key) = RegKey::predef(root).open_subkey(&path) else {
                continue;
            };
            for entry in key.enum_values().flatten() {
                let (name, value) = entry;
                if value.bytes.first().map(|b| b & 1 == 1).unwrap_or(false) {
                    out.insert(name);
                }
            }
        }
    }
    out
}

/// 删除 StartupApproved 中的同名禁用标记（幂等）。
///
/// 启用恢复后若残留标记，系统仍会跳过该值导致恢复失效；禁用后清理
/// 可避免标记与新的规范值名失配造成状态混乱。
fn remove_startup_approved_marker(name: &str) {
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for sub in ["Run", "Run32", "StartupFolder"] {
            let path = format!(
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\{sub}"
            );
            if let Ok(key) = RegKey::predef(root).open_subkey_with_flags(&path, KEY_SET_VALUE) {
                let _ = key.delete_value(name);
            }
        }
    }
}

/* ─── 应用微缩图标提取（exe → ICO bytes → data URL） ─── */

/// 提取可执行文件的小图标，返回 ICO data URL
fn extract_icon_data_url(exe_path: &str) -> Option<String> {
    let ico = extract_icon_ico(exe_path)?;
    Some(format!("data:image/x-icon;base64,{}", base64_encode(&ico)))
}

/// 用 SHGetFileInfo + GetDIBits 提取 exe 的 16x16 图标并组装为 ICO 字节
fn extract_icon_ico(exe_path: &str) -> Option<Vec<u8>> {
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
    use windows::Win32::UI::Shell::SHFILEINFOW;
    use windows::Win32::UI::Shell::SHGetFileInfoW;
    use windows::Win32::UI::Shell::{SHGFI_ICON, SHGFI_SMALLICON, SHGFI_USEFILEATTRIBUTES};
    use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;
    use windows::core::PCWSTR;

    let wide: Vec<u16> = exe_path.encode_utf16().collect();
    let mut sfi = SHFILEINFOW::default();
    let ret = unsafe {
        SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi as *mut SHFILEINFOW),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_SMALLICON | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if ret == 0 || sfi.hIcon.0 == 0 {
        return None;
    }
    let hicon = sfi.hIcon;
    let result = icon_to_ico(hicon);
    unsafe {
        let _ = DestroyIcon(hicon);
    }
    result
}

/// 从 HICON 提取 32bpp BGRA 像素并组装 ICO 文件字节
fn icon_to_ico(hicon: HICON) -> Option<Vec<u8>> {
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
        GetDIBits, GetObjectW, SelectObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

    let mut info = ICONINFO::default();
    if unsafe { GetIconInfo(hicon, &mut info) }.is_err() {
        return None;
    }
    // 仅支持 32bpp 彩色位图（mono mask 方案直接放弃）
    if info.hbmColor.0 == 0 {
        return None;
    }
    let hbm = info.hbmColor;

    let mut bmp = BITMAP::default();
    let got = unsafe {
        GetObjectW(
            hbm,
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bmp as *mut BITMAP as *mut core::ffi::c_void),
        )
    };
    if got == 0 || bmp.bmWidth <= 0 || bmp.bmHeight <= 0 {
        return None;
    }
    let (w, h) = (bmp.bmWidth as u32, bmp.bmHeight as u32);

    let dc = unsafe { CreateCompatibleDC(windows::Win32::Graphics::Gdi::HDC::default()) };
    if dc.is_invalid() {
        return None;
    }
    let old = unsafe { SelectObject(dc, windows::Win32::Graphics::Gdi::HGDIOBJ(hbm.0)) };
    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32), // 自顶向下，输出行序即显示顺序
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: w * h * 4,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut buf = vec![0u8; (w * h * 4) as usize];
    let lines = unsafe {
        GetDIBits(
            dc,
            hbm,
            0,
            h,
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            &mut bmi,
            DIB_RGB_COLORS,
        )
    };
    unsafe {
        let _ = SelectObject(dc, old);
        let _ = DeleteDC(dc);
    }
    if lines == 0 {
        return None;
    }
    Some(super::ico_from_bgra(w, h, &buf))
}
