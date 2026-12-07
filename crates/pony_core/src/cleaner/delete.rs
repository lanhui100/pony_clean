use super::*;

/// 检测文件是否被进程占用（请求 DELETE 访问权限探测，TASK-023）
///
/// 被其他进程以不允许删除共享的方式打开 → true。
/// 仅在 Windows 生效；非 Windows 恒 false。
#[cfg(windows)]
pub fn is_file_busy(path: &Path) -> bool {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::{
        CloseHandle, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION, GetLastError,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, DELETE, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_MODE, OPEN_EXISTING,
    };

    let wide: Vec<u16> = OsStr::new(path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // 请求 DELETE 访问：任何已打开句柄未共享删除 → 打开失败（共享/锁冲突 = 占用）
    let handle = unsafe {
        CreateFileW(
            windows::core::PCWSTR(wide.as_ptr()),
            DELETE.0,
            FILE_SHARE_MODE(0),
            None,
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
    };
    match handle {
        Ok(h) => {
            unsafe {
                let _ = CloseHandle(h);
            }
            false
        }
        Err(_) => {
            let err = unsafe { GetLastError() };
            err == ERROR_SHARING_VIOLATION || err == ERROR_LOCK_VIOLATION
        }
    }
}

#[cfg(not(windows))]
pub fn is_file_busy(_path: &Path) -> bool {
    false
}

/// 删除文件（阻塞调用，使用 spawn_blocking 执行）
///
/// 降级策略：
/// 1. DeleteFileW — 立即删除
/// 2. MoveFileExW + MOVEFILE_DELAY_UNTIL_REBOOT — 被占用时降级
/// 3. 跳过
pub fn delete_files(paths: &[PathBuf]) -> DeleteResult {
    delete_files_with_progress(paths, None)
}

/// 删除文件并推送进度（供 Tauri 命令层使用）
pub fn delete_files_with_progress(
    paths: &[PathBuf],
    progress_tx: Option<mpsc::Sender<DeleteProgress>>,
) -> DeleteResult {
    // TASK-028：校验目标集使用与扫描一致的 filtered targets（内置 + 用户自定义，
    // 受 disabled_target_ids / per_target_config 过滤），否则自定义 target 扫出的
    // 文件会在删除时因不在内置目标集而被拒绝。
    let targets = get_filtered_targets(&load_config());
    delete_files_with_targets(paths, &targets, progress_tx)
}

/// 按给定目标集删除文件（内部实现：公开入口传入 filtered targets，测试传入 fixture）
pub(super) fn delete_files_with_targets(
    paths: &[PathBuf],
    targets: &[ScanTarget],
    progress_tx: Option<mpsc::Sender<DeleteProgress>>,
) -> DeleteResult {
    let mut result = DeleteResult::default();
    let total = paths.len() as u64;
    let mut done = 0u64;

    // TASK-025: 目标需停服务的（如 wu_datastore → wuauserv），先停止，删除后恢复
    let service_targets: Vec<(String, String)> = targets
        .iter()
        .filter_map(|t| {
            t.requires_service_stop
                .as_ref()
                .map(|s| (s.clone(), t.path.clone()))
        })
        .collect();
    let mut stopped: Vec<String> = Vec::new();
    let mut stop_failed: Vec<String> = Vec::new();
    for (service, _) in &service_targets {
        if stopped.contains(service) || stop_failed.contains(service) {
            continue;
        }
        match stop_service(service) {
            Ok(_) => stopped.push(service.clone()),
            Err(e) => {
                stop_failed.push(service.clone());
                result.errors.push(format!("无法停止服务 {service}: {e}"));
            }
        }
    }

    for path in paths {
        // 规范化路径防止 .. 遍历和正斜杠绕过
        let safe_path = match std::fs::canonicalize(path) {
            Ok(p) => p,
            Err(e) => {
                result.failed += 1;
                done += 1;
                result
                    .errors
                    .push(format!("Cannot resolve path {}: {e}", path.display()));
                send_progress(&progress_tx, done, total, path);
                continue;
            }
        };

        // 后端强制执行安全验证
        if is_path_protected(&safe_path) {
            result.failed += 1;
            done += 1;
            result
                .errors
                .push(format!("Protected path: {}", safe_path.display()));
            send_progress(&progress_tx, done, total, path);
            continue;
        }
        if !is_path_allowed(&safe_path, targets) {
            result.failed += 1;
            done += 1;
            result
                .errors
                .push(format!("Path not in scan scope: {}", safe_path.display()));
            send_progress(&progress_tx, done, total, path);
            continue;
        }

        // 服务停止失败时，属于该服务的 target 路径跳过删除（避免损坏数据）
        let safe_str = safe_path.to_string_lossy().to_lowercase();
        let blocked = service_targets.iter().any(|(s, p)| {
            stop_failed.contains(s) && safe_str.starts_with(&expand_env(p).to_lowercase())
        });
        if blocked {
            result.failed += 1;
            done += 1;
            result
                .errors
                .push(format!("服务无法停止，跳过删除: {}", safe_path.display()));
            send_progress(&progress_tx, done, total, path);
            continue;
        }

        if safe_path.is_dir() {
            // 聚合模式的 CleanItem 指向整目录（npm/pip/cargo/gradle 缓存等），
            // 整体移除；这些目录不在 PROTECTED_PREFIXES，上方校验已对目录本身生效
            match std::fs::remove_dir_all(&safe_path) {
                Ok(()) => result.success += 1,
                Err(e) => {
                    result.failed += 1;
                    result.errors.push(format!("{e}"));
                }
            }
        } else {
            match std::fs::remove_file(&safe_path) {
                Ok(()) => result.success += 1,
                Err(e) => {
                    // 占用检测：被占用则注明原因（仍走延迟删除通道）
                    let busy = cfg!(windows) && is_file_busy(&safe_path);
                    let delayed = if cfg!(windows) {
                        delete_file_delayed_windows(&safe_path)
                    } else {
                        Err(format!("{e}"))
                    };
                    match delayed {
                        Ok(()) => result.success += 1,
                        Err(msg) => {
                            result.failed += 1;
                            if busy {
                                result
                                    .errors
                                    .push(format!("文件被进程占用，延迟删除失败: {msg}"));
                            } else {
                                result.errors.push(msg);
                            }
                        }
                    }
                }
            }
        }
        done += 1;
        if done.is_multiple_of(10) || done == total {
            send_progress(&progress_tx, done, total, path);
        }
    }

    // 恢复服务（后进先出）
    for service in stopped.iter().rev() {
        if let Err(e) = start_service(service) {
            result
                .errors
                .push(format!("删除后无法恢复服务 {service}: {e}"));
        }
    }

    result
}

pub(super) fn send_progress(
    tx: &Option<mpsc::Sender<DeleteProgress>>,
    done: u64,
    total: u64,
    current: &Path,
) {
    if let Some(tx) = tx {
        let _ = tx.send(DeleteProgress {
            done,
            total,
            current: current.to_string_lossy().to_string(),
        });
    }
}

/// 停止 Windows 服务，返回服务原本是否在运行（TASK-025）
#[cfg(windows)]
pub(super) fn stop_service(name: &str) -> Result<bool, String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::time::Duration;
    use windows::Win32::Foundation::{ERROR_SERVICE_NOT_ACTIVE, GetLastError};
    use windows::Win32::Security::SC_HANDLE;
    use windows::Win32::System::Services::*;
    use windows::core::PCWSTR;

    let wide: Vec<u16> = OsStr::new(name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    // 句柄守卫：作用域结束时关闭
    struct Handle(SC_HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseServiceHandle(self.0);
            }
        }
    }

    let scm = unsafe { OpenSCManagerW(None, None, SC_MANAGER_CONNECT) }
        .map_err(|e| format!("OpenSCManagerW failed: {e}"))?;
    let _scm = Handle(scm);

    let svc = unsafe {
        OpenServiceW(
            scm,
            PCWSTR(wide.as_ptr()),
            SERVICE_STOP | SERVICE_QUERY_STATUS | SERVICE_START,
        )
    }
    .map_err(|e| format!("OpenServiceW({name}) failed（可能需要管理员权限）: {e}"))?;
    let _svc = Handle(svc);

    let mut status = SERVICE_STATUS::default();
    unsafe { QueryServiceStatus(svc, &mut status) }
        .map_err(|e| format!("QueryServiceStatus failed: {e}"))?;
    if status.dwCurrentState == SERVICE_STOPPED {
        return Ok(false);
    }

    if let Err(e) = unsafe { ControlService(svc, SERVICE_CONTROL_STOP, &mut status) } {
        let err = unsafe { GetLastError() };
        if err == ERROR_SERVICE_NOT_ACTIVE {
            return Ok(false);
        }
        return Err(format!("ControlService({name}) 停止失败: {e}"));
    }

    // 等待服务停止（最多 30s）
    for _ in 0..300 {
        let mut st = SERVICE_STATUS::default();
        if unsafe { QueryServiceStatus(svc, &mut st) }.is_ok()
            && st.dwCurrentState == SERVICE_STOPPED
        {
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("等待服务 {name} 停止超时"))
}

/// 启动 Windows 服务（已运行视为成功）
#[cfg(windows)]
pub(super) fn start_service(name: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::{ERROR_SERVICE_ALREADY_RUNNING, GetLastError};
    use windows::Win32::Security::SC_HANDLE;
    use windows::Win32::System::Services::*;
    use windows::core::PCWSTR;

    let wide: Vec<u16> = OsStr::new(name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    struct Handle(SC_HANDLE);
    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseServiceHandle(self.0);
            }
        }
    }

    let scm = unsafe { OpenSCManagerW(None, None, SC_MANAGER_CONNECT) }
        .map_err(|e| format!("OpenSCManagerW failed: {e}"))?;
    let _scm = Handle(scm);

    let svc = unsafe { OpenServiceW(scm, PCWSTR(wide.as_ptr()), SERVICE_START) }
        .map_err(|e| format!("OpenServiceW({name}) 失败: {e}"))?;
    let _svc = Handle(svc);

    if let Err(e) = unsafe { StartServiceW(svc, None) } {
        let err = unsafe { GetLastError() };
        if err == ERROR_SERVICE_ALREADY_RUNNING {
            return Ok(());
        }
        return Err(format!("StartServiceW({name}) 失败: {e}"));
    }
    Ok(())
}

#[cfg(not(windows))]
pub(super) fn stop_service(_name: &str) -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(windows))]
pub(super) fn start_service(_name: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
pub(super) fn delete_file_delayed_windows(path: &Path) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::GetLastError;
    use windows::Win32::Storage::FileSystem::MOVEFILE_DELAY_UNTIL_REBOOT;
    use windows::Win32::Storage::FileSystem::MoveFileExW;

    // 拒绝含空字节的路径（防止 API 截断）
    let path_str = path.to_string_lossy();
    if path_str.contains('\0') {
        return Err(format!("Path contains null byte: {}", path.display()));
    }

    let wide: Vec<u16> = OsStr::new(path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let result = unsafe {
        MoveFileExW(
            windows::core::PCWSTR(wide.as_ptr()),
            None,
            MOVEFILE_DELAY_UNTIL_REBOOT,
        )
    };
    if result.is_ok() {
        Ok(())
    } else {
        let err_code = unsafe { GetLastError() };
        Err(format!(
            "MoveFileExW failed for {} (error: {err_code:?})",
            path.display()
        ))
    }
}

/// 清空回收站（需在 COM 初始化的线程上调用）
///
/// 逐盘清空策略（修复全局调用 E_UNEXPECTED 全盘连坐问题）：
/// 1. 枚举本地驱动器，逐盘 `SHQueryRecycleBinW` 查询项目数，空盘直接跳过；
/// 2. 非空盘逐个 `SHEmptyRecycleBinW(root)`，单盘失败不影响其他盘；
/// 3. 存在失败盘时报错，信息指明具体盘符与 HRESULT，并按错误类型给出针对性提示。
pub fn empty_recycle_bin() -> Result<(), String> {
    #[cfg(not(windows))]
    return Err("Recycle bin is only supported on Windows".into());

    #[cfg(windows)]
    {
        use std::mem::size_of;
        use windows::Win32::Foundation::{S_FALSE, S_OK};
        use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDriveStringsW};
        use windows::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
        };
        use windows::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE};
        use windows::Win32::UI::Shell::{
            SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHEmptyRecycleBinW, SHQUERYRBINFO,
            SHQueryRecycleBinW,
        };
        use windows::core::PCWSTR;

        /// UTF-16 编码并以 NUL 结尾（Win32 宽字符 API 要求）
        fn to_wide(s: &str) -> Vec<u16> {
            s.encode_utf16().chain(std::iter::once(0)).collect()
        }

        unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);

            // 检查 COM 初始化是否成功（S_OK=成功, S_FALSE=已初始化）
            if hr != S_OK && hr != S_FALSE {
                return Err(format!("COM init failed with unexpected HRESULT: {hr:?}"));
            }
            // 仅当本线程本次初始化成功（S_OK）时才需要平衡引用计数
            let com_initialized_here = hr == S_OK;

            // ── 1. 枚举本地驱动器根路径（"C:\" 形式，固定盘 + 可移动盘）──
            let mut roots: Vec<String> = Vec::new();
            let mut buf = [0u16; 512];
            let len = GetLogicalDriveStringsW(Some(&mut buf)) as usize;
            if len > 0 && len <= buf.len() {
                let mut start = 0usize;
                while start < len && buf[start] != 0 {
                    let Some(end) = buf[start..len]
                        .iter()
                        .position(|&c| c == 0)
                        .map(|p| start + p)
                    else {
                        break;
                    };
                    let drive = String::from_utf16_lossy(&buf[start..end]);
                    if matches!(
                        GetDriveTypeW(PCWSTR(to_wide(&drive).as_ptr())),
                        DRIVE_FIXED | DRIVE_REMOVABLE
                    ) {
                        roots.push(drive);
                    }
                    start = end + 1;
                }
            }

            // ── 2. 逐盘查询非空后清空（空盘短路，规避空态下的 API 怪异行为）──
            let mut failures: Vec<(String, String)> = Vec::new(); // (盘符描述, HRESULT 十六进制)
            for root in &roots {
                let mut info = SHQUERYRBINFO {
                    // cbSize 必须先于调用赋值（SHQueryRecycleBinW 的契约）
                    cbSize: size_of::<SHQUERYRBINFO>() as u32,
                    ..Default::default()
                };
                let root_wide = to_wide(root);
                let query = SHQueryRecycleBinW(PCWSTR(root_wide.as_ptr()), &mut info);

                // 查询失败的盘（无回收站/卷未就绪）跳过，不视为错误
                let num_items = match query {
                    Ok(()) => info.i64NumItems,
                    Err(_) => continue,
                };
                if num_items <= 0 {
                    continue;
                }

                let result = SHEmptyRecycleBinW(
                    None,
                    PCWSTR(root_wide.as_ptr()),
                    SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI,
                );
                if let Err(e) = result {
                    let drive_letter = root.chars().next().unwrap_or('?').to_ascii_uppercase();
                    let hex = format!("0x{:08X}", e.code().0);
                    failures.push((format!("{drive_letter} 盘 ({hex}: {})", e.message()), hex));
                }
            }

            if com_initialized_here {
                CoUninitialize();
            }

            if failures.is_empty() {
                Ok(())
            } else {
                let codes: Vec<&str> = failures.iter().map(|(_, hex)| hex.as_str()).collect();
                let hint = if codes.contains(&"0x80070005") {
                    "回收站中有文件正被其他程序占用（如云盘、杀毒软件或正在运行的应用），或当前权限不足，请关闭占用程序后重试"
                } else if codes.contains(&"0x8000FFFF") {
                    "该盘回收站元数据可能已损坏：可在资源管理器中右键「回收站」→「清空」验证，或重启系统后重试"
                } else {
                    "请稍后重试或检查对应磁盘的回收站目录"
                };
                let detail = failures
                    .iter()
                    .map(|(desc, _)| desc.as_str())
                    .collect::<Vec<_>>()
                    .join("；");
                Err(format!("清空回收站失败：{detail}。{hint}"))
            }
        }
    }
}

#[cfg(not(windows))]
fn delete_file_delayed_windows(_path: &Path) -> Result<(), String> {
    Err("delayed delete is only supported on Windows".to_string())
}
