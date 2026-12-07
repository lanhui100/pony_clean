use super::*;

/// 展开常见环境变量（一次替换，未覆盖的 %VAR% 原样保留；变量名大小写不敏感）
pub(super) fn expand_env(input: &str) -> String {
    const VARS: [(&str, &str); 8] = [
        ("%SystemRoot%", "SystemRoot"),
        ("%WINDIR%", "WINDIR"),
        ("%ProgramFiles%", "ProgramFiles"),
        ("%ProgramFiles(x86)%", "ProgramFiles(x86)"),
        ("%APPDATA%", "APPDATA"),
        ("%LOCALAPPDATA%", "LOCALAPPDATA"),
        ("%USERPROFILE%", "USERPROFILE"),
        ("%PUBLIC%", "PUBLIC"),
    ];
    let mut out = input.to_string();
    for (token, var) in VARS {
        if let Ok(val) = std::env::var(var) {
            // 先替换小写变体（注册表中常见 `%windir%`），再替换原样
            let lower = token.to_lowercase();
            if lower != *token {
                out = out.replace(&lower, &val);
            }
            out = out.replace(token, &val);
        }
    }
    out
}

/// 从启动命令中尽力解析可执行文件路径（处理引号、参数、.exe 截断）
pub(super) fn parse_command_exe(command: &str) -> Option<String> {
    let cmd = expand_env(command.trim());
    if cmd.is_empty() {
        return None;
    }
    // 引号包裹（Windows 含空格路径的常规写法）：取引号内整体
    if let Some(rest) = cmd.strip_prefix('"') {
        let inner = rest.split('"').next().unwrap_or("").trim();
        if !inner.is_empty() {
            return Some(inner.to_string());
        }
    }
    // 无引号：在整条命令中定位 .exe 并截断（忽略后续参数）
    let lower = cmd.to_lowercase();
    if let Some(idx) = lower.find(".exe") {
        return Some(cmd[..idx + 4].to_string());
    }
    // 退而求其次：第一个空白分隔 token
    let token = cmd.split_whitespace().next().unwrap_or("");
    if token.is_empty() {
        None
    } else {
        Some(token.to_string())
    }
}

/// 判断是否为 Windows 系统自带的启动项（名称或可执行路径命中系统特征）
pub(super) fn is_system_item(name: &str, exe: Option<&str>) -> bool {
    let lower_name = name.to_lowercase();
    if ["microsoft", "windows", "onedrive"]
        .iter()
        .any(|k| lower_name.contains(k))
    {
        return true;
    }
    if let Some(exe) = exe {
        let lower = exe.to_lowercase().replace('/', "\\");
        if lower.contains("\\windows\\")
            || lower.contains("\\microsoft\\")
            || lower.contains("windowsapps")
        {
            return true;
        }
    }
    false
}

/// 恢复写回 Run 键时使用的值名（循环去掉其他工具遗留的 `_disabled` 后缀，
/// 兼容 `xxx_disabled_disabled` 这类双重残留）
pub(super) fn restore_reg_name(reg_name: &str) -> String {
    let mut name = reg_name.to_string();
    while let Some(rest) = name.strip_suffix("_disabled") {
        if rest.is_empty() {
            break;
        }
        name = rest.to_string();
    }
    name
}

/// 判断注册表值名是否为指定应用的自启动注册（原名或带 `_disabled` 后缀的变体）。
///
/// Windows 对 Run 键不识别 `_disabled` 后缀，任何变体登录时都会被执行，
/// 因此禁用时须把该应用的全部变体一并清除。
pub(super) fn is_same_reg_app(value_name: &str, item_name: &str) -> bool {
    restore_reg_name(value_name) == item_name
}

/// 启动文件夹文件禁用后的文件名（追加 `.disabled` 扩展名，扩展名不再是
/// `.lnk`/`.exe` 等可执行形态，登录时不会被 explorer 执行）：
/// `WeChat.lnk` → `WeChat.lnk.disabled`
pub(super) fn disable_file_name(fname: &str) -> String {
    format!("{fname}.disabled")
}

/// 启动文件夹文件恢复原名的文件名：`WeChat.disabled.lnk` → `WeChat.lnk`，`NoExt.disabled` → `NoExt`
pub(super) fn enable_file_name(fname: &str) -> String {
    let p = Path::new(fname);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    // 两种情况：`X.disabled.ext`（stem 含 .disabled）或 `X.disabled`（ext 就是 disabled）
    if let Some(rest) = stem.strip_suffix(".disabled") {
        match p.extension() {
            Some(ext) => format!("{}.{}", rest, ext.to_string_lossy()),
            None => rest.to_string(),
        }
    } else if p
        .extension()
        .map(|e| e.eq_ignore_ascii_case("disabled"))
        .unwrap_or(false)
    {
        stem
    } else {
        fname.to_string()
    }
}

/// 判断启动文件夹文件名是否为已禁用形态。
///
/// 只有扩展名为 `.disabled`（如 `WeChat.lnk.disabled`）才不会被系统执行；
/// `WeChat.disabled.lnk` 这类旧工具残留的中间改名形态扩展名仍是 `.lnk`，
/// 登录时照样被执行，因此视为**启用**（可一键再次关闭并转为有效形态）。
pub(super) fn is_disabled_file(fname: &str) -> bool {
    Path::new(fname)
        .extension()
        .map(|e| e.eq_ignore_ascii_case("disabled"))
        .unwrap_or(false)
}

/// 从 .lnk 二进制中启发式提取 UTF-16LE 的绝对路径（"X:\..."）。
///
/// Shell Link 格式复杂，这里用社区常用启发式：扫描字节流中形如
/// `X\0:\0\\0` 的 UTF-16LE 序列并连续读取 ASCII 字符，优先返回真实存在的路径。
pub(super) fn lnk_target_path(bytes: &[u8]) -> Option<String> {
    let mut candidates: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i + 5 < bytes.len() {
        if bytes[i + 1] == 0
            && bytes[i + 2] == b':'
            && bytes[i + 3] == 0
            && bytes[i + 4] == b'\\'
            && bytes[i + 5] == 0
            && bytes[i].is_ascii_alphabetic()
        {
            let mut path = String::with_capacity(64);
            path.push(bytes[i] as char);
            path.push(':');
            path.push('\\');
            let mut j = i + 6;
            while j + 1 < bytes.len() {
                let lo = bytes[j];
                let hi = bytes[j + 1];
                if hi != 0 || lo == 0 || lo.is_ascii_control() {
                    break;
                }
                path.push(lo as char);
                j += 2;
            }
            if path.len() > 3 {
                candidates.push(path);
            }
            i = j.saturating_add(2);
        } else {
            i += 2;
        }
    }
    for c in &candidates {
        if Path::new(c).exists() {
            return Some(c.clone());
        }
    }
    candidates.into_iter().next()
}

/// 按（来源, 名称）去重：同源同名（如 `Feishu` 与 `Feishu_disabled` 变体）合并为一项，
/// 任一变体处于启用态则整体视为启用（系统会执行所有未被 StartupApproved 标记禁用的值）
pub(super) fn dedup_items(items: &mut Vec<StartupItem>) {
    let mut first_idx = std::collections::HashMap::<(StartupSource, String), usize>::new();
    let mut idx = 0;
    while idx < items.len() {
        let key = (items[idx].source, items[idx].name.clone());
        if let Some(&first) = first_idx.get(&key) {
            if items[idx].enabled && !items[first].enabled {
                items[first].enabled = true;
            }
            items.remove(idx);
        } else {
            first_idx.insert(key, idx);
            idx += 1;
        }
    }
}

/* ═══════════ base64（提权请求传输用，避免命令行引号转义问题） ═══════════ */

pub(super) const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// 标准 base64 编码
pub(super) fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        out.push(BASE64_ALPHABET[(b[0] >> 2) as usize] as char);
        out.push(BASE64_ALPHABET[(((b[0] & 0x03) << 4) | (b[1] >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            BASE64_ALPHABET[(((b[1] & 0x0F) << 2) | (b[2] >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            BASE64_ALPHABET[(b[2] & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// 标准 base64 解码（忽略填充，非法字符返回 None）
pub(super) fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut buf = [0u8; 4];
    let mut count = 0usize;
    for ch in s.bytes() {
        if ch == b'=' {
            break;
        }
        let val = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buf[count] = val;
        count += 1;
        if count == 4 {
            out.push((buf[0] << 2) | (buf[1] >> 4));
            out.push(((buf[1] & 0x0F) << 4) | (buf[2] >> 2));
            out.push(((buf[2] & 0x03) << 6) | buf[3]);
            count = 0;
        }
    }
    match count {
        2 => out.push((buf[0] << 2) | (buf[1] >> 4)),
        3 => {
            out.push((buf[0] << 2) | (buf[1] >> 4));
            out.push(((buf[1] & 0x0F) << 4) | (buf[2] >> 2));
        }
        1 => return None,
        _ => {}
    }
    Some(out)
}

/// 组装 ICO 文件字节（ICONDIR + 32bpp DIB + AND mask），供图标提取使用
pub(super) fn ico_from_bgra(width: u32, height: u32, bgra: &[u8]) -> Vec<u8> {
    let mask_row = width.div_ceil(32) * 4;
    let mask_len = (mask_row * height) as usize;
    let data_len = 40 + bgra.len() + mask_len;
    let mut out = Vec::with_capacity(22 + data_len);
    // ICONDIR
    out.extend_from_slice(&[0, 0, 1, 0, 1, 0]);
    // ICONDIRENTRY
    out.push(if width >= 256 { 0 } else { width as u8 });
    out.push(if height >= 256 { 0 } else { height as u8 });
    out.push(0);
    out.push(0);
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bpp
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    out.extend_from_slice(&22u32.to_le_bytes()); // offset
    // BITMAPINFOHEADER（XOR + AND 两倍高）
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&((height as i32) * 2).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(bgra.len() as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    // XOR 像素（BGRA）
    out.extend_from_slice(bgra);
    // AND mask（32bpp 图标以 alpha 为准，全 0）
    out.extend(std::iter::repeat_n(0u8, mask_len));
    out
}
