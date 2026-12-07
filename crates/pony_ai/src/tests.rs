use crate::AiError;
use crate::client::{
    AiClient, ChatMessage, CompletionRequest, ModelToolCall, build_request_body,
    parse_models_response, parse_response_body,
};
use crate::planner::{
    DEFAULT_PLAN_TTL_SECS, PlanStore, ProcessIdentity, ProcessInspector, ReadOnlyToolExecutor,
    run_planning_turn,
};
use crate::policy::{
    PolicyBlockCode, PolicyDecision, PolicyGate, is_core_system_process, is_path_blocked,
};
use crate::provider::{
    AiConfig, AiProfile, ProtocolKind, ProviderKind, SecretProtector, builtin_provider_presets,
    mask_api_key, preset_for,
};
use crate::redact::{Redactor, preview_redacted_context};
use crate::tools::{
    PlannedOperation, TOOL_APPLY_DEBLOAT_RULES, TOOL_CLEAN_SAFE_TARGETS, TOOL_GET_SYSTEM_SNAPSHOT,
    TOOL_INSPECT_DIRECTORY_SUMMARY, TOOL_KILL_PROCESS, TOOL_SET_SCHEDULED_TASK, TOOL_TRIM_MEMORY,
    TOOL_UNINSTALL_WHITELISTED_UWP, ToolTier, builtin_tools, find_tool, read_only_tools,
};
use base64::Engine as _;
use pony_core::cleaner::{SafetyLevel, default_targets};
use pony_core::debloat::catalog::builtin_rules;
use pony_core::debloat::model::RuleTarget;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

// ==================== Mock 辅助工具 ====================

struct MockXorProtector;

impl SecretProtector for MockXorProtector {
    fn protect(&self, plaintext: &str) -> Result<String, AiError> {
        let xored: Vec<u8> = plaintext.as_bytes().iter().map(|b| b ^ 0x5A).collect();
        Ok(base64::engine::general_purpose::STANDARD.encode(xored))
    }

    fn unprotect(&self, ciphertext_b64: &str) -> Result<String, AiError> {
        let raw = base64::engine::general_purpose::STANDARD
            .decode(ciphertext_b64)
            .map_err(|e| AiError::SecretProtection(e.to_string()))?;
        let plain: Vec<u8> = raw.into_iter().map(|b| b ^ 0x5A).collect();
        String::from_utf8(plain).map_err(|e| AiError::SecretProtection(e.to_string()))
    }
}

struct MockProcessInspector {
    procs: Mutex<HashMap<u32, ProcessIdentity>>,
}

impl MockProcessInspector {
    fn new(list: Vec<ProcessIdentity>) -> Self {
        let mut map = HashMap::new();
        for p in list {
            map.insert(p.pid, p);
        }
        Self {
            procs: Mutex::new(map),
        }
    }

    fn set(&self, proc_info: ProcessIdentity) {
        self.procs.lock().unwrap().insert(proc_info.pid, proc_info);
    }

    fn remove(&self, pid: u32) {
        self.procs.lock().unwrap().remove(&pid);
    }
}

impl ProcessInspector for MockProcessInspector {
    fn inspect_process(&self, pid: u32) -> Option<ProcessIdentity> {
        self.procs.lock().unwrap().get(&pid).cloned()
    }
}

struct MockL0Executor;

impl ReadOnlyToolExecutor for MockL0Executor {
    fn execute_l0(&self, tool_name: &str, _args: &Value) -> Result<Value, String> {
        match tool_name {
            TOOL_GET_SYSTEM_SNAPSHOT => Ok(json!({
                "cpu_usage": 82.5,
                "top_processes": [
                    {
                        "pid": 4321,
                        "name": "heavy_worker.exe",
                        "exe_path": r"C:\Users\Alice\AppData\Local\Heavy\heavy_worker.exe --token=supersecret123"
                    }
                ]
            })),
            _ => Ok(json!({ "ok": true })),
        }
    }
}

async fn spawn_mock_server(responses: Vec<(u16, String)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let queue = Arc::new(Mutex::new(responses.into_iter().collect::<Vec<_>>()));

    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            let mut buf = vec![0u8; 16384];
            let _ = socket.read(&mut buf).await;

            let next = {
                let mut q = queue.lock().unwrap();
                if q.is_empty() {
                    None
                } else {
                    Some(q.remove(0))
                }
            };
            let Some((status, body)) = next else {
                break;
            };
            let reason = match status {
                200 => "OK",
                400 => "Bad Request",
                401 => "Unauthorized",
                404 => "Not Found",
                _ => "Error",
            };
            let resp = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(resp.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });

    format!("http://{addr}/v1")
}

// ==================== 1. 三线协议请求/响应测试 ====================

#[test]
fn protocol_openai_chat_request_and_response() {
    let req = CompletionRequest {
        model: "gpt-4o-mini".into(),
        messages: vec![
            ChatMessage::system("sys prompt"),
            ChatMessage::user("check cpu"),
        ],
        tools: read_only_tools(),
        max_tokens: Some(256),
        temperature: Some(0.1),
    };

    let payload = build_request_body(ProtocolKind::OpenAiChat, &req);
    assert_eq!(payload["model"], "gpt-4o-mini");
    assert_eq!(payload["tool_choice"], "auto");
    assert_eq!(payload["tools"][0]["type"], "function");
    assert_eq!(
        payload["tools"][0]["function"]["name"],
        TOOL_GET_SYSTEM_SNAPSHOT
    );

    let resp_json = json!({
        "choices": [{
            "finish_reason": "tool_calls",
            "message": {
                "role": "assistant",
                "content": "正在排查系统资源占用...",
                "tool_calls": [{
                    "id": "call_1",
                    "type": "function",
                    "function": {
                        "name": "kill_process",
                        "arguments": "{\"pid\":4321,\"expected_name\":\"chrome.exe\"}"
                    }
                }]
            }
        }]
    });
    let parsed = parse_response_body(ProtocolKind::OpenAiChat, &resp_json).unwrap();
    assert_eq!(parsed.text, "正在排查系统资源占用...");
    assert_eq!(parsed.tool_calls.len(), 1);
    assert_eq!(parsed.tool_calls[0].id, "call_1");
    assert_eq!(parsed.tool_calls[0].name, "kill_process");
    assert_eq!(parsed.tool_calls[0].arguments["pid"], 4321);

    // 畸形 JSON 参数必须报错
    let malformed = json!({
        "choices": [{
            "message": {
                "role": "assistant",
                "tool_calls": [{
                    "id": "call_bad",
                    "type": "function",
                    "function": { "name": "kill_process", "arguments": "{not-json" }
                }]
            }
        }]
    });
    assert!(matches!(
        parse_response_body(ProtocolKind::OpenAiChat, &malformed),
        Err(AiError::ProtocolParse(_))
    ));
}

#[test]
fn protocol_openai_responses_request_and_response() {
    let req = CompletionRequest {
        model: "gpt-5-mini".into(),
        messages: vec![
            ChatMessage::system("bounded operator"),
            ChatMessage::user("clean junk"),
            ChatMessage::assistant(
                "",
                vec![ModelToolCall {
                    id: "fc_1".into(),
                    name: TOOL_GET_SYSTEM_SNAPSHOT.into(),
                    arguments: json!({}),
                }],
            ),
            ChatMessage::tool_result("fc_1", TOOL_GET_SYSTEM_SNAPSHOT, r#"{"cpu":20}"#),
        ],
        tools: read_only_tools(),
        max_tokens: Some(512),
        temperature: None,
    };

    let payload = build_request_body(ProtocolKind::OpenAiResponses, &req);
    assert_eq!(payload["model"], "gpt-5-mini");
    assert_eq!(payload["instructions"], "bounded operator");
    assert_eq!(payload["max_output_tokens"], 512);
    assert_eq!(payload["tools"][0]["type"], "function");
    assert_eq!(payload["tools"][0]["name"], TOOL_GET_SYSTEM_SNAPSHOT);
    assert_eq!(payload["input"][1]["type"], "function_call");
    assert_eq!(payload["input"][2]["type"], "function_call_output");

    let resp_json = json!({
        "status": "completed",
        "output": [
            {
                "type": "message",
                "content": [{ "type": "output_text", "text": "建议清理安全临时目录。" }]
            },
            {
                "type": "function_call",
                "call_id": "call_resp_1",
                "name": "trim_memory",
                "arguments": "{}"
            }
        ]
    });
    let parsed = parse_response_body(ProtocolKind::OpenAiResponses, &resp_json).unwrap();
    assert_eq!(parsed.text, "建议清理安全临时目录。");
    assert_eq!(parsed.tool_calls.len(), 1);
    assert_eq!(parsed.tool_calls[0].id, "call_resp_1");
    assert_eq!(parsed.tool_calls[0].name, TOOL_TRIM_MEMORY);
}

#[test]
fn protocol_anthropic_messages_request_and_response() {
    let req = CompletionRequest {
        model: "claude-sonnet-4-5".into(),
        messages: vec![
            ChatMessage::system("anthropic sys"),
            ChatMessage::user("disable win11 ads"),
        ],
        tools: read_only_tools(),
        max_tokens: Some(800),
        temperature: Some(0.2),
    };

    let payload = build_request_body(ProtocolKind::AnthropicMessages, &req);
    assert_eq!(payload["model"], "claude-sonnet-4-5");
    assert_eq!(payload["system"], "anthropic sys");
    assert_eq!(payload["max_tokens"], 800);
    assert_eq!(payload["tools"][0]["name"], TOOL_GET_SYSTEM_SNAPSHOT);
    assert!(payload["tools"][0].get("input_schema").is_some());

    let resp_json = json!({
        "stop_reason": "tool_use",
        "content": [
            { "type": "text", "text": "我将先查询可应用的瘦身规则。" },
            {
                "type": "tool_use",
                "id": "toolu_01",
                "name": "apply_debloat_rules",
                "input": { "rule_ids": ["ads.lockscreen_tips"] }
            }
        ]
    });
    let parsed = parse_response_body(ProtocolKind::AnthropicMessages, &resp_json).unwrap();
    assert_eq!(parsed.text, "我将先查询可应用的瘦身规则。");
    assert_eq!(parsed.finish_reason.as_deref(), Some("tool_use"));
    assert_eq!(parsed.tool_calls.len(), 1);
    assert_eq!(parsed.tool_calls[0].id, "toolu_01");
    assert_eq!(parsed.tool_calls[0].name, TOOL_APPLY_DEBLOAT_RULES);
    assert_eq!(
        parsed.tool_calls[0].arguments["rule_ids"][0],
        "ads.lockscreen_tips"
    );
}

// ==================== 2. Provider 预设与配置档测试 ====================

#[test]
fn provider_presets_and_config_management() {
    let presets = builtin_provider_presets();
    assert_eq!(presets.len(), 8);

    // 验证 Google Gemini 走官方 OpenAI 兼容端点
    let gemini = preset_for(ProviderKind::GoogleGemini);
    assert_eq!(gemini.default_protocol, ProtocolKind::OpenAiChat);
    assert_eq!(
        gemini.default_base_url,
        "https://generativelanguage.googleapis.com/v1beta/openai"
    );

    // 验证 OpenAI 默认走 Responses，Anthropic 走 Messages
    assert_eq!(
        preset_for(ProviderKind::OpenAi).default_protocol,
        ProtocolKind::OpenAiResponses
    );
    assert_eq!(
        preset_for(ProviderKind::Anthropic).default_protocol,
        ProtocolKind::AnthropicMessages
    );

    // 默认配置必须关闭
    let mut cfg = AiConfig::default();
    assert!(!cfg.enabled);
    assert_eq!(cfg.timeout_sec, 15);
    assert!(cfg.active_profile().is_none());

    // 本地 Ollama 允许空 Key 放行
    let ollama = AiProfile::from_preset(
        "local-ollama",
        "本机 Ollama",
        ProviderKind::Ollama,
        "qwen2.5:14b",
    );
    assert!(ollama.validate(None).is_ok());

    // 云端 OpenAI 空 Key 必须拒绝；经保护器加密后不落盘明文
    let mut openai =
        AiProfile::from_preset("cloud-openai", "OpenAI", ProviderKind::OpenAi, "gpt-5");
    assert!(openai.validate(None).is_err());

    let protector = MockXorProtector;
    let raw_key = "sk-test-secret-9f2a";
    openai.set_api_key(raw_key, &protector).unwrap();
    let stored = openai.api_key_dpapi.as_deref().unwrap();
    assert!(!stored.contains(raw_key));
    assert_eq!(
        openai.resolve_api_key(&protector).unwrap().as_deref(),
        Some(raw_key)
    );
    assert_eq!(mask_api_key(raw_key), "sk-••••9f2a");

    // 多 Profile 增删切
    cfg.upsert_profile(ollama);
    cfg.upsert_profile(openai);
    cfg.set_active_profile("local-ollama").unwrap();
    assert_eq!(cfg.active_profile().unwrap().id, "local-ollama");
    assert!(cfg.remove_profile("local-ollama"));
    assert!(cfg.active_profile().is_none());
}

#[test]
fn parse_models_list_formats() {
    let openai_fmt = json!({
        "data": [
            { "id": "gpt-5-mini" },
            { "id": "gpt-4o" },
            { "id": "gpt-4o" }
        ]
    });
    assert_eq!(
        parse_models_response(&openai_fmt),
        vec!["gpt-4o".to_string(), "gpt-5-mini".to_string()]
    );

    let ollama_fmt = json!({
        "models": [
            { "name": "qwen2.5:14b" },
            { "name": "llama3.1:8b" }
        ]
    });
    assert_eq!(
        parse_models_response(&ollama_fmt),
        vec!["llama3.1:8b".to_string(), "qwen2.5:14b".to_string()]
    );
}

// ==================== 3. 强脱敏测试 ====================

#[test]
fn redactor_masks_usernames_and_cli_secrets() {
    let redactor = Redactor::new(vec!["Alice".into()], 512);

    let win_path = r"C:\Users\Alice\AppData\Local\Temp\debug.log";
    let redacted_win = redactor.redact_str(win_path);
    assert_eq!(
        redacted_win,
        r"C:\Users\<USER>\AppData\Local\Temp\debug.log"
    );
    assert!(!redacted_win.contains("Alice"));

    // Public 等内置目录名不误伤
    assert_eq!(
        redactor.redact_str(r"C:\Users\Public\Documents"),
        r"C:\Users\Public\Documents"
    );

    // Unix / macOS 路径脱敏
    assert_eq!(
        redactor.redact_str("/home/alice/.ssh/config"),
        "/home/<USER>/.ssh/config"
    );
    assert_eq!(
        redactor.redact_str("/Users/bob/Library/Caches"),
        "/Users/<USER>/Library/Caches"
    );

    // 命令行 Token / API Key / Bearer / Password 剥离
    let cmd = "worker.exe --token=secret_abc_123 --api-key=sk-1234567890abcdef -H 'Authorization: Bearer eyJhbGciOiJIUzI1NiJ9' password=mySuperPass123 OPENAI_API_KEY=sk-proj-abcdefghijklmno";
    let redacted_cmd = redactor.redact_str(cmd);
    assert!(!redacted_cmd.contains("secret_abc_123"));
    assert!(!redacted_cmd.contains("sk-1234567890abcdef"));
    assert!(!redacted_cmd.contains("eyJhbGciOiJIUzI1NiJ9"));
    assert!(!redacted_cmd.contains("mySuperPass123"));
    assert!(!redacted_cmd.contains("sk-proj-abcdefghijklmno"));
    assert!(redacted_cmd.contains("--token=<REDACTED>"));
    assert!(redacted_cmd.contains("--api-key=<REDACTED>"));
    assert!(redacted_cmd.contains("Bearer <REDACTED>"));

    // 设置页出站预览 JSON 深度脱敏
    let raw_ctx = json!({
        "processes": [
            {
                "name": "node.exe",
                "path": r"C:\Users\Alice\Projects\app\node.exe",
                "cmdline": "node server.js --token=topsecret999"
            }
        ]
    });
    let preview = preview_redacted_context(&raw_ctx);
    let serialized = preview.to_string();
    assert!(!serialized.contains("Alice"));
    assert!(!serialized.contains("topsecret999"));
    assert!(serialized.contains("<USER>"));
    assert!(serialized.contains("<REDACTED>"));
}

// ==================== 4. 闭集工具与 L3 策略门禁测试 ====================

#[test]
fn closed_tool_registry_excludes_shell_and_arbitrary_file_tools() {
    let l0 = read_only_tools();
    assert_eq!(l0.len(), 5);
    assert!(l0.iter().all(|t| t.tier == ToolTier::L0ReadOnly));

    let all = builtin_tools();
    assert!(all.len() > 5);

    for forbidden_tool in [
        "shell",
        "run_shell",
        "powershell",
        "cmd",
        "exec",
        "delete_file",
        "write_file",
        "write_registry",
    ] {
        assert!(
            find_tool(forbidden_tool).is_none(),
            "物理上绝不能注册 {forbidden_tool}"
        );
    }
}

#[test]
fn policy_gate_hard_blocks_l3_core_processes() {
    let gate = PolicyGate::new();

    for (pid, name) in [
        (0, "System Idle Process"),
        (4, "System"),
        (3, "anything.exe"),
        (612, "csrss.exe"),
        (612, "CSRSS"),
        (820, "lsass.exe"),
        (1024, "dwm.exe"),
        (2048, "explorer.exe"),
        (3096, "MsMpEng.exe"),
        (4096, "svchost.exe"),
    ] {
        assert!(is_core_system_process(pid, name));
        let call = ModelToolCall {
            id: "tc".into(),
            name: TOOL_KILL_PROCESS.into(),
            arguments: json!({ "pid": pid, "expected_name": name }),
        };
        match gate.evaluate_write_call(&call) {
            PolicyDecision::Blocked(v) => {
                assert_eq!(v.reason_code, PolicyBlockCode::CoreSystemProcess);
            }
            PolicyDecision::Allowed(_) => panic!("必须硬拦截核心进程 {name} (PID {pid})"),
        }
    }

    // 普通第三方进程允许进入待确认计划
    let normal_call = ModelToolCall {
        id: "tc_ok".into(),
        name: TOOL_KILL_PROCESS.into(),
        arguments: json!({ "pid": 9876, "expected_name": "chrome.exe" }),
    };
    match gate.evaluate_write_call(&normal_call) {
        PolicyDecision::Allowed(act) => {
            assert_eq!(act.tier, ToolTier::L2ConfirmWrite);
            assert_eq!(
                act.operation,
                PlannedOperation::KillProcess {
                    pid: 9876,
                    expected_name: "chrome.exe".into()
                }
            );
        }
        PolicyDecision::Blocked(v) => panic!("普通进程不应被拦截: {v:?}"),
    }
}

#[test]
fn policy_gate_hard_blocks_protected_paths_and_invalid_targets_and_rules() {
    let gate = PolicyGate::new();

    // 1. 受保护路径拦截
    for path in [
        r"C:\Windows\System32\config",
        r"C:\Program Files",
        r"\\?\GLOBALROOT\Device\HarddiskVolume1\Windows",
        "/etc",
    ] {
        assert!(is_path_blocked(Path::new(path)), "路径必须受保护: {path}");
        let read_call = ModelToolCall {
            id: "r1".into(),
            name: TOOL_INSPECT_DIRECTORY_SUMMARY.into(),
            arguments: json!({ "path": path }),
        };
        let err = gate.validate_read_call(&read_call).unwrap_err();
        assert_eq!(err.reason_code, PolicyBlockCode::ProtectedPath);
    }

    // 2. 清理目标白名单：Safe 放行，非 Safe / 未登记硬拦截
    let targets = default_targets();
    let safe_target = targets
        .iter()
        .find(|t| t.level == SafetyLevel::Safe)
        .expect("cleaner should have Safe target");
    let ok_clean = ModelToolCall {
        id: "c1".into(),
        name: TOOL_CLEAN_SAFE_TARGETS.into(),
        arguments: json!({ "target_ids": [safe_target.id] }),
    };
    assert!(matches!(
        gate.evaluate_write_call(&ok_clean),
        PolicyDecision::Allowed(_)
    ));

    let unlisted_clean = ModelToolCall {
        id: "c2".into(),
        name: TOOL_CLEAN_SAFE_TARGETS.into(),
        arguments: json!({ "target_ids": ["nonexistent_target_xyz"] }),
    };
    match gate.evaluate_write_call(&unlisted_clean) {
        PolicyDecision::Blocked(v) => {
            assert_eq!(v.reason_code, PolicyBlockCode::UnlistedCleanTarget);
        }
        _ => panic!("未登记清理目标必须拦截"),
    }

    if let Some(confirm_target) = targets.iter().find(|t| t.level != SafetyLevel::Safe) {
        let non_safe_clean = ModelToolCall {
            id: "c3".into(),
            name: TOOL_CLEAN_SAFE_TARGETS.into(),
            arguments: json!({ "target_ids": [confirm_target.id] }),
        };
        match gate.evaluate_write_call(&non_safe_clean) {
            PolicyDecision::Blocked(v) => {
                assert_eq!(v.reason_code, PolicyBlockCode::NonSafeCleanTarget);
            }
            _ => panic!("非 Safe 清理目标必须拦截"),
        }
    }

    // 3. Debloat 规则白名单：合法规则放行，未登记规则硬拦截
    let valid_rule_call = ModelToolCall {
        id: "d1".into(),
        name: TOOL_APPLY_DEBLOAT_RULES.into(),
        arguments: json!({ "rule_ids": ["ads.lockscreen_tips"] }),
    };
    assert!(matches!(
        gate.evaluate_write_call(&valid_rule_call),
        PolicyDecision::Allowed(_)
    ));

    let invalid_rule_call = ModelToolCall {
        id: "d2".into(),
        name: TOOL_APPLY_DEBLOAT_RULES.into(),
        arguments: json!({ "rule_ids": ["evil.disable_defender"] }),
    };
    match gate.evaluate_write_call(&invalid_rule_call) {
        PolicyDecision::Blocked(v) => {
            assert_eq!(v.reason_code, PolicyBlockCode::UnlistedDebloatRule);
        }
        _ => panic!("不在 catalog 中的瘦身规则必须硬拦截"),
    }

    // 4. 受保护计划任务硬拦截
    let bad_task = ModelToolCall {
        id: "t1".into(),
        name: TOOL_SET_SCHEDULED_TASK.into(),
        arguments: json!({
            "id": r"\Microsoft\Windows\Windows Defender\Windows Defender Scheduled Scan",
            "enabled": false
        }),
    };
    match gate.evaluate_write_call(&bad_task) {
        PolicyDecision::Blocked(v) => {
            assert_eq!(v.reason_code, PolicyBlockCode::ForbiddenScheduledTask);
        }
        _ => panic!("Defender 计划任务必须硬拦截"),
    }

    // 5. UWP 卸载白名单：核心 Store 拦截，未登记拦截，白名单内放行
    let store_uwp = ModelToolCall {
        id: "u1".into(),
        name: TOOL_UNINSTALL_WHITELISTED_UWP.into(),
        arguments: json!({ "package_family_name": "Microsoft.WindowsStore_8wekyb3d8bbwe" }),
    };
    assert!(matches!(
        gate.evaluate_write_call(&store_uwp),
        PolicyDecision::Blocked(_)
    ));

    let whitelisted_pfn = builtin_rules()
        .into_iter()
        .flat_map(|r| r.targets)
        .find_map(|t| match t {
            RuleTarget::AppxPackage {
                package_family_name,
                ..
            } => Some(package_family_name),
            _ => None,
        })
        .expect("catalog should contain at least one whitelisted UWP package");
    let ok_uwp = ModelToolCall {
        id: "u2".into(),
        name: TOOL_UNINSTALL_WHITELISTED_UWP.into(),
        arguments: json!({ "package_family_name": whitelisted_pfn }),
    };
    assert!(matches!(
        gate.evaluate_write_call(&ok_uwp),
        PolicyDecision::Allowed(_)
    ));
}

// ==================== 5. ActionPlan 过期、防重放、子集审批与 TOCTOU 测试 ====================

#[test]
fn plan_store_expiry_and_replay_protection() {
    let gate = PolicyGate::new();
    let mut store = PlanStore::new();
    let now = 1_700_000_000_000u64;

    let calls = vec![
        ModelToolCall {
            id: "1".into(),
            name: TOOL_TRIM_MEMORY.into(),
            arguments: json!({}),
        },
        ModelToolCall {
            id: "2".into(),
            name: TOOL_APPLY_DEBLOAT_RULES.into(),
            arguments: json!({ "rule_ids": ["ads.lockscreen_tips"] }),
        },
    ];

    // 1. 过期校验（> 120s 拒绝）
    let expired_plan = store.issue_plan(&calls, &gate, None, now);
    assert_eq!(
        expired_plan.expires_at_ms - expired_plan.created_at_ms,
        DEFAULT_PLAN_TTL_SECS * 1000
    );
    let step_ids: Vec<String> = expired_plan
        .steps
        .iter()
        .map(|s| s.step_id.clone())
        .collect();
    let err = store
        .approve_plan(
            &expired_plan.plan_id,
            &step_ids,
            None,
            now + DEFAULT_PLAN_TTL_SECS * 1000 + 1,
        )
        .unwrap_err();
    assert!(matches!(err, AiError::PlanExpired));

    // 2. 子集审批 + 防重放（第二次审批必须返回 PlanAlreadyConsumed）
    let valid_plan = store.issue_plan(&calls, &gate, None, now);
    assert_eq!(valid_plan.steps.len(), 2);
    let only_first = vec![valid_plan.steps[0].step_id.clone()];
    let batch = store
        .approve_plan(&valid_plan.plan_id, &only_first, None, now + 5_000)
        .unwrap();
    assert_eq!(batch.approved_steps.len(), 1);
    assert_eq!(batch.approved_steps[0].tool_name, TOOL_TRIM_MEMORY);

    let replay_err = store
        .approve_plan(&valid_plan.plan_id, &only_first, None, now + 6_000)
        .unwrap_err();
    assert!(matches!(replay_err, AiError::PlanAlreadyConsumed));
}

#[test]
fn plan_store_toctou_rejects_pid_drift_and_start_time_change() {
    let gate = PolicyGate::new();
    let now = 1_700_000_000_000u64;

    let kill_call = vec![ModelToolCall {
        id: "k1".into(),
        name: TOOL_KILL_PROCESS.into(),
        arguments: json!({ "pid": 8888, "expected_name": "chrome.exe" }),
    }];

    // 场景 A：PID 被不同进程名复用（chrome.exe -> notepad.exe）
    {
        let mut store = PlanStore::new();
        let inspector = MockProcessInspector::new(vec![ProcessIdentity {
            pid: 8888,
            name: "chrome.exe".into(),
            start_time: 1000,
        }]);
        let plan = store.issue_plan(&kill_call, &gate, Some(&inspector), now);
        assert_eq!(plan.steps.len(), 1);

        // 审批前发生 PID 漂移
        inspector.set(ProcessIdentity {
            pid: 8888,
            name: "notepad.exe".into(),
            start_time: 2000,
        });
        let ids = vec![plan.steps[0].step_id.clone()];
        let batch = store
            .approve_plan(&plan.plan_id, &ids, Some(&inspector), now + 1000)
            .unwrap();
        assert!(batch.approved_steps.is_empty());
        assert_eq!(batch.skipped_toctou.len(), 1);
    }

    // 场景 B：同名进程重启导致 start_time 漂移（防同名 PID 复用）
    {
        let mut store = PlanStore::new();
        let inspector = MockProcessInspector::new(vec![ProcessIdentity {
            pid: 8888,
            name: "chrome.exe".into(),
            start_time: 1000,
        }]);
        let plan = store.issue_plan(&kill_call, &gate, Some(&inspector), now);
        inspector.set(ProcessIdentity {
            pid: 8888,
            name: "chrome.exe".into(),
            start_time: 9999,
        });
        let ids = vec![plan.steps[0].step_id.clone()];
        let batch = store
            .approve_plan(&plan.plan_id, &ids, Some(&inspector), now + 1000)
            .unwrap();
        assert!(batch.approved_steps.is_empty());
        assert_eq!(batch.skipped_toctou.len(), 1);
    }

    // 场景 C：进程已退出
    {
        let mut store = PlanStore::new();
        let inspector = MockProcessInspector::new(vec![ProcessIdentity {
            pid: 8888,
            name: "chrome.exe".into(),
            start_time: 1000,
        }]);
        let plan = store.issue_plan(&kill_call, &gate, Some(&inspector), now);
        inspector.remove(8888);
        let ids = vec![plan.steps[0].step_id.clone()];
        let batch = store
            .approve_plan(&plan.plan_id, &ids, Some(&inspector), now + 1000)
            .unwrap();
        assert!(batch.approved_steps.is_empty());
        assert_eq!(batch.skipped_toctou.len(), 1);
    }

    // 场景 D：pid + expected_name + start_time 完全一致时放行
    {
        let mut store = PlanStore::new();
        let inspector = MockProcessInspector::new(vec![ProcessIdentity {
            pid: 8888,
            name: "chrome.exe".into(),
            start_time: 1000,
        }]);
        let plan = store.issue_plan(&kill_call, &gate, Some(&inspector), now);
        let ids = vec![plan.steps[0].step_id.clone()];
        let batch = store
            .approve_plan(&plan.plan_id, &ids, Some(&inspector), now + 1000)
            .unwrap();
        assert_eq!(batch.approved_steps.len(), 1);
        assert!(batch.skipped_toctou.is_empty());
    }
}

// ==================== 6. 本地 Mock Server 端到端测试 ====================

#[tokio::test]
async fn mock_server_fetch_models_and_test_connection_degradation() {
    let base_url = spawn_mock_server(vec![
        // 1. fetch_models 成功
        (
            200,
            json!({ "data": [{ "id": "qwen2.5:14b" }, { "id": "llama3.1:8b" }] }).to_string(),
        ),
        // 2. test_connection 返回 Tool Calling -> 支持受控执行
        (
            200,
            json!({
                "choices": [{
                    "finish_reason": "tool_calls",
                    "message": {
                        "role": "assistant",
                        "content": null,
                        "tool_calls": [{
                            "id": "probe_1",
                            "type": "function",
                            "function": { "name": "get_system_snapshot", "arguments": "{}" }
                        }]
                    }
                }]
            })
            .to_string(),
        ),
        // 3. test_connection 仅返回纯文本 -> 标记降级只读
        (
            200,
            json!({
                "choices": [{
                    "finish_reason": "stop",
                    "message": { "role": "assistant", "content": "pong" }
                }]
            })
            .to_string(),
        ),
        // 4. test_connection 401 鉴权失败
        (
            401,
            json!({ "error": { "message": "Invalid API key" } }).to_string(),
        ),
    ])
    .await;

    let client = AiClient::new(5).unwrap();
    let mut profile =
        AiProfile::from_preset("mock", "Mock Local", ProviderKind::Ollama, "qwen2.5:14b");
    profile.base_url = base_url;

    let models = client.fetch_models(&profile, None, None).await.unwrap();
    assert_eq!(models, vec!["llama3.1:8b", "qwen2.5:14b"]);

    let res_tools = client.test_connection(&profile, None, None).await;
    assert!(res_tools.ok);
    assert!(res_tools.supports_tool_calling);
    assert!(!res_tools.degraded_read_only);

    let res_text_only = client.test_connection(&profile, None, None).await;
    assert!(res_text_only.ok);
    assert!(!res_text_only.supports_tool_calling);
    assert!(res_text_only.degraded_read_only);

    let res_401 = client.test_connection(&profile, None, None).await;
    assert!(!res_401.ok);
    assert_eq!(res_401.status_code, Some(401));
}

#[tokio::test]
async fn end_to_end_planning_turn_l0_then_filtered_plan() {
    let base_url = spawn_mock_server(vec![
        // 第 1 轮：模型调用 L0 探针 get_system_snapshot
        (
            200,
            json!({
                "choices": [{
                    "finish_reason": "tool_calls",
                    "message": {
                        "role": "assistant",
                        "content": "",
                        "tool_calls": [{
                            "id": "call_l0",
                            "type": "function",
                            "function": { "name": "get_system_snapshot", "arguments": "{}" }
                        }]
                    }
                }]
            })
            .to_string(),
        ),
        // 第 2 轮：模型同时提议 1 个合法写操作 + 1 个 L3 核心进程终止（应被门禁静默剥离并提示）
        (
            200,
            json!({
                "choices": [{
                    "finish_reason": "tool_calls",
                    "message": {
                        "role": "assistant",
                        "content": "已排查完成，建议释放内存并处理异常进程。",
                        "tool_calls": [
                            {
                                "id": "call_w1",
                                "type": "function",
                                "function": { "name": "trim_memory", "arguments": "{}" }
                            },
                            {
                                "id": "call_l3",
                                "type": "function",
                                "function": {
                                    "name": "kill_process",
                                    "arguments": "{\"pid\":500,\"expected_name\":\"lsass.exe\"}"
                                }
                            }
                        ]
                    }
                }]
            })
            .to_string(),
        ),
    ])
    .await;

    let client = AiClient::new(5).unwrap();
    let mut profile =
        AiProfile::from_preset("mock", "Mock Local", ProviderKind::Ollama, "qwen2.5:14b");
    profile.base_url = base_url;

    let redactor = Redactor::default();
    let gate = PolicyGate::new();
    let l0_exec = MockL0Executor;
    let mut store = PlanStore::new();

    let outcome = run_planning_turn(
        &client,
        &profile,
        None,
        "电脑很卡，帮我查一下并优化",
        false,
        &redactor,
        &gate,
        &l0_exec,
        None,
        &mut store,
        None,
    )
    .await
    .unwrap();

    assert_eq!(outcome.l0_calls_used, 1);
    let plan = outcome.plan.expect("should issue an ActionPlan");
    assert_eq!(plan.steps.len(), 1);
    assert_eq!(plan.steps[0].tool_name, TOOL_TRIM_MEMORY);
    assert_eq!(plan.blocked_notices.len(), 1);
    assert_eq!(
        plan.blocked_notices[0].reason_code,
        PolicyBlockCode::CoreSystemProcess
    );
}
