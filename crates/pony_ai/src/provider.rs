//! 多 Provider 预设注册表、三线协议定义与配置档模型。

use crate::AiError;
use serde::{Deserialize, Serialize};

/// 严格收口的三大线协议家族
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ProtocolKind {
    /// OpenAI Chat Completions (`/v1/chat/completions`)
    #[serde(rename = "openai_chat", alias = "open_ai_chat")]
    OpenAiChat,
    /// OpenAI Responses API (`/v1/responses`)
    #[serde(rename = "openai_responses", alias = "open_ai_responses")]
    OpenAiResponses,
    /// Anthropic Messages API (`/v1/messages`)
    #[serde(rename = "anthropic_messages")]
    AnthropicMessages,
}

impl ProtocolKind {
    /// 相对于 `base_url` 的对话补全路径
    pub const fn endpoint_path(self) -> &'static str {
        match self {
            ProtocolKind::OpenAiChat => "/chat/completions",
            ProtocolKind::OpenAiResponses => "/responses",
            ProtocolKind::AnthropicMessages => "/messages",
        }
    }

    /// 相对于 `base_url` 的模型列表路径
    pub const fn models_path(self) -> &'static str {
        "/models"
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            ProtocolKind::OpenAiChat => "openai_chat",
            ProtocolKind::OpenAiResponses => "openai_responses",
            ProtocolKind::AnthropicMessages => "anthropic_messages",
        }
    }
}

/// 内置支持的 Provider 类型
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    #[serde(rename = "openai", alias = "open_ai")]
    OpenAi,
    #[serde(rename = "deepseek", alias = "deep_seek")]
    DeepSeek,
    #[serde(rename = "google_gemini")]
    GoogleGemini,
    #[serde(rename = "anthropic")]
    Anthropic,
    #[serde(rename = "openrouter", alias = "open_router")]
    OpenRouter,
    #[serde(rename = "ollama")]
    Ollama,
    #[serde(rename = "lm_studio")]
    LmStudio,
    #[serde(rename = "custom")]
    Custom,
}

/// Provider 预设描述（供设置页快速初始化配置档）
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProviderPreset {
    pub kind: ProviderKind,
    pub display_name: String,
    pub default_protocol: ProtocolKind,
    pub supported_protocols: Vec<ProtocolKind>,
    pub default_base_url: String,
    pub requires_api_key: bool,
    pub description: String,
}

/// 返回全部内置 Provider 预设列表
pub fn builtin_provider_presets() -> Vec<ProviderPreset> {
    vec![
        ProviderPreset {
            kind: ProviderKind::OpenAi,
            display_name: "OpenAI".into(),
            default_protocol: ProtocolKind::OpenAiResponses,
            supported_protocols: vec![ProtocolKind::OpenAiResponses, ProtocolKind::OpenAiChat],
            default_base_url: "https://api.openai.com/v1".into(),
            requires_api_key: true,
            description: "官方云端模型（默认新版 Responses，可切换旧版 Chat）".into(),
        },
        ProviderPreset {
            kind: ProviderKind::DeepSeek,
            display_name: "DeepSeek".into(),
            default_protocol: ProtocolKind::OpenAiChat,
            supported_protocols: vec![ProtocolKind::OpenAiChat],
            default_base_url: "https://api.deepseek.com/v1".into(),
            requires_api_key: true,
            description: "高性价比中文诊断与系统排查".into(),
        },
        ProviderPreset {
            kind: ProviderKind::GoogleGemini,
            display_name: "Google Gemini".into(),
            default_protocol: ProtocolKind::OpenAiChat,
            supported_protocols: vec![ProtocolKind::OpenAiChat],
            default_base_url: "https://generativelanguage.googleapis.com/v1beta/openai".into(),
            requires_api_key: true,
            description: "官方 OpenAI 兼容端点，快速多步排查".into(),
        },
        ProviderPreset {
            kind: ProviderKind::Anthropic,
            display_name: "Anthropic (Claude)".into(),
            default_protocol: ProtocolKind::AnthropicMessages,
            supported_protocols: vec![ProtocolKind::AnthropicMessages],
            default_base_url: "https://api.anthropic.com/v1".into(),
            requires_api_key: true,
            description: "复杂归因与多步骤方案编排".into(),
        },
        ProviderPreset {
            kind: ProviderKind::OpenRouter,
            display_name: "OpenRouter".into(),
            default_protocol: ProtocolKind::OpenAiChat,
            supported_protocols: vec![ProtocolKind::OpenAiChat],
            default_base_url: "https://openrouter.ai/api/v1".into(),
            requires_api_key: true,
            description: "多模型统一聚合路由".into(),
        },
        ProviderPreset {
            kind: ProviderKind::Ollama,
            display_name: "Ollama (本地)".into(),
            default_protocol: ProtocolKind::OpenAiChat,
            supported_protocols: vec![ProtocolKind::OpenAiChat],
            default_base_url: "http://127.0.0.1:11434/v1".into(),
            requires_api_key: false,
            description: "本地隐私模型，数据 100% 不出本机".into(),
        },
        ProviderPreset {
            kind: ProviderKind::LmStudio,
            display_name: "LM Studio (本地)".into(),
            default_protocol: ProtocolKind::OpenAiChat,
            supported_protocols: vec![ProtocolKind::OpenAiChat],
            default_base_url: "http://127.0.0.1:1234/v1".into(),
            requires_api_key: false,
            description: "本地 OpenAI 兼容推理服务，支持空 Key".into(),
        },
        ProviderPreset {
            kind: ProviderKind::Custom,
            display_name: "自定义网关".into(),
            default_protocol: ProtocolKind::OpenAiChat,
            supported_protocols: vec![
                ProtocolKind::OpenAiChat,
                ProtocolKind::OpenAiResponses,
                ProtocolKind::AnthropicMessages,
            ],
            default_base_url: String::new(),
            requires_api_key: false,
            description: "私有网关或企业中转（支持任选三大线协议）".into(),
        },
    ]
}

/// 按类型查询单个 Provider 预设
pub fn preset_for(kind: ProviderKind) -> ProviderPreset {
    builtin_provider_presets()
        .into_iter()
        .find(|p| p.kind == kind)
        .expect("all ProviderKind variants must have a preset")
}

/// 单个 AI 模型配置档（可持久化到 `PonyConfig.ai.profiles`）
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AiProfile {
    pub id: String,
    pub name: String,
    pub provider_kind: ProviderKind,
    pub protocol: ProtocolKind,
    pub base_url: String,
    pub model: String,
    /// Windows DPAPI (`CryptProtectData`) 加密后的 Base64 密文，绝不落盘明文
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_dpapi: Option<String>,
    /// 最近一次拉取缓存的模型 ID 列表
    #[serde(default)]
    pub cached_models: Vec<String>,
}

impl AiProfile {
    /// 根据 Provider 预设快速构造配置档模板
    pub fn from_preset(
        id: impl Into<String>,
        name: impl Into<String>,
        kind: ProviderKind,
        model: impl Into<String>,
    ) -> Self {
        let preset = preset_for(kind);
        Self {
            id: id.into(),
            name: name.into(),
            provider_kind: kind,
            protocol: preset.default_protocol,
            base_url: preset.default_base_url,
            model: model.into(),
            api_key_dpapi: None,
            cached_models: Vec::new(),
        }
    }

    /// 规范化拼接请求 URL（自动去除 `base_url` 尾部斜杠）
    pub fn build_url(&self, path: &str) -> Result<String, AiError> {
        let trimmed = self.base_url.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            return Err(AiError::InvalidConfig("base_url 不能为空".into()));
        }
        if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
            return Err(AiError::InvalidConfig(format!(
                "base_url 必须以 http:// 或 https:// 开头: {trimmed}"
            )));
        }
        let suffix = if path.starts_with('/') {
            path.to_string()
        } else {
            format!("/{path}")
        };
        Ok(format!("{trimmed}{suffix}"))
    }

    /// 校验配置档基本合法性（支持本地模型空 Key 放行）
    pub fn validate(&self, resolved_api_key: Option<&str>) -> Result<(), AiError> {
        if self.id.trim().is_empty() {
            return Err(AiError::InvalidConfig("profile id 不能为空".into()));
        }
        let _ = self.build_url(self.protocol.endpoint_path())?;
        if self.model.trim().is_empty() {
            return Err(AiError::InvalidConfig("model ID 不能为空".into()));
        }
        let preset = preset_for(self.provider_kind);
        let key_present = resolved_api_key
            .map(|k| !k.trim().is_empty())
            .unwrap_or(false);
        if preset.requires_api_key && !key_present {
            return Err(AiError::InvalidConfig(format!(
                "{} 需要配置 API Key",
                preset.display_name
            )));
        }
        Ok(())
    }

    /// 使用保护器写入加密后的 API Key（传空字符串视为清除）
    pub fn set_api_key(
        &mut self,
        plaintext: &str,
        protector: &dyn SecretProtector,
    ) -> Result<(), AiError> {
        let trimmed = plaintext.trim();
        if trimmed.is_empty() {
            self.api_key_dpapi = None;
            return Ok(());
        }
        let protected = protector.protect(trimmed)?;
        self.api_key_dpapi = Some(protected);
        Ok(())
    }

    /// 使用保护器解密 API Key
    pub fn resolve_api_key(
        &self,
        protector: &dyn SecretProtector,
    ) -> Result<Option<String>, AiError> {
        match self.api_key_dpapi.as_deref() {
            Some(cipher) if !cipher.trim().is_empty() => Ok(Some(protector.unprotect(cipher)?)),
            _ => Ok(None),
        }
    }
}

/// `PonyConfig.ai` 全局配置结构（默认关闭，保持核心功能 100% 离线）
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct AiConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_profile_id: Option<String>,
    #[serde(default = "default_timeout_sec")]
    pub timeout_sec: u64,
    #[serde(default)]
    pub profiles: Vec<AiProfile>,
}

const fn default_timeout_sec() -> u64 {
    15
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            active_profile_id: None,
            timeout_sec: default_timeout_sec(),
            profiles: Vec::new(),
        }
    }
}

impl AiConfig {
    /// 获取当前激活的配置档
    pub fn active_profile(&self) -> Option<&AiProfile> {
        let active_id = self.active_profile_id.as_deref()?;
        self.profiles.iter().find(|p| p.id == active_id)
    }

    /// 新增或更新配置档
    pub fn upsert_profile(&mut self, profile: AiProfile) {
        if let Some(existing) = self.profiles.iter_mut().find(|p| p.id == profile.id) {
            *existing = profile;
        } else {
            self.profiles.push(profile);
        }
    }

    /// 删除指定配置档；若删除的是当前激活档则自动清空 `active_profile_id`
    pub fn remove_profile(&mut self, id: &str) -> bool {
        let before = self.profiles.len();
        self.profiles.retain(|p| p.id != id);
        let removed = self.profiles.len() < before;
        if removed && self.active_profile_id.as_deref() == Some(id) {
            self.active_profile_id = None;
        }
        removed
    }

    /// 切换当前激活的配置档
    pub fn set_active_profile(&mut self, id: &str) -> Result<(), AiError> {
        if self.profiles.iter().any(|p| p.id == id) {
            self.active_profile_id = Some(id.to_string());
            Ok(())
        } else {
            Err(AiError::InvalidConfig(format!("未找到配置档: {id}")))
        }
    }
}

/// 拉取模型列表的结果（失败时优雅回退到手动输入）
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelsFetchResult {
    pub models: Vec<String>,
    pub fallback_manual_input: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

/// 测试连接与 Tool Calling 能力探测结果
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConnectionTestResult {
    pub ok: bool,
    pub latency_ms: u64,
    pub supports_tool_calling: bool,
    pub degraded_read_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_code: Option<u16>,
    pub message: String,
}

/// 生成供前端回显的 API Key 掩码（例如 `sk-••••9f2a`）
pub fn mask_api_key(plaintext: &str) -> String {
    let chars: Vec<char> = plaintext.trim().chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    if chars.len() <= 6 {
        return "••••••".to_string();
    }
    let prefix: String = chars.iter().take(3).collect();
    let suffix: String = chars[chars.len() - 4..].iter().collect();
    format!("{prefix}••••{suffix}")
}

/// API Key 机密保护抽象（Windows 上由 DPAPI 实现，测试环境可注入内存实现）
pub trait SecretProtector: Send + Sync {
    fn protect(&self, plaintext: &str) -> Result<String, AiError>;
    fn unprotect(&self, ciphertext_b64: &str) -> Result<String, AiError>;
}

/// Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`) 实现
#[derive(Default, Debug, Clone, Copy)]
pub struct WindowsDpapiProtector;

impl SecretProtector for WindowsDpapiProtector {
    fn protect(&self, plaintext: &str) -> Result<String, AiError> {
        #[cfg(windows)]
        {
            use base64::Engine as _;
            use std::ptr;
            use windows::Win32::Foundation::{HLOCAL, LocalFree};
            use windows::Win32::Security::Cryptography::{
                CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
            };

            let bytes = plaintext.as_bytes();
            let input = CRYPT_INTEGER_BLOB {
                cbData: bytes.len() as u32,
                pbData: bytes.as_ptr() as *mut u8,
            };
            let mut output = CRYPT_INTEGER_BLOB::default();
            // SAFETY: input points to valid slice for the duration of the call;
            // output buffer allocated by DPAPI is freed with LocalFree below.
            let ok = unsafe {
                CryptProtectData(
                    &input,
                    windows::core::PCWSTR::null(),
                    None,
                    None,
                    None,
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            };
            if let Err(err) = ok {
                return Err(AiError::SecretProtection(format!(
                    "CryptProtectData 失败: {err}"
                )));
            }
            let cipher = unsafe {
                let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
                let vec = slice.to_vec();
                let _ = LocalFree(HLOCAL(output.pbData as *mut core::ffi::c_void));
                vec
            };
            let _ = ptr::null::<u8>();
            Ok(base64::engine::general_purpose::STANDARD.encode(cipher))
        }
        #[cfg(not(windows))]
        {
            let _ = plaintext;
            Err(AiError::SecretProtection(
                "Windows DPAPI 仅在 Windows 平台可用".into(),
            ))
        }
    }

    fn unprotect(&self, ciphertext_b64: &str) -> Result<String, AiError> {
        #[cfg(windows)]
        {
            use base64::Engine as _;
            use windows::Win32::Foundation::{HLOCAL, LocalFree};
            use windows::Win32::Security::Cryptography::{
                CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
            };

            let raw = base64::engine::general_purpose::STANDARD
                .decode(ciphertext_b64.trim())
                .map_err(|e| AiError::SecretProtection(format!("Base64 解码失败: {e}")))?;
            let input = CRYPT_INTEGER_BLOB {
                cbData: raw.len() as u32,
                pbData: raw.as_ptr() as *mut u8,
            };
            let mut output = CRYPT_INTEGER_BLOB::default();
            // SAFETY: input points to valid buffer; output buffer is freed via LocalFree.
            let ok = unsafe {
                CryptUnprotectData(
                    &input,
                    None,
                    None,
                    None,
                    None,
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            };
            if let Err(err) = ok {
                return Err(AiError::SecretProtection(format!(
                    "CryptUnprotectData 失败: {err}"
                )));
            }
            let plain_bytes = unsafe {
                let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
                let vec = slice.to_vec();
                let _ = LocalFree(HLOCAL(output.pbData as *mut core::ffi::c_void));
                vec
            };
            String::from_utf8(plain_bytes)
                .map_err(|e| AiError::SecretProtection(format!("UTF-8 解码失败: {e}")))
        }
        #[cfg(not(windows))]
        {
            let _ = ciphertext_b64;
            Err(AiError::SecretProtection(
                "Windows DPAPI 仅在 Windows 平台可用".into(),
            ))
        }
    }
}
