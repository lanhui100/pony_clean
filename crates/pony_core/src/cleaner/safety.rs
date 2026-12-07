use super::*;

/// 受保护路径前缀（禁止删除）
pub(super) const PROTECTED_PREFIXES: &[&str] = &[
    "%SYSTEMDRIVE%\\Windows\\Installer",
    "%SYSTEMDRIVE%\\Windows\\WinSxS",
    "%SYSTEMDRIVE%\\Windows\\SystemResources",
    "%SYSTEMDRIVE%\\Windows\\Fonts",
    "%SYSTEMDRIVE%\\Windows\\assembly",
    "%SYSTEMDRIVE%\\Windows\\Servicing",
    "%SYSTEMDRIVE%\\Program Files",
    "%SYSTEMDRIVE%\\Program Files (x86)",
    "%SYSTEMDRIVE%\\ProgramData\\Package Cache",
    "%SYSTEMDRIVE%\\Program Files\\WindowsApps",
    "%SYSTEMDRIVE%\\Users\\Default",
    "%SYSTEMDRIVE%\\Windows\\System32\\winevt\\Logs",
    "%SYSTEMDRIVE%\\Windows\\System32\\catroot2",
    "%SYSTEMDRIVE%\\Windows\\System32\\catroot",
    "%SYSTEMDRIVE%\\Windows\\System32\\spool\\drivers",
    "%SYSTEMDRIVE%\\Windows\\System32\\Tasks",
    "%SYSTEMDRIVE%\\Windows\\System32\\drivers\\etc",
    "%SYSTEMDRIVE%\\Windows\\System32\\CodeIntegrity",
    "%SYSTEMDRIVE%\\Windows\\System32\\Licensing",
    "%SYSTEMDRIVE%\\Windows\\System32\\config",
    "%SYSTEMDRIVE%\\Windows\\System32\\config\\RegBack",
    "%SYSTEMDRIVE%\\Windows\\System32\\GroupPolicy",
    "%SYSTEMDRIVE%\\Windows\\System32\\SMI\\Store\\Machine",
    "%SYSTEMDRIVE%\\System Volume Information",
    "%SYSTEMDRIVE%\\Windows\\CSC",
    "%SYSTEMDRIVE%\\Windows\\Registration",
    "%SYSTEMDRIVE%\\Config.Msi",
    "%SYSTEMDRIVE%\\ProgramData\\USOShared",
    "%SYSTEMDRIVE%\\Recovery",
    "%SYSTEMDRIVE%\\Boot",
    "%PROGRAMDATA%\\Microsoft\\Windows\\Containers",
    // System32 下允许清理的子目录不在此列表（LogFiles, sru, oobe, NtmsData, spool\SERVERS, MsDtc\Trace, Macromed\Flash, sleepstudy 等）
    // 这由 is_path_protected 和 resolve_targets 中 separate 逻辑控制
];

/// 检查路径是否受保护
pub fn is_path_protected(path: &Path) -> bool {
    let d = system_drive().to_lowercase();
    let raw_str = path.to_string_lossy();

    // GLOBALROOT 直接返回受保护（大小写不敏感）
    let lower = raw_str.to_lowercase();
    if lower.starts_with("\\\\.\\globalroot\\") || lower.starts_with("\\\\?\\globalroot\\") {
        return true;
    }

    let cleaned_str = raw_str.trim_start_matches("\\\\?\\");
    let cleaned_str = cleaned_str.trim_start_matches("\\\\.\\");
    let cleaned_str = cleaned_str.trim_start_matches("//?/");
    let cleaned_str = cleaned_str.trim_start_matches("\\??\\");
    let normalized = cleaned_str.replace('/', "\\").to_lowercase();
    let normalized = normalized.trim_end_matches(&[' ', '.'][..]);
    let cleaned = match normalized.split('\0').next() {
        Some(s) => s,
        None => return true,
    };
    if cleaned.is_empty() {
        return true;
    }
    let on_c = cleaned.replacen(&d, "c:", 1);

    // PROTECTED_PREFIXES 匹配 + 分隔符边界
    let prog_data_lower = std::env::var("PROGRAMDATA")
        .unwrap_or_default()
        .to_lowercase();
    PROTECTED_PREFIXES.iter().any(|p| {
        let expanded = p.replace("%SYSTEMDRIVE%", &d)
            .replace("%PROGRAMDATA%", &prog_data_lower);
        let p_trimmed = expanded.trim_end_matches('\\').to_lowercase();
        let pt_len = p_trimmed.len();
        on_c.starts_with(&p_trimmed)
            && (on_c.len() == pt_len
                || on_c.as_bytes().get(pt_len) == Some(&b'\\'))
    }) || cleaned == format!("{d}\\")
        || path.parent().is_none()
        // SleepStudy: 目录本身受保护（代码级，不在 PROTECTED_PREFIXES）
        || cleaned == "c:\\windows\\system32\\sleepstudy"
        || cleaned.trim_end_matches('\\') == "c:\\windows\\system32\\sleepstudy"
}

/// 验证路径是否在允许的扫描目标内（含分隔符边界 + Win32 ns 剥离）
pub fn is_path_allowed(path: &Path, targets: &[ScanTarget]) -> bool {
    let raw = path.to_string_lossy().to_lowercase();
    // 剥离 Win32 命名空间前缀，与 is_path_protected / canonicalize 行为一致
    let raw = raw.trim_start_matches("\\\\?\\");
    let raw = raw.trim_start_matches("\\\\.\\");
    let raw = raw.trim_start_matches("//?/");
    let path_str = raw.trim_end_matches(&[' ', '.'][..]);
    targets.iter().any(|t| {
        let expanded = expand_env(&t.path).to_lowercase();
        let trimmed = expanded.trim_end_matches('\\');
        path_str.starts_with(trimmed)
            && (path_str.len() == trimmed.len()
                || path_str.as_bytes().get(trimmed.len()) == Some(&b'\\'))
    })
}

/// 验证环境变量展开的路径仍在预期前缀内
pub fn verify_env_path(expanded: &Path, raw_pattern: &str) -> bool {
    match std::fs::canonicalize(expanded) {
        Ok(canon) => verify_env_path_inner(&canon, raw_pattern),
        Err(_) => {
            tracing::warn!("env path does not exist: {}", expanded.display());
            false
        }
    }
}

pub(super) fn verify_env_path_inner(canon: &Path, raw_pattern: &str) -> bool {
    // 两边都 canonicalize 规范化（存在时）：GitHub runner 等环境的 TEMP 是 8.3 短名
    // （如 RUNNER~1），canonicalize 展开后与原始值不一致会导致误拒绝
    let expanded = expand_env(raw_pattern);
    let expected = std::fs::canonicalize(&expanded)
        .map(|p| p.to_string_lossy().to_lowercase())
        .unwrap_or_else(|_| expanded.to_lowercase());
    let expected = expected
        .trim_start_matches("\\\\?\\")
        .trim_start_matches("\\\\.\\")
        .trim_start_matches("//?/");
    let raw = canon.to_string_lossy();
    let raw = raw.trim_start_matches("\\\\?\\");
    let raw = raw.trim_start_matches("\\\\.\\");
    let raw = raw.trim_start_matches("//?/");
    let can_str = raw.to_lowercase();
    let exp_trimmed = expected.trim_end_matches('\\');
    can_str.starts_with(exp_trimmed)
}

/// 解析浏览器 profile 目录
pub(super) fn resolve_browser_profiles(base: &Path, cfg: &BrowserProfileConfig) -> Vec<PathBuf> {
    let entries = match std::fs::read_dir(base) {
        Ok(e) => e,
        Err(_) => return vec![],
    };
    let matched: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .filter(|e| {
            let fname = e.file_name();
            let name = fname.to_string_lossy();
            cfg.profile_patterns
                .iter()
                .any(|p| name.contains(p.as_str()) || name.ends_with(p.as_str()))
                && !is_reparse_point(e)
        })
        .map(|e| e.path())
        .collect();
    matched
        .iter()
        .flat_map(|dir| cfg.cache_subdirs.iter().map(move |sub| dir.join(sub)))
        .filter(|p| p.exists())
        .collect()
}

/// 解析 UWP 包目录（限 MAX_UWP_PACKAGES，跳过 junction）
pub(super) fn is_reparse_point(entry: &std::fs::DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        entry
            .metadata()
            .map(|m| {
                // FILE_ATTRIBUTE_REPARSE_POINT = 0x400
                (m.file_attributes() & 0x400) != 0
            })
            .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub(super) fn resolve_uwp_packages() -> Vec<PathBuf> {
    let packages_dir = expand_env("%LOCALAPPDATA%\\Packages");
    let dir = match std::fs::read_dir(&packages_dir) {
        Ok(d) => d,
        Err(_) => return vec![],
    };
    dir.filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false) && !is_reparse_point(e))
        .take(MAX_UWP_PACKAGES)
        .map(|e| e.path())
        .filter(|p| !is_path_protected(p))
        .collect()
}

/// 展开扫描目标为实际路径列表（同路径去重，返回索引）
pub fn resolve_targets(targets: &[ScanTarget]) -> Vec<(PathBuf, usize)> {
    let mut seen = std::collections::HashSet::new();
    let mut result = Vec::new();

    for (idx, t) in targets.iter().enumerate() {
        if t.level == SafetyLevel::Forbidden {
            continue;
        }
        let expanded = expand_env(&t.path);
        let p = PathBuf::from(&expanded);

        let safe_path = match std::fs::canonicalize(&p) {
            Ok(p) => p,
            Err(_) => p,
        };
        if is_path_protected(&safe_path) {
            continue;
        }
        // 验证展开路径在预期前缀内
        let path_ok = match std::fs::canonicalize(&safe_path) {
            Ok(canon) => verify_env_path_inner(&canon, &t.path),
            Err(_) => verify_env_path_inner(&safe_path, &t.path), // fallback: 用非 canonical 路径
        };
        if !path_ok {
            continue;
        }

        // Firefox 浏览器 profile 展开
        if let Some(browser_cfg) = &t.browser_profiles {
            for profile_path in resolve_browser_profiles(&safe_path, browser_cfg) {
                if seen.insert(profile_path.clone()) {
                    result.push((profile_path, idx));
                }
            }
            continue;
        }

        // UWP 通配路径
        if t.id.starts_with("uwp_") {
            for uwp_path in resolve_uwp_packages() {
                let sub = match t.id.as_str() {
                    "uwp_temp" => "AC\\Temp",
                    "uwp_inet_cache" => "AC\\INetCache",
                    "uwp_local_cache" => "LocalCache",
                    _ => continue,
                };
                let full = uwp_path.join(sub);
                if full.exists() && !is_path_protected(&full) && seen.insert(full.clone()) {
                    result.push((full, idx));
                }
            }
            continue;
        }

        // 普通路径
        if seen.insert(safe_path.clone()) {
            result.push((safe_path, idx));
        }
    }
    result
}
