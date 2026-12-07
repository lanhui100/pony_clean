use super::*;

// ===================== 操作日志 =====================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CleanLogEntry {
    pub timestamp: String,
    pub total_files: u64,
    pub total_bytes: u64,
    pub success: u64,
    pub failed: u64,
    pub errors: Vec<String>,
    pub by_category: HashMap<String, CategorySummary>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CategorySummary {
    pub files: u64,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct CleanLogSummary {
    pub entries: Vec<CleanLogEntry>,
}

pub(super) const CLEAN_LOG_FILE: &str = "clean_log.jsonl";
pub(super) const MAX_LOG_BYTES: u64 = 1_048_576;
pub(super) const MAX_LOG_BACKUPS: u32 = 5;
pub(super) static LOG_LOCK: Mutex<()> = Mutex::new(());

pub fn timestamp_now() -> String {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = dur.as_secs();

    // 正确 UTC 日期计算（不含 chrono 依赖）
    let days = secs / 86400;
    let time_secs = secs % 86400;
    let h = time_secs / 3600;
    let m = (time_secs % 3600) / 60;
    let s = time_secs % 60;

    // 从 1970-01-01 起算天数 → 年月日
    let mut y = 1970i64;
    let mut remaining = days as i64;
    loop {
        let days_in_year = if is_leap(y) { 366 } else { 365 };
        if remaining < days_in_year {
            break;
        }
        remaining -= days_in_year;
        y += 1;
    }
    let month_days = if is_leap(y) {
        &LEAP_MONTH_DAYS[..]
    } else {
        &NORM_MONTH_DAYS[..]
    };
    let mut mo = 1u32;
    for md in month_days {
        if remaining < *md as i64 {
            break;
        }
        remaining -= *md as i64;
        mo += 1;
    }
    format!(
        "{y:04}-{mo:02}-{d:02}T{h:02}:{m:02}:{s:02}Z",
        d = remaining as u32 + 1
    )
}

pub(super) const NORM_MONTH_DAYS: [u64; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
pub(super) const LEAP_MONTH_DAYS: [u64; 12] = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

pub(super) fn is_leap(y: i64) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

/// 追加清理日志到 JSONL 文件
///
/// TODO: add DPAPI encryption - currently plaintext.
pub fn append_clean_log(entry: &CleanLogEntry) -> Result<(), String> {
    append_clean_log_at(entry, &data_dir())
}

pub(super) fn append_clean_log_at(entry: &CleanLogEntry, dir: &Path) -> Result<(), String> {
    let _lock = LOG_LOCK.lock().map_err(|e| format!("log lock: {e}"))?;
    fs::create_dir_all(dir).map_err(|e| format!("log dir: {e}"))?;
    let path = dir.join(CLEAN_LOG_FILE);
    rotate_if_needed(&path);
    let json = serde_json::to_string(entry).map_err(|e| format!("serialize log: {e}"))?;
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| format!("open log: {e}"))?;
    use std::io::Write;
    writeln!(file, "{json}").map_err(|e| format!("write log: {e}"))?;
    Ok(())
}

pub(super) fn rotate_if_needed(path: &Path) {
    let size = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size <= MAX_LOG_BYTES {
        return;
    }
    for i in (1..MAX_LOG_BACKUPS).rev() {
        let old = path.with_extension(format!("{i}.jsonl"));
        let new = path.with_extension(format!("{}.jsonl", i + 1));
        if old.exists() {
            let _ = fs::rename(&old, &new);
        }
    }
    let first = path.with_extension("1.jsonl");
    let _ = fs::rename(path, &first);
}

pub fn get_clean_logs(limit: usize) -> Result<CleanLogSummary, String> {
    get_clean_logs_at(limit, &data_dir())
}

pub(super) fn get_clean_logs_at(limit: usize, dir: &Path) -> Result<CleanLogSummary, String> {
    let path = dir.join(CLEAN_LOG_FILE);
    let entries = if path.exists() {
        let content = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        content
            .lines()
            .rev()
            .take(limit)
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    } else {
        vec![]
    };
    Ok(CleanLogSummary { entries })
}
