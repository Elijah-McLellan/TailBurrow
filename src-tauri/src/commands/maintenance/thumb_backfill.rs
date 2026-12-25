//! Multi-threaded background thumbnail backfill worker.

use crate::commands::*;

// ── Background Thumbnail Backfill Worker ──────────────────────

#[tauri::command]
pub fn maintenance_thumb_backfill_status(
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<MaintenanceProgress, String> {
    Ok(state.thumb_backfill.lock().map_err(|_| "Lock poisoned")?.clone())
}

#[tauri::command]
pub fn maintenance_cancel_thumb_backfill(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    state.thumb_cancel.store(true, Ordering::SeqCst);
    state.cancel_queued_by_kind(Some(&app), "thumb_backfill");
    Ok(())
}

#[tauri::command]
pub fn maintenance_start_thumb_backfill(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    let job_id = {
        let mut prog = state.thumb_backfill.lock().map_err(|_| "Lock poisoned")?;
        if prog.running {
            return Err("Thumbnail backfill is already running.".into());
        }
        state.thumb_cancel.store(false, Ordering::SeqCst);
        let (job_id, waiting_for) = state.enqueue_job(&app, "thumb_backfill", "Thumbnail Backfill")?;
        let msg = match waiting_for {
            Some(active) => format!("Queued (waiting for {})...", active),
            None => "Scanning library for missing thumbnails...".into(),
        };
        *prog = MaintenanceProgress {
            running: true,
            current: 0,
            total: 0,
            message: msg,
            started_at: Some(Utc::now().to_rfc3339()),
        };
        job_id
    };

    let app2 = app.clone();
    let state2 = state.inner().clone();
    let cancel_flag = state.thumb_cancel.clone();

    std::thread::spawn(move || {
        let emit_progress = |p: &MaintenanceProgress| {
            let _ = app2.emit("thumb-backfill-progress", p);
        };

        let Some(_turn_guard) = state2.acquire_turn(&app2, job_id) else {
            if let Ok(mut p) = state2.thumb_backfill.lock() {
                p.running = false;
                p.message = "Cancelled while queued.".into();
                emit_progress(&p);
            }
            return;
        };

        if let Ok(mut p) = state2.thumb_backfill.lock() {
            p.started_at = Some(Utc::now().to_rfc3339());
            p.message = "Scanning library for missing thumbnails...".into();
            emit_progress(&p);
        }

        struct ThumbBackfillSummary {
            generated: u32,
            skipped_no_ffmpeg: u32,
            skipped_by_ext: HashMap<String, u32>,
            total: u32,
            cancelled: bool,
        }

        let run_result: Result<ThumbBackfillSummary, String> = (|| {
            let (root, conn) = open_reader_for_app(&app2)?;
            let mut stmt = conn
                .prepare("SELECT file_rel FROM items WHERE trashed_at IS NULL ORDER BY added_at DESC")
                .map_err(|e| e.to_string())?;
            let all_rels: Vec<String> = stmt
                .query_map([], |r| r.get(0))
                .map_err(|e| e.to_string())?
                .filter_map(Result::ok)
                .collect();
            drop(stmt);
            drop(conn);

            let cache_dir = root.join(".cache").join("thumbs");
            let missing: Vec<String> = all_rels
                .into_iter()
                .filter(|rel| {
                    existing_thumb_abs(&cache_dir, rel).is_none() && root.join(rel).is_file()
                })
                .collect();

            let total = missing.len() as u32;
            if total == 0 {
                return Ok(ThumbBackfillSummary {
                    generated: 0,
                    skipped_no_ffmpeg: 0,
                    skipped_by_ext: HashMap::new(),
                    total: 0,
                    cancelled: false,
                });
            }

            let workers = std::thread::available_parallelism()
                .map(|n| (n.get() / 2).clamp(2, 6))
                .unwrap_or(4)
                .min(missing.len());

            {
                if let Ok(mut p) = state2.thumb_backfill.lock() {
                    p.total = total;
                    p.message = format!("Generating 0/{} thumbnails ({} workers)...", total, workers);
                    emit_progress(&p);
                }
            }

            let next_idx = AtomicUsize::new(0);
            let done_count = AtomicUsize::new(0);
            let gen_count = AtomicUsize::new(0);
            let no_ffmpeg_count = AtomicUsize::new(0);
            let skipped_ext_map: Mutex<HashMap<String, u32>> = Mutex::new(HashMap::new());
            let last_emit = Mutex::new(std::time::Instant::now());
            let started_instant = std::time::Instant::now();

            std::thread::scope(|s| {
                for _ in 0..workers {
                    s.spawn(|| loop {
                        if cancel_flag.load(Ordering::Relaxed) {
                            break;
                        }
                        let i = next_idx.fetch_add(1, Ordering::Relaxed);
                        if i >= missing.len() {
                            break;
                        }
                        let rel = &missing[i];
                        match generate_thumbnail_sync(&root, rel) {
                            Ok(ThumbGenOutcome::Generated(_)) => {
                                gen_count.fetch_add(1, Ordering::Relaxed);
                            }
                            Ok(ThumbGenOutcome::FfmpegMissing) => {
                                no_ffmpeg_count.fetch_add(1, Ordering::Relaxed);
                            }
                            Ok(ThumbGenOutcome::Unsupported(ext)) => {
                                if let Ok(mut m) = skipped_ext_map.lock() {
                                    *m.entry(ext).or_insert(0) += 1;
                                }
                            }
                            Err(_) => {
                                let ext = std::path::Path::new(rel)
                                    .extension()
                                    .and_then(|s| s.to_str())
                                    .unwrap_or("unknown")
                                    .to_lowercase();
                                if let Ok(mut m) = skipped_ext_map.lock() {
                                    *m.entry(ext).or_insert(0) += 1;
                                }
                            }
                        }

                        let done = done_count.fetch_add(1, Ordering::Relaxed) + 1;
                        let should_emit = if done == total as usize {
                            true
                        } else if let Ok(mut t) = last_emit.try_lock() {
                            if t.elapsed() >= std::time::Duration::from_millis(120) {
                                *t = std::time::Instant::now();
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        };

                        if should_emit {
                            let generated = gen_count.load(Ordering::Relaxed) as u32;
                            let elapsed = started_instant.elapsed().as_secs_f64().max(0.1);
                            let rate = (done as f64 / elapsed).round() as u32;
                            if let Ok(mut p) = state2.thumb_backfill.lock() {
                                p.current = done as u32;
                                p.total = total;
                                p.message = format!(
                                    "Generated {}/{} thumbnails (~{}/s, {} workers)...",
                                    generated, total, rate.max(1), workers
                                );
                                emit_progress(&p);
                            }
                        }
                    });
                }
            });

            let skipped_by_ext = skipped_ext_map.into_inner().unwrap_or_default();
            Ok(ThumbBackfillSummary {
                generated: gen_count.load(Ordering::Relaxed) as u32,
                skipped_no_ffmpeg: no_ffmpeg_count.load(Ordering::Relaxed) as u32,
                skipped_by_ext,
                total,
                cancelled: cancel_flag.load(Ordering::Relaxed),
            })
        })();

        if let Ok(mut p) = state2.thumb_backfill.lock() {
            p.running = false;
            match run_result {
                Ok(s) if s.total == 0 => {
                    p.current = 0;
                    p.total = 0;
                    p.message = "All thumbnails are already cached.".into();
                }
                Ok(s) => {
                    p.total = s.total;
                    let unsupported_total: u32 = s.skipped_by_ext.values().sum();
                    let mut notes = Vec::new();
                    if s.skipped_no_ffmpeg > 0 {
                        notes.push(format!("{} need ffmpeg", s.skipped_no_ffmpeg));
                    }
                    if unsupported_total > 0 {
                        let mut exts: Vec<(String, u32)> = s.skipped_by_ext.into_iter().collect();
                        exts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                        let summary = exts
                            .into_iter()
                            .take(4)
                            .map(|(ext, n)| format!("{} .{}", n, ext))
                            .collect::<Vec<_>>()
                            .join(", ");
                        notes.push(format!("{} unsupported/unreadable ({})", unsupported_total, summary));
                    }
                    p.message = if s.cancelled {
                        format!("Cancelled after generating {} of {} thumbnails.", s.generated, s.total)
                    } else if notes.is_empty() {
                        format!("Generated {} thumbnails.", s.generated)
                    } else {
                        format!("Generated {} thumbnails ({}).", s.generated, notes.join("; "))
                    };
                }
                Err(e) => {
                    p.message = format!("Backfill failed: {}", e);
                }
            }
            emit_progress(&p);
        }
    });

    Ok(())
}

