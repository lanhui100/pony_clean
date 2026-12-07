//! 统一三线协议对话客户端：支持 `openai_chat` / `openai_responses` / `anthropic_messages`。
//!
//! 职责：
//! - 序列化三套线协议请求体与解析响应体（含 Tool Calling）；
//! - 强制请求超时（默认 15s）与 `CancellationToken` 取消；
//! - 实现 `fetch_models()`（拉取 `/models`）与 `test_connection()`（连通性 + Tool Calling 探测）。

use crate::AiError;
use crate::provider::{AiProfile, ConnectionTestResult, ModelsFetchResult, ProtocolKind};
use crate::tools::{TOOL_GET_SYSTEM_SNAPSHOT, ToolSpec, find_tool};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

/// Anthropic Messages API 版本请求头
pub const ANTHROPIC_API_VERSION: &str = "2023-06-01";

/// 对话消息角色
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    System,
    User,
    Assistant,
    Tool,
}

/// 模型返回的单次工具调用
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ModelToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

/// 统一对话消息模型
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ChatMessage {
    pub role: ChatRole,
    #[serde(default)]
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ModelToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::System,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::User,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }
    }

    pub fn assistant(content: impl Into<String>, tool_calls: Vec<ModelToolCall>) -> Self {
        Self {
            role: ChatRole::Assistant,
            content: content.into(),
            tool_calls,
            tool_call_id: None,
            name: None,
        }
    }

    pub fn tool_result(
        tool_call_id: impl Into<String>,
        name: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            role: ChatRole::Tool,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id.into()),
            name: Some(name.into()),
        }
    }
}

/// 统一补全请求
#[derive(Clone, Debug)]
pub struct CompletionRequest {
    pub model: String,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolSpec>,
    pub max_tokens: Option<u32>,
    pub temperature: Option<f32>,
}

/// 统一补全响应
#[derive(Clone, Debug, PartialEq)]
pub struct CompletionResponse {
    pub text: String,
    pub tool_calls: Vec<ModelToolCall>,
    pub finish_reason: Option<String>,
}

/// 按协议类型构建 HTTP JSON 请求体（纯函数，便于单测验证）
pub fn build_request_body(protocol: ProtocolKind, req: &CompletionRequest) -> Value {
    match protocol {
        ProtocolKind::OpenAiChat => build_openai_chat_request(req),
        ProtocolKind::OpenAiResponses => build_openai_responses_request(req),
        ProtocolKind::AnthropicMessages => build_anthropic_messages_request(req),
    }
}

fn build_openai_chat_request(req: &CompletionRequest) -> Value {
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|m| match m.role {
            ChatRole::System => json!({ "role": "system", "content": m.content }),
            ChatRole::User => json!({ "role": "user", "content": m.content }),
            ChatRole::Assistant => {
                let mut obj = json!({ "role": "assistant" });
                if !m.content.is_empty() {
                    obj["content"] = Value::String(m.content.clone());
                } else if m.tool_calls.is_empty() {
                    obj["content"] = Value::String(String::new());
                } else {
                    obj["content"] = Value::Null;
                }
                if !m.tool_calls.is_empty() {
                    let calls: Vec<Value> = m
                        .tool_calls
                        .iter()
                        .map(|tc| {
                            json!({
                                "id": tc.id,
                                "type": "function",
                                "function": {
                                    "name": tc.name,
                                    "arguments": serde_json::to_string(&tc.arguments)
                                        .unwrap_or_else(|_| "{}".into())
                                }
                            })
                        })
                        .collect();
                    obj["tool_calls"] = Value::Array(calls);
                }
                obj
            }
            ChatRole::Tool => {
                let mut obj = json!({
                    "role": "tool",
                    "tool_call_id": m.tool_call_id.clone().unwrap_or_default(),
                    "content": m.content
                });
                if let Some(name) = &m.name {
                    obj["name"] = Value::String(name.clone());
                }
                obj
            }
        })
        .collect();

    let mut body = json!({
        "model": req.model,
        "messages": messages,
    });

    if !req.tools.is_empty() {
        let tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.parameters
                    }
                })
            })
            .collect();
        body["tools"] = Value::Array(tools);
        body["tool_choice"] = Value::String("auto".into());
    }
    if let Some(max_tokens) = req.max_tokens {
        body["max_tokens"] = json!(max_tokens);
    }
    if let Some(temp) = req.temperature {
        body["temperature"] = json!(temp);
    }
    body
}

fn build_openai_responses_request(req: &CompletionRequest) -> Value {
    let mut system_parts = Vec::new();
    let mut input_items = Vec::new();

    for m in &req.messages {
        match m.role {
            ChatRole::System => {
                if !m.content.trim().is_empty() {
                    system_parts.push(m.content.as_str());
                }
            }
            ChatRole::User => {
                input_items.push(json!({
                    "role": "user",
                    "content": m.content
                }));
            }
            ChatRole::Assistant => {
                if !m.content.is_empty() {
                    input_items.push(json!({
                        "role": "assistant",
                        "content": m.content
                    }));
                }
                for tc in &m.tool_calls {
                    input_items.push(json!({
                        "type": "function_call",
                        "call_id": tc.id,
                        "name": tc.name,
                        "arguments": serde_json::to_string(&tc.arguments)
                            .unwrap_or_else(|_| "{}".into())
                    }));
                }
            }
            ChatRole::Tool => {
                input_items.push(json!({
                    "type": "function_call_output",
                    "call_id": m.tool_call_id.clone().unwrap_or_default(),
                    "output": m.content
                }));
            }
        }
    }

    let mut body = json!({
        "model": req.model,
        "input": input_items,
    });
    if !system_parts.is_empty() {
        body["instructions"] = Value::String(system_parts.join("\n\n"));
    }
    if !req.tools.is_empty() {
        let tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                json!({
                    "type": "function",
                    "name": t.name,
                    "description": t.description,
                    "parameters": t.parameters
                })
            })
            .collect();
        body["tools"] = Value::Array(tools);
    }
    if let Some(max_tokens) = req.max_tokens {
        body["max_output_tokens"] = json!(max_tokens);
    }
    if let Some(temp) = req.temperature {
        body["temperature"] = json!(temp);
    }
    body
}

fn build_anthropic_messages_request(req: &CompletionRequest) -> Value {
    let mut system_parts = Vec::new();
    let mut messages = Vec::new();

    for m in &req.messages {
        match m.role {
            ChatRole::System => {
                if !m.content.trim().is_empty() {
                    system_parts.push(m.content.as_str());
                }
            }
            ChatRole::User => {
                messages.push(json!({
                    "role": "user",
                    "content": m.content
                }));
            }
            ChatRole::Assistant => {
                let mut blocks = Vec::new();
                if !m.content.is_empty() {
                    blocks.push(json!({ "type": "text", "text": m.content }));
                }
                for tc in &m.tool_calls {
                    blocks.push(json!({
                        "type": "tool_use",
                        "id": tc.id,
                        "name": tc.name,
                        "input": tc.arguments
                    }));
                }
                messages.push(json!({
                    "role": "assistant",
                    "content": blocks
                }));
            }
            ChatRole::Tool => {
                messages.push(json!({
                    "role": "user",
                    "content": [{
                        "type": "tool_result",
                        "tool_use_id": m.tool_call_id.clone().unwrap_or_default(),
                        "content": m.content
                    }]
                }));
            }
        }
    }

    let mut body = json!({
        "model": req.model,
        "max_tokens": req.max_tokens.unwrap_or(1024),
        "messages": messages,
    });
    if !system_parts.is_empty() {
        body["system"] = Value::String(system_parts.join("\n\n"));
    }
    if !req.tools.is_empty() {
        let tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.parameters
                })
            })
            .collect();
        body["tools"] = Value::Array(tools);
    }
    if let Some(temp) = req.temperature {
        body["temperature"] = json!(temp);
    }
    body
}

/// 按协议类型解析 HTTP JSON 响应体（纯函数，便于单测验证）
pub fn parse_response_body(
    protocol: ProtocolKind,
    body: &Value,
) -> Result<CompletionResponse, AiError> {
    match protocol {
        ProtocolKind::OpenAiChat => parse_openai_chat_response(body),
        ProtocolKind::OpenAiResponses => parse_openai_responses_response(body),
        ProtocolKind::AnthropicMessages => parse_anthropic_messages_response(body),
    }
}

fn parse_json_arguments(raw: Option<&Value>) -> Result<Value, AiError> {
    match raw {
        None | Some(Value::Null) => Ok(json!({})),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Ok(json!({}));
            }
            serde_json::from_str(trimmed)
                .map_err(|e| AiError::ProtocolParse(format!("工具调用参数 JSON 畸形: {e}")))
        }
        Some(obj @ Value::Object(_)) => Ok(obj.clone()),
        Some(other) => Err(AiError::ProtocolParse(format!(
            "工具调用参数类型非法: {other}"
        ))),
    }
}

fn parse_openai_chat_response(body: &Value) -> Result<CompletionResponse, AiError> {
    let choice = body
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .ok_or_else(|| AiError::ProtocolParse("OpenAI Chat 响应缺少 choices[0]".into()))?;

    let message = choice
        .get("message")
        .ok_or_else(|| AiError::ProtocolParse("OpenAI Chat 响应缺少 message".into()))?;

    let text = match message.get("content") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    };

    let mut tool_calls = Vec::new();
    if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
        for (idx, call) in calls.iter().enumerate() {
            let id = call
                .get("id")
                .and_then(Value::as_str)
                .map(ToString::to_string)
                .unwrap_or_else(|| format!("call_{idx}"));
            let func = call
                .get("function")
                .ok_or_else(|| AiError::ProtocolParse("tool_call 缺少 function 字段".into()))?;
            let name = func
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| AiError::ProtocolParse("tool_call 缺少 function.name".into()))?
                .to_string();
            let arguments = parse_json_arguments(func.get("arguments"))?;
            tool_calls.push(ModelToolCall {
                id,
                name,
                arguments,
            });
        }
    }

    let finish_reason = choice
        .get("finish_reason")
        .and_then(Value::as_str)
        .map(ToString::to_string);

    Ok(CompletionResponse {
        text,
        tool_calls,
        finish_reason,
    })
}

fn parse_openai_responses_response(body: &Value) -> Result<CompletionResponse, AiError> {
    let mut text_parts = Vec::new();
    let mut tool_calls = Vec::new();

    if let Some(output) = body.get("output").and_then(Value::as_array) {
        for (idx, item) in output.iter().enumerate() {
            match item.get("type").and_then(Value::as_str) {
                Some("message") => {
                    if let Some(contents) = item.get("content").and_then(Value::as_array) {
                        for part in contents {
                            if let Some(t) = part.get("text").and_then(Value::as_str) {
                                text_parts.push(t.to_string());
                            }
                        }
                    }
                }
                Some("function_call") => {
                    let id = item
                        .get("call_id")
                        .or_else(|| item.get("id"))
                        .and_then(Value::as_str)
                        .map(ToString::to_string)
                        .unwrap_or_else(|| format!("resp_call_{idx}"));
                    let name = item
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .ok_or_else(|| {
                            AiError::ProtocolParse("Responses function_call 缺少 name".into())
                        })?
                        .to_string();
                    let arguments = parse_json_arguments(item.get("arguments"))?;
                    tool_calls.push(ModelToolCall {
                        id,
                        name,
                        arguments,
                    });
                }
                _ => {}
            }
        }
    } else if let Some(output_text) = body.get("output_text").and_then(Value::as_str) {
        text_parts.push(output_text.to_string());
    } else {
        return Err(AiError::ProtocolParse(
            "OpenAI Responses 响应缺少 output 或 output_text".into(),
        ));
    }

    if text_parts.is_empty()
        && let Some(output_text) = body.get("output_text").and_then(Value::as_str)
    {
        text_parts.push(output_text.to_string());
    }

    let finish_reason = body
        .get("status")
        .and_then(Value::as_str)
        .map(ToString::to_string);

    Ok(CompletionResponse {
        text: text_parts.join(""),
        tool_calls,
        finish_reason,
    })
}

fn parse_anthropic_messages_response(body: &Value) -> Result<CompletionResponse, AiError> {
    let blocks = body
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| AiError::ProtocolParse("Anthropic 响应缺少 content 数组".into()))?;

    let mut text_parts = Vec::new();
    let mut tool_calls = Vec::new();

    for (idx, block) in blocks.iter().enumerate() {
        match block.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(t) = block.get("text").and_then(Value::as_str) {
                    text_parts.push(t.to_string());
                }
            }
            Some("tool_use") => {
                let id = block
                    .get("id")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
                    .unwrap_or_else(|| format!("toolu_{idx}"));
                let name = block
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| AiError::ProtocolParse("Anthropic tool_use 缺少 name".into()))?
                    .to_string();
                let arguments = parse_json_arguments(block.get("input"))?;
                tool_calls.push(ModelToolCall {
                    id,
                    name,
                    arguments,
                });
            }
            _ => {}
        }
    }

    let finish_reason = body
        .get("stop_reason")
        .and_then(Value::as_str)
        .map(ToString::to_string);

    Ok(CompletionResponse {
        text: text_parts.join(""),
        tool_calls,
        finish_reason,
    })
}

/// 解析 `/models` 接口返回的模型 ID 列表（兼容 OpenAI / Anthropic / Ollama 响应格式）
pub fn parse_models_response(body: &Value) -> Vec<String> {
    let mut ids = BTreeSet::new();
    if let Some(data) = body.get("data").and_then(Value::as_array) {
        for item in data {
            if let Some(id) = item
                .get("id")
                .or_else(|| item.get("name"))
                .and_then(Value::as_str)
            {
                let trimmed = id.trim();
                if !trimmed.is_empty() {
                    ids.insert(trimmed.to_string());
                }
            }
        }
    }
    if ids.is_empty()
        && let Some(models) = body.get("models").and_then(Value::as_array)
    {
        for item in models {
            if let Some(id) = item
                .get("id")
                .or_else(|| item.get("name"))
                .and_then(Value::as_str)
            {
                let trimmed = id.trim();
                if !trimmed.is_empty() {
                    ids.insert(trimmed.to_string());
                }
            }
        }
    }
    ids.into_iter().collect()
}

/// HTTP 异步 AI 客户端
#[derive(Clone, Debug)]
pub struct AiClient {
    http: reqwest::Client,
    timeout: Duration,
}

impl AiClient {
    pub fn new(timeout_sec: u64) -> Result<Self, AiError> {
        let clamped = timeout_sec.clamp(1, 120);
        let timeout = Duration::from_secs(clamped);
        let http = reqwest::Client::builder()
            .timeout(timeout)
            .build()
            .map_err(|e| AiError::Http(format!("初始化 HTTP 客户端失败: {e}")))?;
        Ok(Self { http, timeout })
    }

    pub fn timeout_sec(&self) -> u64 {
        self.timeout.as_secs()
    }

    fn apply_auth_headers(
        &self,
        mut req: reqwest::RequestBuilder,
        protocol: ProtocolKind,
        api_key: Option<&str>,
    ) -> reqwest::RequestBuilder {
        let key = api_key.map(str::trim).filter(|k| !k.is_empty());
        match protocol {
            ProtocolKind::OpenAiChat | ProtocolKind::OpenAiResponses => {
                if let Some(k) = key {
                    req = req.bearer_auth(k);
                }
            }
            ProtocolKind::AnthropicMessages => {
                req = req.header("anthropic-version", ANTHROPIC_API_VERSION);
                if let Some(k) = key {
                    req = req.header("x-api-key", k);
                }
            }
        }
        req
    }

    async fn send_with_cancel(
        &self,
        builder: reqwest::RequestBuilder,
        cancel: Option<&CancellationToken>,
    ) -> Result<reqwest::Response, AiError> {
        let timeout_sec = self.timeout.as_secs();
        let fut = builder.send();
        let resp = if let Some(token) = cancel {
            tokio::select! {
                _ = token.cancelled() => return Err(AiError::Cancelled),
                res = fut => res,
            }
        } else {
            fut.await
        };

        resp.map_err(|e| {
            if e.is_timeout() {
                AiError::Timeout { timeout_sec }
            } else {
                AiError::Http(e.to_string())
            }
        })
    }

    /// 发起一次对话补全请求
    pub async fn complete(
        &self,
        profile: &AiProfile,
        api_key: Option<&str>,
        req: &CompletionRequest,
        cancel: Option<&CancellationToken>,
    ) -> Result<CompletionResponse, AiError> {
        profile.validate(api_key)?;
        let url = profile.build_url(profile.protocol.endpoint_path())?;
        let payload = build_request_body(profile.protocol, req);

        let builder = self
            .apply_auth_headers(self.http.post(&url), profile.protocol, api_key)
            .json(&payload);

        let resp = self.send_with_cancel(builder, cancel).await?;
        let status = resp.status().as_u16();
        let raw_text = resp
            .text()
            .await
            .map_err(|e| AiError::Http(format!("读取响应失败: {e}")))?;

        if status == 401 || status == 403 {
            return Err(AiError::AuthFailed {
                status,
                message: extract_error_message(&raw_text),
            });
        }
        if !(200..300).contains(&status) {
            return Err(AiError::ApiError {
                status,
                message: extract_error_message(&raw_text),
            });
        }

        let json_body: Value = serde_json::from_str(&raw_text)
            .map_err(|e| AiError::ProtocolParse(format!("响应非合法 JSON: {e}")))?;
        parse_response_body(profile.protocol, &json_body)
    }

    /// 拉取 Provider 的可用模型列表 (`GET /models`)
    pub async fn fetch_models(
        &self,
        profile: &AiProfile,
        api_key: Option<&str>,
        cancel: Option<&CancellationToken>,
    ) -> Result<Vec<String>, AiError> {
        let url = profile.build_url(profile.protocol.models_path())?;
        let builder = self.apply_auth_headers(self.http.get(&url), profile.protocol, api_key);
        let resp = self.send_with_cancel(builder, cancel).await?;
        let status = resp.status().as_u16();
        let raw_text = resp
            .text()
            .await
            .map_err(|e| AiError::Http(format!("读取模型列表失败: {e}")))?;

        if status == 401 || status == 403 {
            return Err(AiError::AuthFailed {
                status,
                message: extract_error_message(&raw_text),
            });
        }
        if !(200..300).contains(&status) {
            return Err(AiError::ApiError {
                status,
                message: extract_error_message(&raw_text),
            });
        }

        let json_body: Value = serde_json::from_str(&raw_text)
            .map_err(|e| AiError::ProtocolParse(format!("模型列表非合法 JSON: {e}")))?;
        Ok(parse_models_response(&json_body))
    }

    /// 拉取模型列表（失败时优雅回退到手动输入，保留缓存模型）
    pub async fn fetch_models_graceful(
        &self,
        profile: &AiProfile,
        api_key: Option<&str>,
        cancel: Option<&CancellationToken>,
    ) -> ModelsFetchResult {
        match self.fetch_models(profile, api_key, cancel).await {
            Ok(models) if !models.is_empty() => ModelsFetchResult {
                models,
                fallback_manual_input: false,
                warning: None,
            },
            Ok(_) => ModelsFetchResult {
                models: profile.cached_models.clone(),
                fallback_manual_input: true,
                warning: Some("服务端未返回任何模型，可手动输入模型 ID".into()),
            },
            Err(err) => ModelsFetchResult {
                models: profile.cached_models.clone(),
                fallback_manual_input: true,
                warning: Some(format!("拉取模型列表失败（可手动输入模型 ID）: {err}")),
            },
        }
    }

    /// 测试连通性并执行极简只读 Tool Calling 能力探测。
    /// 若目标模型不支持函数调用，明确标记 `degraded_read_only = true`。
    pub async fn test_connection(
        &self,
        profile: &AiProfile,
        api_key: Option<&str>,
        cancel: Option<&CancellationToken>,
    ) -> ConnectionTestResult {
        let start = Instant::now();
        if let Err(err) = profile.validate(api_key) {
            return ConnectionTestResult {
                ok: false,
                latency_ms: 0,
                supports_tool_calling: false,
                degraded_read_only: true,
                status_code: None,
                message: err.to_string(),
            };
        }

        let probe_tool = find_tool(TOOL_GET_SYSTEM_SNAPSHOT).into_iter().collect();
        let probe_req = CompletionRequest {
            model: profile.model.clone(),
            messages: vec![
                ChatMessage::system(
                    "You are a connectivity probe. Call the `get_system_snapshot` tool if tool calling is supported; otherwise reply with `pong`.",
                ),
                ChatMessage::user("ping"),
            ],
            tools: probe_tool,
            max_tokens: Some(64),
            temperature: Some(0.0),
        };

        match self.complete(profile, api_key, &probe_req, cancel).await {
            Ok(resp) => {
                let latency_ms = start.elapsed().as_millis() as u64;
                let supports_tools = !resp.tool_calls.is_empty();
                if supports_tools {
                    ConnectionTestResult {
                        ok: true,
                        latency_ms,
                        supports_tool_calling: true,
                        degraded_read_only: false,
                        status_code: Some(200),
                        message: format!(
                            "连接成功（{latency_ms}ms），已验证支持 Tool Calling 受控执行模式"
                        ),
                    }
                } else {
                    ConnectionTestResult {
                        ok: true,
                        latency_ms,
                        supports_tool_calling: false,
                        degraded_read_only: true,
                        status_code: Some(200),
                        message: "该模型仅支持纯文本问答，将自动降级为只读建议模式（无法生成可执行行动单）".into(),
                    }
                }
            }
            Err(AiError::AuthFailed { status, message }) => ConnectionTestResult {
                ok: false,
                latency_ms: start.elapsed().as_millis() as u64,
                supports_tool_calling: false,
                degraded_read_only: true,
                status_code: Some(status),
                message: format!("鉴权失败 (HTTP {status}): {message}"),
            },
            Err(AiError::Timeout { timeout_sec }) => ConnectionTestResult {
                ok: false,
                latency_ms: start.elapsed().as_millis() as u64,
                supports_tool_calling: false,
                degraded_read_only: true,
                status_code: None,
                message: format!("连接超时（超过 {timeout_sec}s）"),
            },
            Err(AiError::ApiError { status, message }) if status == 400 || status == 422 => {
                // 部分本地或旧模型不支持 tools 字段（返回 400/422），尝试纯文本回退探测
                let plain_req = CompletionRequest {
                    model: profile.model.clone(),
                    messages: vec![ChatMessage::user("Reply with pong.")],
                    tools: Vec::new(),
                    max_tokens: Some(16),
                    temperature: Some(0.0),
                };
                match self.complete(profile, api_key, &plain_req, cancel).await {
                    Ok(_) => ConnectionTestResult {
                        ok: true,
                        latency_ms: start.elapsed().as_millis() as u64,
                        supports_tool_calling: false,
                        degraded_read_only: true,
                        status_code: Some(200),
                        message: "该模型仅支持纯文本问答，将自动降级为只读建议模式（无法生成可执行行动单）".into(),
                    },
                    Err(_) => ConnectionTestResult {
                        ok: false,
                        latency_ms: start.elapsed().as_millis() as u64,
                        supports_tool_calling: false,
                        degraded_read_only: true,
                        status_code: Some(status),
                        message: format!("请求被拒绝 (HTTP {status}): {message}"),
                    },
                }
            }
            Err(err) => ConnectionTestResult {
                ok: false,
                latency_ms: start.elapsed().as_millis() as u64,
                supports_tool_calling: false,
                degraded_read_only: true,
                status_code: None,
                message: err.to_string(),
            },
        }
    }
}

fn extract_error_message(raw: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(raw) {
        if let Some(msg) = v
            .get("error")
            .and_then(|e| e.get("message").or(Some(e)))
            .and_then(Value::as_str)
        {
            return msg.to_string();
        }
        if let Some(msg) = v.get("message").and_then(Value::as_str) {
            return msg.to_string();
        }
    }
    let trimmed = raw.trim();
    if trimmed.len() > 240 {
        format!("{}...", &trimmed.chars().take(240).collect::<String>())
    } else {
        trimmed.to_string()
    }
}
