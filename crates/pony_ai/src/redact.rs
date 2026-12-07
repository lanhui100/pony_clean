//! 出站数据强脱敏器。
//!
//! 在所有系统上下文发送至云端/本地模型前统一执行：
//! - 将 Windows / Unix 路径中的真实用户名替换为 `<USER>`；
//! - 剥离或打码命令行参数、环境变量与 HTTP 鉴权头中的 Token / API Key / 密码；
//! - 过滤不可信控制字符与双向文本控制符（防止 Prompt Injection 视觉伪装）；
//! - 截断超长字符串。

use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

/// 默认单字段最大长度（字符数）
pub const DEFAULT_MAX_STRING_LEN: usize = 512;

/// 出站脱敏器配置
#[derive(Clone, Debug)]
pub struct Redactor {
    /// 额外明确要替换的用户名（例如当前操作系统登录名）
    pub known_usernames: Vec<String>,
    /// 单字符串截断上限（字符数）
    pub max_string_len: usize,
}

impl Default for Redactor {
    fn default() -> Self {
        let mut known = Vec::new();
        for env_key in ["USERNAME", "USER"] {
            if let Ok(val) = std::env::var(env_key) {
                let trimmed = val.trim();
                if !trimmed.is_empty() && !is_builtin_account(trimmed) {
                    known.push(trimmed.to_string());
                }
            }
        }
        Self {
            known_usernames: known,
            max_string_len: DEFAULT_MAX_STRING_LEN,
        }
    }
}

struct CompiledPatterns {
    win_user_path: Regex,
    unix_user_path: Regex,
    bearer_auth: Regex,
    cli_flag_eq: Regex,
    cli_flag_space: Regex,
    kv_secret: Regex,
    known_key_prefix: Regex,
}

fn patterns() -> &'static CompiledPatterns {
    static PATTERNS: OnceLock<CompiledPatterns> = OnceLock::new();
    PATTERNS.get_or_init(|| CompiledPatterns {
        // 匹配 C:\Users\Alice\... 或 C:/Users/Alice/...（含 \\?\ 前缀）
        win_user_path: Regex::new(
            r#"(?i)((?:\\\\[.?]\\)?[a-z]:[\\/]+Users[\\/]+)([^\\/\s"'<>|]+)"#,
        )
        .expect("valid win_user_path regex"),
        // 匹配 /home/alice/... 或 /Users/alice/...
        unix_user_path: Regex::new(r#"(?i)(/(?:home|Users)/)([^/\s"'<>|]+)"#)
            .expect("valid unix_user_path regex"),
        // 匹配 Bearer <token> 或 Basic <token>
        bearer_auth: Regex::new(r#"(?i)\b(Bearer|Basic)\s+[A-Za-z0-9._~+/=-]{4,}"#)
            .expect("valid bearer_auth regex"),
        // 匹配 --token=xxx, --api-key=xxx, --password=xxx, --secret=xxx 等
        cli_flag_eq: Regex::new(
            r#"(?i)(--?(?:token|access[-_]?token|refresh[-_]?token|api[-_]?key|apikey|secret|client[-_]?secret|password|passwd|pwd|auth|auth[-_]?token|private[-_]?key)=)(?:"[^"]*"|'[^']*'|\S+)"#,
        )
        .expect("valid cli_flag_eq regex"),
        // 匹配 --token xxx, --api-key xxx, --password xxx 等空格分隔形式
        cli_flag_space: Regex::new(
            r#"(?i)(--(?:token|access[-_]?token|refresh[-_]?token|api[-_]?key|apikey|secret|client[-_]?secret|password|passwd|auth[-_]?token)\s+)(?:"[^"]*"|'[^']*'|\S+)"#,
        )
        .expect("valid cli_flag_space regex"),
        // 匹配环境变量或键值形式：password=xxx, OPENAI_API_KEY=xxx, token=xxx
        kv_secret: Regex::new(
            r#"(?i)\b([A-Z0-9_]*(?:TOKEN|API_?KEY|SECRET|PASSWORD|PASSWD|AUTH_KEY)\s*=\s*)(?:"[^"]*"|'[^']*'|[^\s&;,]+)"#,
        )
        .expect("valid kv_secret regex"),
        // 匹配常见云端密钥前缀（sk-..., ghp_..., glpat-..., AKIA...）
        known_key_prefix: Regex::new(
            r#"\b(?:sk-(?:proj-|ant-)?[A-Za-z0-9_-]{12,}|ghp_[A-Za-z0-9]{16,}|glpat-[A-Za-z0-9_-]{12,}|AKIA[0-9A-Z]{16})\b"#,
        )
        .expect("valid known_key_prefix regex"),
    })
}

fn is_builtin_account(name: &str) -> bool {
    matches!(
        name.to_ascii_lowercase().as_str(),
        "public" | "default" | "default user" | "all users" | "shared" | "<user>"
    )
}

impl Redactor {
    pub fn new(known_usernames: Vec<String>, max_string_len: usize) -> Self {
        Self {
            known_usernames,
            max_string_len,
        }
    }

    /// 对单个字符串执行完整脱敏流水线
    pub fn redact_str(&self, input: &str) -> String {
        let p = patterns();

        // 1. 过滤不可信控制字符与 Bidi 伪装字符
        let mut s: String = input
            .chars()
            .filter(|&c| {
                if c == '\n' || c == '\t' {
                    return true;
                }
                if c.is_control() {
                    return false;
                }
                // 过滤 Unicode 双向文本覆盖字符（防 Trojan Source / Prompt 伪装）
                !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
            })
            .collect();

        // 2. 替换 Windows 路径中的用户名
        s = p
            .win_user_path
            .replace_all(&s, |caps: &regex::Captures| {
                let prefix = &caps[1];
                let user = &caps[2];
                if is_builtin_account(user) {
                    format!("{prefix}{user}")
                } else {
                    format!("{prefix}<USER>")
                }
            })
            .into_owned();

        // 3. 替换 Unix / macOS 路径中的用户名
        s = p
            .unix_user_path
            .replace_all(&s, |caps: &regex::Captures| {
                let prefix = &caps[1];
                let user = &caps[2];
                if is_builtin_account(user) {
                    format!("{prefix}{user}")
                } else {
                    format!("{prefix}<USER>")
                }
            })
            .into_owned();

        // 4. 剥离 Bearer / Basic 凭证
        s = p.bearer_auth.replace_all(&s, "$1 <REDACTED>").into_owned();

        // 5. 剥离 CLI 参数（--token=... / --api-key=... / --token ...）
        s = p.cli_flag_eq.replace_all(&s, "$1<REDACTED>").into_owned();
        s = p
            .cli_flag_space
            .replace_all(&s, "$1<REDACTED>")
            .into_owned();

        // 6. 剥离键值型密码/Token/环境变量（password=..., OPENAI_API_KEY=...）
        s = p.kv_secret.replace_all(&s, "$1<REDACTED>").into_owned();

        // 7. 剥离已知密钥前缀（sk-..., ghp_..., AKIA...）
        s = p
            .known_key_prefix
            .replace_all(&s, "<REDACTED>")
            .into_owned();

        // 8. 替换显式登记的已知用户名（如环境变量中的当前用户名，大小写敏感避免误伤普通词）
        for uname in &self.known_usernames {
            let trimmed = uname.trim();
            if trimmed.len() >= 3 && !is_builtin_account(trimmed) && s.contains(trimmed) {
                // 仅在路径分隔符或常见用户前缀上下文中替换，避免误伤通用英文单词
                let win_pat = format!("\\{trimmed}\\");
                let unix_pat = format!("/{trimmed}/");
                if s.contains(&win_pat) {
                    s = s.replace(&win_pat, "\\<USER>\\");
                }
                if s.contains(&unix_pat) {
                    s = s.replace(&unix_pat, "/<USER>/");
                }
            }
        }

        // 9. 超长截断
        if self.max_string_len > 0 && s.chars().count() > self.max_string_len {
            let truncated: String = s.chars().take(self.max_string_len).collect();
            format!("{truncated}...<TRUNCATED>")
        } else {
            s
        }
    }

    /// 递归脱敏任意 JSON 结构
    pub fn redact_json(&self, value: &Value) -> Value {
        match value {
            Value::String(s) => Value::String(self.redact_str(s)),
            Value::Array(items) => {
                Value::Array(items.iter().map(|v| self.redact_json(v)).collect())
            }
            Value::Object(map) => {
                let mut out = serde_json::Map::with_capacity(map.len());
                for (k, v) in map {
                    out.insert(k.clone(), self.redact_json(v));
                }
                Value::Object(out)
            }
            other => other.clone(),
        }
    }

    /// 生成供设置页「预览出站脱敏数据」展示的真实出站 JSON 样本
    pub fn preview_redacted_context(&self, raw_context: &Value) -> Value {
        self.redact_json(raw_context)
    }
}

/// 便捷函数：使用默认脱敏器生成出站 JSON 预览
pub fn preview_redacted_context(raw_context: &Value) -> Value {
    Redactor::default().preview_redacted_context(raw_context)
}
