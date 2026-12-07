use super::*;

/// 全局扫描防重入锁
pub(super) static SCAN_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

/// 启动 C盘扫描任务
///
/// 扫描已 resolve 的安全路径，通过 mpsc 推送 ScanEvent。
/// 支持防重入（使用 AtomicBool 守卫）。
/// 返回 (cmd_tx, cancel_token)。
/// 启动 C盘扫描任务
pub fn start_scan(
    tx: mpsc::Sender<ScanEvent>,
) -> Result<(mpsc::Sender<CleanCommand>, CancellationToken), String> {
    if SCAN_IN_PROGRESS.swap(true, Ordering::SeqCst) {
        return Err("Scan already in progress".into());
    }

    let (cmd_tx, cmd_rx) = mpsc::channel::<CleanCommand>();
    let cancel_token = CancellationToken::new();
    let cancel_token_clone = cancel_token.clone();

    let config = load_config();
    let targets = get_filtered_targets(&config);
    let resolved = resolve_targets(&targets);
    if resolved.is_empty() {
        SCAN_IN_PROGRESS.store(false, Ordering::SeqCst);
        return Err("No scan targets available".into());
    }

    tokio::task::spawn_blocking(move || {
        struct ScanGuard;
        impl Drop for ScanGuard {
            fn drop(&mut self) {
                SCAN_IN_PROGRESS.store(false, Ordering::SeqCst);
            }
        }
        let _guard = ScanGuard;

        let _ = tx.send(ScanEvent::Progress {
            scanned: 0,
            current: "Starting scan...".into(),
        });
        // ─── TASK-027: target 级并行扫描 ───
        // 按 resolved 顺序轮询分为 SCAN_PARALLELISM 组，每组独立线程；汇总线程转发事件并统一计数
        let mut groups: Vec<Vec<(PathBuf, usize)>> = vec![Vec::new(); SCAN_PARALLELISM];
        for (i, item) in resolved.iter().enumerate() {
            groups[i % SCAN_PARALLELISM].push(item.clone());
        }
        let groups: Vec<Vec<(PathBuf, usize)>> =
            groups.into_iter().filter(|g| !g.is_empty()).collect();

        let (agg_tx, agg_rx) = mpsc::channel::<ScanEvent>();
        let global_count = Arc::new(AtomicU64::new(0));
        let global_hit = Arc::new(AtomicBool::new(false));
        let mut handles = Vec::new();

        for group in groups {
            let agg_tx = agg_tx.clone();
            let cancel = cancel_token_clone.clone();
            let targets = targets.clone();
            let global_count = global_count.clone();
            let global_hit = global_hit.clone();
            handles.push(std::thread::spawn(move || {
                let mut batch: Vec<CleanItem> = Vec::with_capacity(BATCH_SIZE);
                let mut total_bytes = 0u64;
                let mut skipped = 0u64;
                let mut cancelled = false;
                for (target_path, target_idx) in group {
                    if cancel.is_cancelled() || global_hit.load(Ordering::Relaxed) {
                        cancelled = cancel.is_cancelled();
                        break;
                    }
                    let (b, s, errs, first_err) = scan_target_block(
                        &targets[target_idx],
                        &target_path,
                        &cancel,
                        &global_count,
                        &global_hit,
                        &mut batch,
                        &agg_tx,
                    );
                    // per-target 扫描统计（RUST_LOG=pony_core=debug 可见，用于漏扫诊断）
                    tracing::debug!(
                        target_id = %targets[target_idx].id,
                        path = %target_path.display(),
                        bytes = b,
                        items_skipped_small = s,
                        enum_errors = errs,
                        first_error = ?first_err,
                        "target scanned"
                    );
                    // 枚举受限告警：jwalk 层错误默认静默丢弃，这里可见化到前端。
                    // os error 2/3（目录消失/不存在）为良性竞态，不告警
                    if errs > 0
                        && first_err
                            .as_deref()
                            .is_none_or(|e| !e.contains("os error 2") && !e.contains("os error 3"))
                    {
                        let _ = agg_tx.send(ScanEvent::Warning(ScanWarning::EnumErrors {
                            target_id: targets[target_idx].id.clone(),
                            count: errs,
                            first_error: first_err.unwrap_or_default(),
                        }));
                    }
                    total_bytes += b;
                    skipped += s;
                }
                if !batch.is_empty() {
                    let _ = agg_tx.send(ScanEvent::ItemsFound {
                        items: batch,
                        batch_complete: true,
                    });
                }
                (total_bytes, skipped, cancelled)
            }));
        }
        drop(agg_tx);

        // 汇总：转发事件，join 全部工作线程后统一收尾
        let mut total_bytes = 0u64;
        let mut skipped_small = 0u64;
        let mut cancelled_any = false;
        let mut panicked = false;
        for ev in agg_rx {
            match ev {
                ScanEvent::ItemsFound {
                    items,
                    batch_complete,
                } => {
                    let _ = tx.send(ScanEvent::ItemsFound {
                        items,
                        batch_complete,
                    });
                }
                ScanEvent::Progress { scanned, current } => {
                    let _ = tx.send(ScanEvent::Progress { scanned, current });
                }
                ScanEvent::Warning(w) => {
                    let _ = tx.send(ScanEvent::Warning(w));
                }
                _ => {}
            }
        }
        for h in handles {
            match h.join() {
                Ok((b, s, cancelled)) => {
                    total_bytes += b;
                    skipped_small += s;
                    cancelled_any |= cancelled;
                }
                Err(_) => panicked = true,
            }
        }
        if panicked {
            let _ = tx.send(ScanEvent::Warning(ScanWarning::PermissionDenied {
                target_id: "scan".into(),
                path: "worker thread panicked".into(),
            }));
        }
        let total_items = global_count.load(Ordering::SeqCst);
        if cancelled_any {
            let _ = tx.send(ScanEvent::Cancelled);
        } else {
            if global_hit.load(Ordering::SeqCst) {
                let _ = tx.send(ScanEvent::Warning(ScanWarning::MaxItemsReached {
                    target_id: "global".into(),
                    items: MAX_SCAN_ITEMS,
                }));
            }
            let _ = tx.send(ScanEvent::Done {
                total_items,
                total_bytes,
                skipped_small,
            });
        }
    });

    let cancel_token_cmd = cancel_token.clone();
    tokio::task::spawn_blocking(move || {
        while let Ok(cmd) = cmd_rx.recv() {
            match cmd {
                CleanCommand::CancelScan => cancel_token_cmd.cancel(),
                CleanCommand::Shutdown => break,
                _ => {}
            }
        }
    });

    Ok((cmd_tx, cancel_token))
}

/// 扫描单个 target（供并行扫描 worker 线程调用，TASK-027）
///
/// 保持原串行语义：glob/mtime/单 target 上限过滤、批次推送、进度推送。
/// 全局计数经 `global_count`（AtomicU64）原子累加，超 `MAX_SCAN_ITEMS` 时置 `global_hit`。
/// 返回 (累计字节, 跳过的微效文件数)。
#[allow(clippy::too_many_arguments)]
pub(super) fn scan_target_block(
    target_def: &ScanTarget,
    target_path: &Path,
    cancel_token: &CancellationToken,
    global_count: &AtomicU64,
    global_hit: &AtomicBool,
    batch: &mut Vec<CleanItem>,
    tx: &mpsc::Sender<ScanEvent>,
) -> (u64, u64, u64, Option<String>) {
    // 聚合模式拦截（dev_cache 等整目录缓存）：只统计总体积、生成单个 CleanItem，
    // 不做 min_size/glob 过滤与 max_items_per_target 截断
    if target_def.aggregate {
        return scan_target_block_aggregate(
            target_def,
            target_path,
            cancel_token,
            global_count,
            global_hit,
            batch,
            tx,
        );
    }
    let mut total_bytes = 0u64;
    let mut skipped_small = 0u64;
    let cat_min_size = target_def.min_size;
    let glob_inc = target_def.glob_include.as_deref();
    let needs_mtime = target_def.category == Category::Logs
        || target_def.id == "downloads_old"
        || target_def.id == "etl_logs"
        || target_def.id == "app_logs";
    let mtime_cutoff = if needs_mtime {
        Some(chrono_placeholder_now() - LOG_EXPIRY_DAYS * 86400)
    } else {
        None
    };
    let mut target_count = 0u64;
    // 枚举错误统计（诊断漏扫）：jwalk 静默丢弃的 read_dir/entry 错误计数 + 首个错误码
    let err_count = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let first_err = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
    let (ec, fe) = (err_count.clone(), first_err.clone());
    let walk_dir = jwalk::WalkDir::new(target_path)
        .follow_links(false)
        .max_depth(target_def.max_depth)
        .parallelism(crate::walk::walk_parallelism())
        .process_read_dir(move |depth, _path, _state, children| {
            if depth.unwrap_or(0) > 5 {
                children.retain(|e| {
                    e.as_ref().ok().is_none_or(|entry| {
                        let name = entry.file_name.to_string_lossy();
                        !(name == "node_modules"
                            || name == ".git"
                            || name == "__pycache__"
                            || name == ".svn")
                    })
                });
            }
            for e in children.iter() {
                if e.is_err() {
                    ec.fetch_add(1, Ordering::Relaxed);
                    let mut first = fe.lock().unwrap();
                    if first.is_none() {
                        *first = Some(format!("{}", e.as_ref().unwrap_err()));
                    }
                }
            }
            children.retain(|e| e.is_ok());
        });

    for entry in walk_dir.into_iter() {
        let Ok(entry) = entry else {
            // 迭代器级错误（如根目录 read_dir 失败）
            err_count.fetch_add(1, Ordering::Relaxed);
            let mut first = first_err.lock().unwrap();
            if first.is_none() {
                *first = Some(format!("{entry:?}"));
            }
            continue;
        };
        if cancel_token.is_cancelled() || global_hit.load(Ordering::Relaxed) {
            return (
                total_bytes,
                skipped_small,
                err_count.load(Ordering::Relaxed),
                first_err.lock().unwrap().clone(),
            );
        }
        if !entry.file_type().is_file() {
            continue;
        }

        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let size = meta.len();
        if size < cat_min_size {
            skipped_small += 1;
            continue;
        }

        // mtime 过滤（logs 类别）
        if let Some(cutoff) = mtime_cutoff
            && let Ok(mtime) = meta.modified()
            && let Ok(secs) = mtime.duration_since(std::time::UNIX_EPOCH)
            && secs.as_secs() as i64 > cutoff
        {
            continue;
        }

        // glob_include 过滤：支持 `*.ext`（后缀）, `*WER*`（包含）, `prefix*`（前缀）
        if let Some(inc) = glob_inc {
            let fname = entry.file_name().to_string_lossy();
            if !inc.iter().any(|p| {
                let p = p.as_str();
                let has_prefix_wild = p.starts_with('*');
                let has_suffix_wild = p.ends_with('*');
                let inner = p.trim_start_matches('*').trim_end_matches('*');
                match (has_prefix_wild, has_suffix_wild) {
                    (true, true) => fname.contains(inner),
                    (true, false) => fname.ends_with(inner),
                    (false, true) => fname.starts_with(inner),
                    (false, false) => fname == *p,
                }
            }) {
                continue;
            }
        }

        if target_count >= target_def.max_items_per_target {
            let _ = tx.send(ScanEvent::Warning(ScanWarning::MaxItemsReached {
                target_id: target_def.id.clone(),
                items: target_count,
            }));
            break;
        }

        let n = global_count.fetch_add(1, Ordering::Relaxed) + 1;
        if n > MAX_SCAN_ITEMS {
            global_hit.store(true, Ordering::Relaxed);
            return (
                total_bytes,
                skipped_small,
                err_count.load(Ordering::Relaxed),
                first_err.lock().unwrap().clone(),
            );
        }

        total_bytes += size;
        target_count += 1;
        batch.push(CleanItem {
            path: entry.path(),
            size_bytes: size,
            level: target_def.level.clone(),
            category: target_def.category.to_string(),
            label: target_def.description.clone(),
        });

        if batch.len() >= BATCH_SIZE {
            let _ = tx.send(ScanEvent::ItemsFound {
                items: std::mem::take(batch),
                batch_complete: false,
            });
        }
        if n.is_multiple_of(100) {
            let _ = tx.send(ScanEvent::Progress {
                scanned: n,
                current: target_path.to_string_lossy().to_string(),
            });
        }
    }
    (
        total_bytes,
        skipped_small,
        err_count.load(Ordering::Relaxed),
        first_err.lock().unwrap().clone(),
    )
}

/// 聚合模式扫描单个 target（整目录缓存，如 npm/pip/cargo/gradle）
///
/// 遍历累加总体积与文件数（遵守 cancel/global_hit 检查），结束时若 total_bytes > 0
/// 则生成**单个**指向目录本身的 CleanItem（`label` = 目标中文描述），删除时由
/// `delete_files_with_targets` 对目录走 `remove_dir_all` 整体移除。
/// 不做 min_size/glob 过滤（对整目录无意义），也不受 max_items_per_target 截断——
/// 这正是修复「npm-cache 固定 800+MB」截断偏小问题的手段。
/// 返回 (累计字节, 0, 枚举错误数, 首个错误)。
#[allow(clippy::too_many_arguments)]
pub(super) fn scan_target_block_aggregate(
    target_def: &ScanTarget,
    target_path: &Path,
    cancel_token: &CancellationToken,
    global_count: &AtomicU64,
    global_hit: &AtomicBool,
    batch: &mut Vec<CleanItem>,
    tx: &mpsc::Sender<ScanEvent>,
) -> (u64, u64, u64, Option<String>) {
    let mut total_bytes = 0u64;
    let mut file_count = 0u64;
    // 枚举错误统计：与普通路径同款诊断口径
    let err_count = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let first_err = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
    let (ec, fe) = (err_count.clone(), first_err.clone());
    let walk_dir = jwalk::WalkDir::new(target_path)
        .follow_links(false)
        .max_depth(target_def.max_depth)
        .parallelism(crate::walk::walk_parallelism())
        .process_read_dir(move |_, _, _, children| {
            for e in children.iter() {
                if e.is_err() {
                    ec.fetch_add(1, Ordering::Relaxed);
                    let mut first = fe.lock().unwrap();
                    if first.is_none() {
                        *first = Some(format!("{}", e.as_ref().unwrap_err()));
                    }
                }
            }
            children.retain(|e| e.is_ok());
        });

    for entry in walk_dir.into_iter() {
        let Ok(entry) = entry else {
            // 迭代器级错误（如根目录 read_dir 失败）
            err_count.fetch_add(1, Ordering::Relaxed);
            let mut first = first_err.lock().unwrap();
            if first.is_none() {
                *first = Some(format!("{entry:?}"));
            }
            continue;
        };
        if cancel_token.is_cancelled() || global_hit.load(Ordering::Relaxed) {
            break;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        total_bytes = total_bytes.saturating_add(meta.len());
        file_count += 1;
        // 每 100 个文件推送一次进度（scanned 沿用全局计数，current 显示聚合目录）
        if file_count.is_multiple_of(100) {
            let _ = tx.send(ScanEvent::Progress {
                scanned: global_count.load(Ordering::Relaxed),
                current: target_path.to_string_lossy().to_string(),
            });
        }
    }

    // 生成单个聚合 CleanItem：path 指向目录本身，删除时整体移除
    if total_bytes > 0 {
        let n = global_count.fetch_add(1, Ordering::Relaxed) + 1;
        if n <= MAX_SCAN_ITEMS {
            batch.push(CleanItem {
                path: target_path.to_path_buf(),
                size_bytes: total_bytes,
                level: target_def.level.clone(),
                category: target_def.category.to_string(),
                label: target_def.description.clone(),
            });
            // 聚合项计 1，batch 满时照常推送（组结束时 worker 统一补发 batch_complete）
            if batch.len() >= BATCH_SIZE {
                let _ = tx.send(ScanEvent::ItemsFound {
                    items: std::mem::take(batch),
                    batch_complete: false,
                });
            }
        } else {
            global_hit.store(true, Ordering::Relaxed);
        }
    }

    (
        total_bytes,
        0,
        err_count.load(Ordering::Relaxed),
        first_err.lock().unwrap().clone(),
    )
}

pub(super) fn chrono_placeholder_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
