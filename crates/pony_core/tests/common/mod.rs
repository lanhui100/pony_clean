use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// 全局进程环境变量互斥锁：防止多线程并行执行集成测试时 `std::env::set_var` 产生竞态。
static ENV_LOCK: Mutex<()> = Mutex::new(());

const MANAGED_ENV_VARS: &[&str] = &[
    "SystemRoot",
    "TEMP",
    "LOCALAPPDATA",
    "APPDATA",
    "USERPROFILE",
    "ALLUSERSPROFILE",
    "PUBLIC",
];

/// 测试环境模拟：创建 Windows 目录结构并在生命周期内串行隔离环境变量
pub struct TestEnv {
    pub root: PathBuf,
    saved_env: RefCell<Option<Vec<(&'static str, Option<String>)>>>,
    _tmp: tempfile::TempDir,
    _env_guard: MutexGuard<'static, ()>,
}

impl TestEnv {
    pub fn new() -> Self {
        let env_guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = tempfile::tempdir().expect("tempdir");
        let root = tmp.path().to_path_buf();
        Self {
            root,
            saved_env: RefCell::new(None),
            _tmp: tmp,
            _env_guard: env_guard,
        }
    }

    pub fn create_windows_tree(&self) {
        let r = &self.root;
        // 系统路径
        create_dirs(&r.join("Windows\\System32\\LogFiles"));
        create_dirs(&r.join("Windows\\System32\\sru"));
        create_dirs(&r.join("Windows\\System32\\oobe\\info"));
        create_dirs(&r.join("Windows\\System32\\NtmsData"));
        create_dirs(&r.join("Windows\\System32\\Macromed\\Flash"));
        create_dirs(&r.join("Windows\\System32\\spool\\SERVERS"));
        create_dirs(&r.join("Windows\\System32\\MsDtc\\Trace"));
        create_dirs(&r.join("Windows\\Logs"));
        create_dirs(&r.join("Windows\\Temp"));
        create_dirs(&r.join("Windows\\Prefetch"));
        create_dirs(&r.join("Windows\\Downloaded Program Files"));
        create_dirs(&r.join("Windows\\SoftwareDistribution\\Download"));
        create_dirs(&r.join("Windows\\SoftwareDistribution\\DataStore"));
        // 用户路径
        let user = r.join("Users\\TestUser");
        create_dirs(&user.join("AppData\\Local\\Temp"));
        create_dirs(&user.join("AppData\\Local\\Microsoft\\Windows\\WER"));
        create_dirs(&user.join("AppData\\Local\\Microsoft\\Windows\\INetCache\\IE"));
        create_dirs(&user.join("AppData\\Local\\Microsoft\\Windows\\AppCache"));
        create_dirs(&user.join("AppData\\Local\\Microsoft\\Windows\\Caches"));
        create_dirs(&user.join("AppData\\Local\\CrashDumps"));
        create_dirs(&user.join("AppData\\Local\\Microsoft\\Media Player"));
        create_dirs(&user.join("AppData\\Local\\Google\\Chrome\\User Data\\Default\\Cache"));
        create_dirs(&user.join("AppData\\Local\\Microsoft\\Edge\\User Data\\Default\\Cache"));
        create_dirs(&user.join(
            "AppData\\Roaming\\Mozilla\\Firefox\\Profiles\\abcd.default-release\\cache2\\entries",
        ));
        create_dirs(&user.join("Downloads"));
        // UWP 包
        for i in 0..3 {
            create_dirs(&r.join(format!(
                "Users\\TestUser\\AppData\\Local\\Packages\\Pkg{i}\\AC\\Temp"
            )));
        }
        // 系统级
        create_dirs(&r.join("ProgramData\\Microsoft\\Windows\\WER"));
        create_dirs(&r.join("$Recycle.Bin"));
    }

    pub fn apply_env(&self) {
        let mut slot = self.saved_env.borrow_mut();
        if slot.is_none() {
            let snapshot = MANAGED_ENV_VARS
                .iter()
                .map(|&k| (k, std::env::var(k).ok()))
                .collect();
            *slot = Some(snapshot);
        }

        let r = &self.root;
        // set_var 在 Rust 2024 中为 unsafe；已由 ENV_LOCK 串行保护并在 Drop 时恢复原值
        unsafe {
            std::env::set_var("SystemRoot", r.join("Windows").to_str().unwrap());
            std::env::set_var(
                "TEMP",
                r.join("Users\\TestUser\\AppData\\Local\\Temp")
                    .to_str()
                    .unwrap(),
            );
            std::env::set_var(
                "LOCALAPPDATA",
                r.join("Users\\TestUser\\AppData\\Local").to_str().unwrap(),
            );
            std::env::set_var(
                "APPDATA",
                r.join("Users\\TestUser\\AppData\\Roaming")
                    .to_str()
                    .unwrap(),
            );
            std::env::set_var("USERPROFILE", r.join("Users\\TestUser").to_str().unwrap());
            std::env::set_var("ALLUSERSPROFILE", r.join("ProgramData").to_str().unwrap());
            std::env::set_var("PUBLIC", r.join("Users\\Public").to_str().unwrap());
        }
    }
}

impl Drop for TestEnv {
    fn drop(&mut self) {
        if let Some(snapshot) = self.saved_env.get_mut().take() {
            // 仍在持有 _env_guard 期间恢复环境变量，随后再清理 _tmp 与释放锁
            unsafe {
                for (k, v) in snapshot {
                    match v {
                        Some(val) => std::env::set_var(k, val),
                        None => std::env::remove_var(k),
                    }
                }
            }
        }
    }
}

fn create_dirs(p: &Path) {
    std::fs::create_dir_all(p).unwrap();
}
