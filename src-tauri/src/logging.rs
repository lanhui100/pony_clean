//! 本地 Debug 日志落盘、大小轮转与 AI 审计 JSONL 记录模块。
//!
//! 统一日志目录为 `%LOCALAPPDATA%\PonyClean\logs\`（由 `pony_core::cleaner::config_dir().join("logs")`
//! 解析）：
//! - `app.log`（5 MB 自动轮转，保留 `app.log` / `app.1.log` / `app.2.log`）：
//!   承接全局 `tracing` 日志以及前端转发、窗口/DWM 初始化、提权和 AI 关键节点日志；
//! - `ai_audit.jsonl`（5 MB 自动轮转，保留 `ai_audit.jsonl` / `ai_audit.1.jsonl` / `ai_audit.2.jsonl`）：
//!   记录每次 AI 连通性探测、规划、审批执行、拒绝与撤销的结构化审计事件（严禁写入明文 API Key）。

use serde_json::{Map, Value};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tracing_subscriber::fmt::MakeWriter;

const MAX_LOG_FILE_BYTES: u64 = 5 * 1024 * 1024;
const MAX_BACKUP_FILES: usize = 2;
const APP_LOG_FILE_NAME: &str = "app.log";
const AI_AUDIT_FILE_NAME: &str = "ai_audit.jsonl";

static APP_LOG_WRITER: OnceLock<FileLogWriter> = OnceLock::new();
static AI_AUDIT_WRITER: OnceLock<FileLogWriter> = OnceLock::new();

/// 返回统一日志目录（`%LOCALAPPDATA%\PonyClean\logs\`）。
pub fn logs_dir() -> PathBuf {
    pony_core::cleaner::config_dir().join("logs")
}

/// 计算轮转备份文件路径：
/// - `app.log` + index 1 => `app.1.log`
/// - `ai_audit.jsonl` + index 2 => `ai_audit.2.jsonl`
fn backup_path(base: &Path, index: usize) -> PathBuf {
    let parent = base.parent().unwrap_or_else(|| Path::new(""));
    let stem = base
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("pony_clean");
    match base.extension().and_then(|e| e.to_str()) {
        Some(ext) if !ext.is_empty() => parent.join(format!("{stem}.{index}.{ext}")),
        _ => parent.join(format!("{stem}.{index}")),
    }
}

struct RotatingFile {
    path: PathBuf,
    max_bytes: u64,
    max_backups: usize,
    file: Option<File>,
    current_size: u64,
}

impl RotatingFile {
    fn new(path: PathBuf, max_bytes: u64, max_backups: usize) -> Self {
        let initial_size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        Self {
            path,
            max_bytes: max_bytes.max(1),
            max_backups,
            file: None,
            current_size: initial_size,
        }
    }

    fn rotate_if_needed(&mut self, incoming_len: usize) -> io::Result<()> {
        let incoming = incoming_len as u64;
        if self.current_size == 0 || self.current_size.saturating_add(incoming) <= self.max_bytes {
            return Ok(());
        }

        // Windows 下重命名/删除文件前必须先关闭句柄
        if let Some(mut f) = self.file.take() {
            let _ = f.flush();
        }

        if self.max_backups == 0 {
            let _ = fs::remove_file(&self.path);
            self.current_size = 0;
            return Ok(());
        }

        let oldest = backup_path(&self.path, self.max_backups);
        if oldest.exists() {
            let _ = fs::remove_file(&oldest);
        }

        for idx in (1..self.max_backups).rev() {
            let src = backup_path(&self.path, idx);
            let dst = backup_path(&self.path, idx + 1);
            if src.exists() {
                let _ = fs::rename(&src, &dst);
            }
        }

        if self.path.exists() {
            let first_backup = backup_path(&self.path, 1);
            let _ = fs::rename(&self.path, &first_backup);
        }

        self.current_size = 0;
        Ok(())
    }

    fn ensure_open(&mut self) -> io::Result<&mut File> {
        if self.file.is_none() {
            if let Some(parent) = self.path.parent()
                && !parent.as_os_str().is_empty()
            {
                fs::create_dir_all(parent)?;
            }
            let f = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.path)?;
            self.current_size = f.metadata().map(|m| m.len()).unwrap_or(0);
            return Ok(self.file.insert(f));
        }
        Ok(self.file.as_mut().expect("file initialized above"))
    }

    fn write_bytes(&mut self, buf: &[u8]) -> io::Result<()> {
        if buf.is_empty() {
            return Ok(());
        }
        self.rotate_if_needed(buf.len())?;
        let file = self.ensure_open()?;
        file.write_all(buf)?;
        file.flush()?;
        self.current_size = self.current_size.saturating_add(buf.len() as u64);
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(file) = self.file.as_mut() {
            file.flush()?;
        }
        Ok(())
    }
}

/// 线程安全、支持按大小自动轮转的日志写入器。
#[derive(Clone)]
pub struct FileLogWriter {
    inner: Arc<Mutex<RotatingFile>>,
    tee_stderr: bool,
}

impl FileLogWriter {
    pub fn new(path: PathBuf, max_bytes: u64, max_backups: usize, tee_stderr: bool) -> Self {
        Self {
            inner: Arc::new(Mutex::new(RotatingFile::new(path, max_bytes, max_backups))),
            tee_stderr,
        }
    }

    fn with_tee_stderr(&self, tee_stderr: bool) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            tee_stderr,
        }
    }
}

impl Write for FileLogWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.tee_stderr {
            let _ = io::stderr().write_all(buf);
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.write_bytes(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.tee_stderr {
            let _ = io::stderr().flush();
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.flush()
    }
}

impl<'a> MakeWriter<'a> for FileLogWriter {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

fn app_log_writer() -> &'static FileLogWriter {
    APP_LOG_WRITER.get_or_init(|| {
        FileLogWriter::new(
            logs_dir().join(APP_LOG_FILE_NAME),
            MAX_LOG_FILE_BYTES,
            MAX_BACKUP_FILES,
            false,
        )
    })
}

fn ai_audit_writer() -> &'static FileLogWriter {
    AI_AUDIT_WRITER.get_or_init(|| {
        FileLogWriter::new(
            logs_dir().join(AI_AUDIT_FILE_NAME),
            MAX_LOG_FILE_BYTES,
            MAX_BACKUP_FILES,
            false,
        )
    })
}

/// 将 `SystemTime` 格式化为 UTC ISO-8601 时间戳（例如 `2026-12-07T11:33:14.123Z`）。
fn format_utc_timestamp(now: SystemTime) -> String {
    let dur = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    let total_secs = dur.as_secs();
    let millis = dur.subsec_millis();

    let days = (total_secs / 86_400) as i64;
    let secs_of_day = total_secs % 86_400;
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    // Howard Hinnant's civil_from_days algorithm (UTC, proleptic Gregorian)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };

    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

fn format_utc_timestamp_now() -> String {
    format_utc_timestamp(SystemTime::now())
}

fn append_app_log_to(writer: &FileLogWriter, category: &str, level: &str, message: &str) {
    let ts = format_utc_timestamp_now();
    let level_upper = level.trim().to_ascii_uppercase();
    let level_norm = if level_upper.is_empty() {
        "INFO"
    } else {
        level_upper.as_str()
    };
    let clean_msg = message.replace('\r', "");
    let line = format!(
        "{ts} [{level_norm}] [{category}] {}\n",
        clean_msg.trim_end()
    );
    let mut handle = writer.clone();
    let _ = handle.write_all(line.as_bytes());
}

fn append_ai_audit_to(writer: &FileLogWriter, entry: &Value) {
    let enriched = match entry {
        Value::Object(map) => {
            if map.contains_key("ts") {
                entry.clone()
            } else {
                let mut next = Map::with_capacity(map.len() + 1);
                next.insert("ts".to_string(), Value::String(format_utc_timestamp_now()));
                for (k, v) in map {
                    next.insert(k.clone(), v.clone());
                }
                Value::Object(next)
            }
        }
        other => serde_json::json!({
            "ts": format_utc_timestamp_now(),
            "payload": other,
        }),
    };

    if let Ok(mut serialized) = serde_json::to_string(&enriched) {
        serialized.push('\n');
        let mut handle = writer.clone();
        let _ = handle.write_all(serialized.as_bytes());
    }
}

/// 初始化全局 `tracing` 日志订阅器并接管输出至 `%LOCALAPPDATA%\PonyClean\logs\app.log`。
///
/// 在 debug 构建下同时镜像输出至 `stderr` 便于终端排查；默认级别 `info`，可通过 `RUST_LOG` 覆盖。
pub fn init_logging() {
    let dir = logs_dir();
    let _ = fs::create_dir_all(&dir);

    let tracing_writer = app_log_writer().with_tee_stderr(cfg!(debug_assertions));
    let _ = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_writer(tracing_writer)
        .try_init();

    append_app_log(
        "logging",
        "info",
        &format!("Logger initialized at {}", dir.display()),
    );
}

/// 追加一条带 UTC ISO-8601 时间戳的诊断日志到 `logs/app.log`。
pub fn append_app_log(category: &str, level: &str, message: &str) {
    append_app_log_to(app_log_writer(), category, level, message);
}

/// 追加一条结构化 AI 审计记录到 `logs/ai_audit.jsonl`（自动补全 UTC `ts` 字段并按 5 MB 轮转）。
pub fn append_ai_audit(entry: &Value) {
    append_ai_audit_to(ai_audit_writer(), entry);
}

/// 确保日志目录存在并在 Windows 下使用资源管理器打开；返回日志目录路径。
#[tauri::command]
pub fn open_logs_dir() -> Result<String, String> {
    let dir = logs_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("创建日志目录失败: {e}"))?;

    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer.exe")
            .arg(&dir)
            .spawn()
            .map_err(|e| format!("打开日志目录失败: {e}"))?;
    }

    let path_str = dir.to_string_lossy().into_owned();
    append_app_log("logging", "info", &format!("Opened logs dir: {path_str}"));
    Ok(path_str)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    fn make_temp_dir(label: &str) -> PathBuf {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "pony_clean_logging_test_{label}_{}_{}",
            std::process::id(),
            seq
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn utc_timestamp_formats_epoch_and_known_date() {
        assert_eq!(format_utc_timestamp(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
        // 2026-12-07T11:33:14.250Z => 20794 days * 86400 + 11*3600 + 33*60 + 14 = 1796643194s
        let ts = UNIX_EPOCH + Duration::from_millis(1_796_643_194_250);
        assert_eq!(format_utc_timestamp(ts), "2026-12-07T11:33:14.250Z");
    }

    #[test]
    fn writes_app_log_into_temp_dir() {
        let dir = make_temp_dir("write");
        let log_path = dir.join("app.log");
        let writer = FileLogWriter::new(log_path.clone(), MAX_LOG_FILE_BYTES, 2, false);

        append_app_log_to(&writer, "frontend", "warn", "hello world");
        append_app_log_to(&writer, "ai", "info", "plan ready");

        let content = fs::read_to_string(&log_path).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].contains("[WARN] [frontend] hello world"));
        assert!(lines[1].contains("[INFO] [ai] plan ready"));
        assert!(lines[0].ends_with("hello world"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotates_files_when_threshold_exceeded() {
        let dir = make_temp_dir("rotate");
        let log_path = dir.join("app.log");
        // 使用 64 字节小阈值验证 app.log -> app.1.log -> app.2.log 轮转
        let mut writer = FileLogWriter::new(log_path.clone(), 64, 2, false);

        writer.write_all(&[b'A'; 40]).unwrap();
        writer.write_all(&[b'B'; 40]).unwrap();
        writer.write_all(&[b'C'; 40]).unwrap();
        writer.write_all(&[b'D'; 40]).unwrap();

        let current = fs::read_to_string(&log_path).unwrap();
        let b1 = fs::read_to_string(dir.join("app.1.log")).unwrap();
        let b2 = fs::read_to_string(dir.join("app.2.log")).unwrap();
        assert_eq!(current, "D".repeat(40));
        assert_eq!(b1, "C".repeat(40));
        assert_eq!(b2, "B".repeat(40));
        assert!(!dir.join("app.3.log").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn appends_and_rotates_ai_audit_jsonl() {
        let dir = make_temp_dir("jsonl");
        let audit_path = dir.join("ai_audit.jsonl");
        let writer = FileLogWriter::new(audit_path.clone(), 200, 2, false);

        append_ai_audit_to(
            &writer,
            &serde_json::json!({ "event": "plan_start", "profile_id": "p1" }),
        );
        append_ai_audit_to(
            &writer,
            &serde_json::json!({ "event": "plan_result", "profile_id": "p1", "steps": 2 }),
        );

        let content = fs::read_to_string(&audit_path).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 2);

        let first: Value = serde_json::from_str(lines[0]).unwrap();
        let second: Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(first["event"], "plan_start");
        assert!(first["ts"].as_str().unwrap().ends_with('Z'));
        assert_eq!(second["event"], "plan_result");
        assert_eq!(second["steps"], 2);

        // 追加更多条目触发 ai_audit.1.jsonl 轮转
        for i in 0..5 {
            append_ai_audit_to(
                &writer,
                &serde_json::json!({ "event": "step_exec", "index": i, "note": "payload_padding_for_rotation" }),
            );
        }
        assert!(dir.join("ai_audit.1.jsonl").exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
