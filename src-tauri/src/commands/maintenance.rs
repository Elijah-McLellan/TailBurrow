use super::*;
use std::collections::{HashSet, VecDeque};
use std::sync::Condvar;

#[derive(Serialize, Clone, Default)]
pub struct MaintenanceProgress {
    pub running: bool,
    pub current: u32,
    pub total: u32,
    pub message: String,
    pub started_at: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct QueuedMaintenanceJob {
    pub id: u64,
    pub kind: String,
    pub label: String,
}

#[derive(Serialize, Clone, Default)]
pub struct MaintenanceQueueSnapshot {
    pub active: Option<QueuedMaintenanceJob>,
    pub queued: Vec<QueuedMaintenanceJob>,
}

#[derive(Default)]
pub(super) struct MaintenanceQueueInner {
    pub active: Option<QueuedMaintenanceJob>,
    pub queued: VecDeque<QueuedMaintenanceJob>,
    pub cancelled_ids: HashSet<u64>,
    pub next_id: u64,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct DeletedPostInfo {
    pub post_id: i64,
    pub item_id: i64,
    pub reason: String,
    pub tag_applied: String,
}

pub struct MaintenanceState {
    pub deleted_check: Mutex<MaintenanceProgress>,
    pub deleted_cancel: Arc<AtomicBool>,
    pub deleted_results: Mutex<Vec<DeletedPostInfo>>,
    pub metadata_update: Mutex<MaintenanceProgress>,
    pub metadata_cancel: Arc<AtomicBool>,
    pub fa_upgrade: Mutex<MaintenanceProgress>,
    pub fa_upgrade_cancel: Arc<AtomicBool>,
    pub thumb_backfill: Mutex<MaintenanceProgress>,
    pub thumb_cancel: Arc<AtomicBool>,
    pub health_repair: Mutex<MaintenanceProgress>,
    pub health_repair_cancel: Arc<AtomicBool>,
    pub(super) queue: Mutex<MaintenanceQueueInner>,
    pub(super) queue_cv: Condvar,
}

impl Default for MaintenanceState {
    fn default() -> Self {
        Self {
            deleted_check: Mutex::new(MaintenanceProgress::default()),
            deleted_cancel: Arc::new(AtomicBool::new(false)),
            deleted_results: Mutex::new(Vec::new()),
            metadata_update: Mutex::new(MaintenanceProgress::default()),
            metadata_cancel: Arc::new(AtomicBool::new(false)),
            fa_upgrade: Mutex::new(MaintenanceProgress::default()),
            fa_upgrade_cancel: Arc::new(AtomicBool::new(false)),
            thumb_backfill: Mutex::new(MaintenanceProgress::default()),
            thumb_cancel: Arc::new(AtomicBool::new(false)),
            health_repair: Mutex::new(MaintenanceProgress::default()),
            health_repair_cancel: Arc::new(AtomicBool::new(false)),
            queue: Mutex::new(MaintenanceQueueInner::default()),
            queue_cv: Condvar::new(),
        }
    }
}

struct MaintenanceTurnGuard {
    state: Arc<MaintenanceState>,
    app: AppHandle,
    job_id: u64,
    kind: String,
}

impl Drop for MaintenanceTurnGuard {
    fn drop(&mut self) {
        // Ensure `running` is always cleared even if the worker thread panics mid-flight
        let reset = |m: &Mutex<MaintenanceProgress>| {
            if let Ok(mut st) = m.lock() {
                if st.running {
                    st.running = false;
                    if st.message.is_empty() || st.message.ends_with("...") {
                        st.message = "Task terminated unexpectedly.".into();
                    }
                }
            }
        };
        match self.kind.as_str() {
            "deleted_check" => reset(&self.state.deleted_check),
            "metadata_update" => reset(&self.state.metadata_update),
            "fa_upgrade" => reset(&self.state.fa_upgrade),
            "thumb_backfill" => reset(&self.state.thumb_backfill),
            "repair_missing" | "orphan_import" => reset(&self.state.health_repair),
            _ => {}
        }

        let snapshot = {
            if let Ok(mut q) = self.state.queue.lock() {
                if q.active.as_ref().map(|a| a.id) == Some(self.job_id) {
                    q.active = None;
                }
                q.cancelled_ids.remove(&self.job_id);
                self.state.queue_cv.notify_all();
                Some(MaintenanceQueueSnapshot {
                    active: q.active.clone(),
                    queued: q.queued.iter().cloned().collect(),
                })
            } else {
                None
            }
        };
        if let Some(snap) = snapshot {
            let _ = self.app.emit("maintenance-queue-changed", &snap);
        }
    }
}

impl MaintenanceState {
    pub fn queue_snapshot(&self) -> MaintenanceQueueSnapshot {
        match self.queue.lock() {
            Ok(q) => MaintenanceQueueSnapshot {
                active: q.active.clone(),
                queued: q.queued.iter().cloned().collect(),
            },
            Err(_) => MaintenanceQueueSnapshot::default(),
        }
    }

    fn enqueue_job(&self, app: &AppHandle, kind: &str, label: &str) -> Result<(u64, Option<String>), String> {
        let (job_id, waiting_for, snap) = {
            let mut q = self.queue.lock().map_err(|_| "Lock poisoned")?;
            q.next_id = q.next_id.wrapping_add(1).max(1);
            let id = q.next_id;
            let waiting_for = q.active.as_ref().map(|a| a.label.clone()).or_else(|| {
                q.queued.front().map(|f| f.label.clone())
            });
            q.queued.push_back(QueuedMaintenanceJob {
                id,
                kind: kind.to_string(),
                label: label.to_string(),
            });
            let snap = MaintenanceQueueSnapshot {
                active: q.active.clone(),
                queued: q.queued.iter().cloned().collect(),
            };
            (id, waiting_for, snap)
        };
        let _ = app.emit("maintenance-queue-changed", &snap);
        Ok((job_id, waiting_for))
    }

    fn acquire_turn(self: &Arc<Self>, app: &AppHandle, job_id: u64) -> Option<MaintenanceTurnGuard> {
        let mut q = self.queue.lock().ok()?;
        loop {
            if q.cancelled_ids.remove(&job_id) {
                q.queued.retain(|j| j.id != job_id);
                let snap = MaintenanceQueueSnapshot {
                    active: q.active.clone(),
                    queued: q.queued.iter().cloned().collect(),
                };
                drop(q);
                let _ = app.emit("maintenance-queue-changed", &snap);
                return None;
            }
            let is_next = q.active.is_none() && q.queued.front().map(|j| j.id) == Some(job_id);
            if is_next {
                let job = q.queued.pop_front()?;
                let kind = job.kind.clone();
                q.active = Some(job);
                let snap = MaintenanceQueueSnapshot {
                    active: q.active.clone(),
                    queued: q.queued.iter().cloned().collect(),
                };
                drop(q);
                let _ = app.emit("maintenance-queue-changed", &snap);
                return Some(MaintenanceTurnGuard {
                    state: Arc::clone(self),
                    app: app.clone(),
                    job_id,
                    kind,
                });
            }
            q = self.queue_cv.wait(q).ok()?;
        }
    }

    pub fn cancel_queued_by_kind(&self, app: Option<&AppHandle>, kind: &str) {
        let snap = {
            let Ok(mut q) = self.queue.lock() else { return };
            let ids: Vec<u64> = q
                .queued
                .iter()
                .filter(|job| job.kind == kind)
                .map(|job| job.id)
                .collect();
            for id in ids {
                q.cancelled_ids.insert(id);
            }
            self.queue_cv.notify_all();
            MaintenanceQueueSnapshot {
                active: q.active.clone(),
                queued: q.queued.iter().cloned().collect(),
            }
        };
        if let Some(a) = app {
            let _ = a.emit("maintenance-queue-changed", &snap);
        }
    }

    pub fn cancel_all_queued(&self) {
        if let Ok(mut q) = self.queue.lock() {
            let ids: Vec<u64> = q.queued.iter().map(|job| job.id).collect();
            for id in ids {
                q.cancelled_ids.insert(id);
            }
            self.queue_cv.notify_all();
        }
    }
}

#[tauri::command]
pub fn maintenance_queue_status(
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<MaintenanceQueueSnapshot, String> {
    Ok(state.queue_snapshot())
}

#[tauri::command]
pub fn maintenance_cancel_queued(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
    job_id: u64,
) -> Result<(), String> {
    let snap = {
        let mut q = state.queue.lock().map_err(|_| "Lock poisoned")?;
        q.cancelled_ids.insert(job_id);
        state.queue_cv.notify_all();
        MaintenanceQueueSnapshot {
            active: q.active.clone(),
            queued: q.queued.iter().cloned().collect(),
        }
    };
    let _ = app.emit("maintenance-queue-changed", &snap);
    Ok(())
}

fn strip_html_tags(input: &str) -> String {
    let mut result = String::new();
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => { in_tag = false; result.push(' '); }
            _ if !in_tag => result.push(ch),
            _ => {}
        }
    }
    // Collapse whitespace and trim
    result.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn safe_prefix(s: &str, max_bytes: usize) -> &str {
    let mut end = max_bytes.min(s.len());
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn find_ascii_ci(haystack: &str, needle_lower: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle_lower.as_bytes();
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    for i in 0..=(h.len() - n.len()) {
        if h[i..i + n.len()].eq_ignore_ascii_case(n) && haystack.is_char_boundary(i) {
            return Some(i);
        }
    }
    None
}

fn rfind_ascii_ci(haystack: &str, needle_lower: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle_lower.as_bytes();
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    for i in (0..=(h.len() - n.len())).rev() {
        if h[i..i + n.len()].eq_ignore_ascii_case(n) && haystack.is_char_boundary(i) {
            return Some(i);
        }
    }
    None
}

pub(super) fn extract_deletion_reason(html: &str) -> String {
    let extract_until_delim = |after: &str, include_li_span: bool| -> String {
        let mut end = find_ascii_ci(after, "</p>")
            .or_else(|| find_ascii_ci(after, "<br"))
            .or_else(|| find_ascii_ci(after, "</div>"));
        if include_li_span {
            end = end
                .or_else(|| find_ascii_ci(after, "</span>"))
                .or_else(|| find_ascii_ci(after, "</li>"));
        } else {
            end = end.or_else(|| after.find('\n'));
        }
        let slice = match end {
            Some(idx) if after.is_char_boundary(idx) => &after[..idx],
            _ => safe_prefix(after, 500),
        };
        strip_html_tags(slice)
    };

    // ── Strategy 1: Find bottom-notices section (ASCII-CI search directly on `html`, zero char-boundary panics) ──
    let section_start = find_ascii_ci(html, "bottom-notices")
        .or_else(|| find_ascii_ci(html, "this post was deleted"))
        .or_else(|| find_ascii_ci(html, "notice-warning"));

    if let Some(start) = section_start {
        let chunk = safe_prefix(&html[start..], 3000);
        if let Some(reason_idx) = find_ascii_ci(chunk, "reason:") {
            let after_reason = &chunk[reason_idx + 7..];
            let text = extract_until_delim(after_reason, true);
            if !text.is_empty() {
                return clean_reason_suffix(&text);
            }
        }
    }

    // ── Strategy 2: Look for [DELETION] marker ──
    if let Some(idx) = find_ascii_ci(html, "[deletion]") {
        let after = &html[idx + 10..];
        let text = extract_until_delim(after, false);
        if !text.is_empty() {
            return clean_reason_suffix(&text);
        }
    }

    // ── Strategy 3: Broad search for "Reason:" anywhere outside <script>/<style> ──
    if let Some(reason_idx) = find_ascii_ci(html, "reason:") {
        let before = &html[..reason_idx];
        let in_script = rfind_ascii_ci(before, "<script").unwrap_or(0)
            > rfind_ascii_ci(before, "</script").unwrap_or(0);
        let in_style = rfind_ascii_ci(before, "<style").unwrap_or(0)
            > rfind_ascii_ci(before, "</style").unwrap_or(0);

        if !in_script && !in_style {
            let after = &html[reason_idx + 7..];
            let text = extract_until_delim(after, false);
            if !text.is_empty() {
                return clean_reason_suffix(&text);
            }
        }
    }

    "Unknown reason".to_string()
}

fn clean_reason_suffix(text: &str) -> String {
    let trimmed = text.trim();
    // Remove trailing patterns like " - Username - 9 days ago"
    // Look for " - " followed by something containing "ago"
    if let Some(last_dash) = trimmed.rfind(" - ") {
        let after_last = &trimmed[last_dash + 3..];
        if after_last.contains("ago") || after_last.contains("day")
            || after_last.contains("hour") || after_last.contains("minute")
            || after_last.contains("second") || after_last.contains("month")
            || after_last.contains("year") || after_last.contains("week")
        {
            let before = &trimmed[..last_dash];
            // There might be another " - Username" before the timestamp
            if let Some(prev_dash) = before.rfind(" - ") {
                return before[..prev_dash].trim().to_string();
            }
            return before.trim().to_string();
        }
    }
    trimmed.to_string()
}

fn categorize_deletion_reason(reason: &str) -> &'static str {
    let lower = reason.to_lowercase();

    if lower.contains("ai assisted") || lower.contains("ai generated")
        || lower.contains("ai-assisted") || lower.contains("ai-generated")
        || lower.contains("artificial intelligence")
        || (lower.contains("irrelevant") && lower.contains("ai"))
    {
        "ai_generated"
    } else if lower.contains("artist request") || lower.contains("character owner")
        || lower.contains("takedown") || lower.contains("artist's request")
        || lower.contains("requested removal") || lower.contains("artists request")
        || lower.contains("owner request")
    {
        "artist_requested_deletion"
    } else if lower.contains("paysite") || lower.contains("commercial content")
        || lower.contains("paid content") || lower.contains("paywalled")
    {
        "paysite_content"
    } else if lower.contains("inferior") || lower.contains("duplicate")
        || lower.contains("better version") || lower.contains("replaced")
    {
        "inferior_version"
    } else {
        "deleted_on_e621"
    }
}


// ── Find Duplicates (synchronous) ─────────────────────────────


// ── Deleted Check ─────────────────────────────────────────────

#[tauri::command]
pub fn maintenance_deleted_check_status(
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<MaintenanceProgress, String> {
    Ok(state.deleted_check.lock().map_err(|_| "Lock poisoned")?.clone())
}

#[tauri::command]
pub fn maintenance_start_deleted_check(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    let job_id = {
        let mut st = state.deleted_check.lock().map_err(|_| "Lock poisoned")?;
        if st.running { return Err("Already running".into()); }
        state.deleted_cancel.store(false, Ordering::SeqCst);
        let (job_id, waiting_for) = state.enqueue_job(&app, "deleted_check", "Check Deleted Posts")?;
        let msg = match waiting_for {
            Some(active) => format!("Queued (waiting for {})...", active),
            None => "Starting...".into(),
        };
        *st = MaintenanceProgress { running: true, current: 0, total: 0, message: msg, started_at: Some(Utc::now().to_rfc3339()) };
        job_id
    };
    {
        let mut res = state.deleted_results.lock().map_err(|_| "Lock poisoned")?;
        res.clear();
    }

    let state2 = state.inner().clone();
    let app2 = app.clone();
    let cancel_flag = state.deleted_cancel.clone();

    std::thread::spawn(move || {
        let Some(_turn_guard) = state2.acquire_turn(&app2, job_id) else {
            if let Ok(mut st) = state2.deleted_check.lock() {
                st.running = false;
                st.message = "Cancelled while queued.".into();
            }
            return;
        };
        if let Ok(mut st) = state2.deleted_check.lock() {
            st.started_at = Some(Utc::now().to_rfc3339());
        }
        let result: Result<(), String> = (|| {
            let root = get_root(&app2)?;
            let conn = db::open(&library::db_path(&root))?;
            let (username, api_key) = load_e621_creds()?;
            let client = reqwest::blocking::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .map_err(|e| e.to_string())?;

            // ── Phase 1: Collect all deleted favorites from e621 ──
            let tags = format!("fav:{} status:deleted", username);
            let mut page = 1u32;
            let mut deleted_e621_ids: Vec<i64> = Vec::new();

            {
                let mut st = state2.deleted_check.lock().map_err(|_| "Lock poisoned")?;
                st.message = "Fetching deleted favorites from e621...".into();
            }

            loop {
                let resp = client
                    .get("https://e621.net/posts.json")
                    .basic_auth(&username, Some(&api_key))
                    .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (maintenance)"))
                    .query(&[
                        ("tags", tags.as_str()),
                        ("limit", "320"),
                        ("page", &page.to_string()),
                    ])
                    .send()
                    .map_err(|e| e.to_string())?;

                if !resp.status().is_success() {
                    return Err(format!("e621 API error: HTTP {}", resp.status()));
                }

                let json: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
                let posts = crate::e621::posts(&json);

                if posts.is_empty() { break; }

                for post in &posts {
                    if let Some(id) = post.get("id").and_then(|i| i.as_i64()) {
                        deleted_e621_ids.push(id);
                    }
                }

                {
                    let mut st = state2.deleted_check.lock().map_err(|_| "Lock poisoned")?;
                    st.message = format!("Scanned {} pages, {} deleted favorites so far...", page, deleted_e621_ids.len());
                }

                if posts.len() < 320 { break; }
                page += 1;
                if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                    return Err("Cancelled by user.".into());
                }
            }

            // ── Phase 2: Cross-reference with local library ──
            let mut in_library: Vec<(i64, i64)> = Vec::new(); // (post_id, item_id)

            for &post_id in &deleted_e621_ids {
                let item_id: Option<i64> = conn.query_row(
                    "SELECT item_id FROM items WHERE source='e621' AND source_id=? AND trashed_at IS NULL",
                    params![post_id.to_string()],
                    |r| r.get(0),
                ).ok();

                if let Some(id) = item_id {
                    in_library.push((post_id, id));
                }
            }

            let total = in_library.len() as u32;
            {
                let mut st = state2.deleted_check.lock().map_err(|_| "Lock poisoned")?;
                st.total = total;
                st.message = format!(
                    "Found {} deleted favorites, {} in library. Fetching reasons...",
                    deleted_e621_ids.len(), total
                );
            }

            // ── Phase 3: Fetch deletion reasons via HTML & auto-tag ──
            let deleted_tag_id = upsert_tag(&conn, "deleted_on_e621", "meta")?;
            let mut results: Vec<DeletedPostInfo> = Vec::new();
            let mut checked = 0u32;
            let mut category_counts: std::collections::HashMap<String, u32> = std::collections::HashMap::new();

            for (post_id, item_id) in &in_library {
                checked += 1;

                // Fetch HTML page — explicitly request HTML, no auth (avoids JSON redirect)
                let reason = match client
                    .get(format!("https://e621.net/posts/{}", post_id))
                    .header("User-Agent", concat!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) TailBurrow/", env!("CARGO_PKG_VERSION")))
                    .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
                    .send()
                {
                    Ok(resp) => {
                        let content_type = resp.headers()
                            .get("content-type")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or("")
                            .to_lowercase();

                        if resp.status().is_success() {
                            match resp.text() {
                                Ok(body) => {
                                    if content_type.contains("json") {
                                        // Got JSON instead of HTML — try to parse
                                        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&body) {
                                            json.get("post")
                                                .and_then(|p| p.get("flags"))
                                                .and_then(|f| f.get("reason"))
                                                .and_then(|r| r.as_str())
                                                .map(|s| s.to_string())
                                                .unwrap_or_else(|| "Unknown reason (JSON response)".to_string())
                                        } else {
                                            "Unknown reason (parse error)".to_string()
                                        }
                                    } else {
                                        extract_deletion_reason(&body)
                                    }
                                }
                                Err(_) => "Unknown reason (read error)".to_string(),
                            }
                        } else {
                            format!("Unknown reason (HTTP {})", resp.status())
                        }
                    }
                    Err(e) => format!("Unknown reason ({})", e),
                };

                let category = categorize_deletion_reason(&reason);

                // Always apply deleted_on_e621
                conn.execute(
                    "INSERT OR IGNORE INTO item_tags(item_id, tag_id) VALUES(?,?)",
                    params![item_id, deleted_tag_id],
                ).ok();

                // Apply category-specific tag if different
                if category != "deleted_on_e621" {
                    let cat_tag_id = upsert_tag(&conn, category, "meta")?;
                    conn.execute(
                        "INSERT OR IGNORE INTO item_tags(item_id, tag_id) VALUES(?,?)",
                        params![item_id, cat_tag_id],
                    ).ok();
                }

                *category_counts.entry(category.to_string()).or_insert(0) += 1;

                results.push(DeletedPostInfo {
                    post_id: *post_id,
                    item_id: *item_id,
                    reason: reason.clone(),
                    tag_applied: category.to_string(),
                });

                {
                    let mut st = state2.deleted_check.lock().map_err(|_| "Lock poisoned")?;
                    st.current = checked;
                    st.message = format!("Fetching reasons: {}/{} — {}", checked, total, reason.chars().take(60).collect::<String>());
                }

                // Rate limit — be gentle with HTML pages
                if sleep_interruptible(std::time::Duration::from_millis(700), &cancel_flag) {
                    return Err("Cancelled by user.".into());
                }
            }

            // Store results
            {
                let mut res = state2.deleted_results.lock().map_err(|_| "Lock poisoned")?;
                *res = results;
            }

            // Build summary
            let ai = category_counts.get("ai_generated").copied().unwrap_or(0);
            let artist = category_counts.get("artist_requested_deletion").copied().unwrap_or(0);
            let paysite = category_counts.get("paysite_content").copied().unwrap_or(0);
            let inferior = category_counts.get("inferior_version").copied().unwrap_or(0);
            let other = category_counts.get("deleted_on_e621").copied().unwrap_or(0);

            {
                let mut st = state2.deleted_check.lock().map_err(|_| "Lock poisoned")?;
                st.running = false;
                st.current = total;
                st.total = total;

                let mut parts = vec![
                    format!("{} deleted on e621, {} in library", deleted_e621_ids.len(), in_library.len()),
                ];
                if ai > 0 { parts.push(format!("AI: {}", ai)); }
                if artist > 0 { parts.push(format!("Artist request: {}", artist)); }
                if paysite > 0 { parts.push(format!("Paysite: {}", paysite)); }
                if inferior > 0 { parts.push(format!("Inferior/duplicate: {}", inferior)); }
                if other > 0 { parts.push(format!("Other: {}", other)); }

                st.message = parts.join(" • ");
            }

            Ok(())
        })();

        if let Err(e) = result {
            if let Ok(mut st) = state2.deleted_check.lock() {
                st.running = false;
                st.message = format!("Error: {}", e);
            }
        }
    });

    Ok(())
}

#[tauri::command]
pub fn maintenance_cancel_deleted_check(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    state.deleted_cancel.store(true, Ordering::SeqCst);
    state.cancel_queued_by_kind(Some(&app), "deleted_check");
    Ok(())
}

#[tauri::command]
pub fn maintenance_cancel_metadata_update(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    state.metadata_cancel.store(true, Ordering::SeqCst);
    state.cancel_queued_by_kind(Some(&app), "metadata_update");
    Ok(())
}

#[tauri::command]
pub fn maintenance_cancel_fa_upgrade(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    state.fa_upgrade_cancel.store(true, Ordering::SeqCst);
    state.cancel_queued_by_kind(Some(&app), "fa_upgrade");
    Ok(())
}

#[tauri::command]
pub fn maintenance_get_deleted_results(
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<Vec<DeletedPostInfo>, String> {
    let res = state.deleted_results.lock().map_err(|_| "Lock poisoned")?;
    Ok(res.clone())
}

// ── Metadata Update ───────────────────────────────────────────

#[tauri::command]
pub fn maintenance_metadata_update_status(
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<MaintenanceProgress, String> {
    Ok(state.metadata_update.lock().map_err(|_| "Lock poisoned")?.clone())
}

#[tauri::command]
pub fn maintenance_start_metadata_update(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    let job_id = {
        let mut st = state.metadata_update.lock().map_err(|_| "Lock poisoned")?;
        if st.running { return Err("Already running".into()); }
        state.metadata_cancel.store(false, Ordering::SeqCst);
        let (job_id, waiting_for) = state.enqueue_job(&app, "metadata_update", "Update Metadata")?;
        let msg = match waiting_for {
            Some(active) => format!("Queued (waiting for {})...", active),
            None => "Starting...".into(),
        };
        *st = MaintenanceProgress { running: true, current: 0, total: 0, message: msg, started_at: Some(Utc::now().to_rfc3339()) };
        job_id
    };

    let state2 = state.inner().clone();
    let app2 = app.clone();
    let cancel_flag = state.metadata_cancel.clone();

    std::thread::spawn(move || {
        let Some(_turn_guard) = state2.acquire_turn(&app2, job_id) else {
            if let Ok(mut st) = state2.metadata_update.lock() {
                st.running = false;
                st.message = "Cancelled while queued.".into();
            }
            return;
        };
        if let Ok(mut st) = state2.metadata_update.lock() {
            st.started_at = Some(Utc::now().to_rfc3339());
        }
        let result: Result<(), String> = (|| {
            let root = get_root(&app2)?;
            let mut conn = db::open(&library::db_path(&root))?;
            conn.busy_timeout(std::time::Duration::from_secs(30)).map_err(|e| e.to_string())?;

            // Collect (item_id, source_id) pairs — scope the statement borrow
            let all_items: Vec<(i64, i64)> = {
                let mut stmt = conn.prepare(
                    "SELECT item_id, source_id FROM items WHERE source = 'e621' AND trashed_at IS NULL"
                ).map_err(|e| e.to_string())?;

                let result = stmt.query_map([], |row| {
                        let item_id: i64 = row.get(0)?;
                        let sid: String = row.get(1)?;
                        Ok((item_id, sid.parse::<i64>().unwrap_or(0)))
                    })
                    .map_err(|e| e.to_string())?
                    .filter_map(|r| r.ok())
                    .filter(|(_, sid)| *sid > 0)
                    .collect();
                result
            };

            let total = all_items.len() as u32;
            {
                let mut st = state2.metadata_update.lock().map_err(|_| "Lock poisoned")?;
                st.total = total;
                st.message = format!("Updating {} posts...", total);
            }

            if total == 0 {
                let mut st = state2.metadata_update.lock().map_err(|_| "Lock poisoned")?;
                st.running = false;
                st.message = "No e621 posts to update.".into();
                return Ok(());
            }

            let (username, api_key) = load_e621_creds()?;
            let client = reqwest::blocking::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(30))
                .build()
                .map_err(|e| e.to_string())?;
            let mut updated = 0u32;
            let mut checked = 0u32;
            let mut errors = 0u32;

            // Build a lookup: e621_source_id → item_id
            let id_map: std::collections::HashMap<i64, i64> = all_items.iter()
                .map(|(item_id, sid)| (*sid, *item_id))
                .collect();

            let source_ids: Vec<i64> = all_items.iter().map(|(_, sid)| *sid).collect();

            for chunk in source_ids.chunks(100) {
                let ids_str = chunk.iter()
                    .map(|id| id.to_string())
                    .collect::<Vec<_>>()
                    .join(",");

                let resp = client
                    .get("https://e621.net/posts.json")
                    .basic_auth(&username, Some(&api_key))
                    .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (maintenance)"))
                    .query(&[
                        ("tags", format!("id:{}", ids_str)),
                        ("limit", "320".to_string()),
                        ("mode", "extended".to_string()),
                    ])
                    .send();

                match resp {
                    Ok(r) if r.status().is_success() => {
                        if let Ok(json) = r.json::<serde_json::Value>() {
                            let posts = crate::e621::normalized_posts(&json);

                            let mut tx = conn.transaction().map_err(|e| e.to_string())?;

                            for post in &posts {
                                let post_id = post.get("id").and_then(|i| i.as_i64()).unwrap_or(0);
                                let item_id = match id_map.get(&post_id) {
                                    Some(id) => *id,
                                    None => continue,
                                };

                                let score_total = post.get("score")
                                    .and_then(|s| s.get("total"))
                                    .and_then(|t| t.as_i64());
                                let fav_count = post.get("fav_count").and_then(|f| f.as_i64());
                                let rating = post.get("rating")
                                    .and_then(|r| r.as_str())
                                    .map(|s| s.to_string());
                                let (parent_id, children) = crate::e621::extract_relationships(post);
                                let children_json = serde_json::to_string(&children).unwrap_or_else(|_| "[]".into());

                                let mut sp = match tx.savepoint() {
                                    Ok(sp) => sp,
                                    Err(e) => {
                                        eprintln!("[maintenance] savepoint error for {}: {}", post_id, e);
                                        errors += 1;
                                        continue;
                                    }
                                };

                                // Update item fields (COALESCE rating so missing rating never nulls existing value)
                                sp.execute(
                                    "UPDATE items SET score_total=?, fav_count=?, rating=COALESCE(?, rating), parent_id=?, children_json=? WHERE item_id=?",
                                    params![score_total, fav_count, rating, parent_id, children_json, item_id],
                                ).ok();

                                // Parse tags
                                let tags_obj = post.get("tags").cloned()
                                    .unwrap_or(serde_json::Value::Null);

                                let vec_from = |k: &str| -> Vec<String> {
                                    tags_obj.get(k)
                                        .and_then(|v| v.as_array())
                                        .map(|a| a.iter()
                                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                            .collect())
                                        .unwrap_or_default()
                                };

                                let tags = E621Tags {
                                    general: vec_from("general"),
                                    species: vec_from("species"),
                                    character: vec_from("character"),
                                    artist: vec_from("artist"),
                                    meta: vec_from("meta"),
                                    lore: vec_from("lore"),
                                    copyright: vec_from("copyright"),
                                };

                                // Replace tags atomically inside this post's savepoint
                                if let Err(e) = sp
                                    .execute("DELETE FROM item_tags WHERE item_id=?", [item_id])
                                    .map_err(|e| e.to_string())
                                    .and_then(|_| insert_tags_for_item(&sp, item_id, &tags))
                                {
                                    eprintln!("[maintenance] tag insert error for {}: {}", post_id, e);
                                    let _ = sp.rollback();
                                    errors += 1;
                                    continue;
                                }

                                // Update primary artist
                                let primary_artist = sanitize_slug(&pick_primary_artist(&tags.artist));
                                sp.execute(
                                    "UPDATE items SET primary_artist=? WHERE item_id=?",
                                    params![primary_artist, item_id],
                                ).ok();

                                // Update sources
                                let sources: Vec<String> = post.get("sources")
                                    .and_then(|s| s.as_array())
                                    .map(|arr| arr.iter()
                                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                                        .collect())
                                    .unwrap_or_default();

                                sp.execute("DELETE FROM item_sources WHERE item_id=?", [item_id]).ok();
                                for url in &sources {
                                    if let Ok(sid) = upsert_source(&sp, url) {
                                        sp.execute(
                                            "INSERT OR IGNORE INTO item_sources(item_id, source_row_id) VALUES(?,?)",
                                            params![item_id, sid],
                                        ).ok();
                                    }
                                }

                                if sp.commit().is_ok() {
                                    updated += 1;
                                } else {
                                    errors += 1;
                                }
                            }

                            tx.commit().map_err(|e| e.to_string())?;
                        }
                    }
                    _ => {
                        errors += chunk.len() as u32;
                    }
                }

                checked += chunk.len() as u32;
                {
                    let mut st = state2.metadata_update.lock().map_err(|_| "Lock poisoned")?;
                    st.current = checked;
                    st.message = format!("Updated {}/{}...", updated, total);
                }

                if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                    return Err("Cancelled by user.".into());
                }
            }

            {
                let mut st = state2.metadata_update.lock().map_err(|_| "Lock poisoned")?;
                st.running = false;
                st.current = total;
                st.message = format!(
                    "Done. Updated {} of {} posts.{}",
                    updated, total,
                    if errors > 0 { format!(" {} errors.", errors) } else { String::new() }
                );
            }

            Ok(())
        })();

        if let Err(e) = result {
            if let Ok(mut st) = state2.metadata_update.lock() {
                st.running = false;
                st.message = format!("Error: {}", e);
            }
        }
    });

    Ok(())
}

// ── FA → e621 Upgrade ─────────────────────────────────────────

#[tauri::command]
pub fn maintenance_fa_upgrade_status(
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<MaintenanceProgress, String> {
    Ok(state.fa_upgrade.lock().map_err(|_| "Lock poisoned")?.clone())
}

#[tauri::command]
pub fn maintenance_start_fa_upgrade(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    let job_id = {
        let mut st = state.fa_upgrade.lock().map_err(|_| "Lock poisoned")?;
        if st.running { return Err("Already running".into()); }
        state.fa_upgrade_cancel.store(false, Ordering::SeqCst);
        let (job_id, waiting_for) = state.enqueue_job(&app, "fa_upgrade", "Enrich from e621")?;
        let msg = match waiting_for {
            Some(active) => format!("Queued (waiting for {})...", active),
            None => "Starting...".into(),
        };
        *st = MaintenanceProgress { running: true, current: 0, total: 0, message: msg, started_at: Some(Utc::now().to_rfc3339()) };
        job_id
    };

    let state2 = state.inner().clone();
    let app2 = app.clone();
    let cancel_flag = state.fa_upgrade_cancel.clone();

    std::thread::spawn(move || {
        let Some(_turn_guard) = state2.acquire_turn(&app2, job_id) else {
            if let Ok(mut st) = state2.fa_upgrade.lock() {
                st.running = false;
                st.message = "Cancelled while queued.".into();
            }
            return;
        };
        if let Ok(mut st) = state2.fa_upgrade.lock() {
            st.started_at = Some(Utc::now().to_rfc3339());
        }
        let result: Result<(), String> = (|| {
            let root = get_root(&app2)?;
            let conn = db::open(&library::db_path(&root))?;

            // 1. Collect all non-e621 items with MD5 (FA + local)
            let mut stmt = conn.prepare(
                "SELECT item_id, source, source_id, md5, file_rel FROM items \
                 WHERE source != 'e621' AND md5 IS NOT NULL AND md5 != '' \
                 AND trashed_at IS NULL"
            ).map_err(|e| e.to_string())?;

            let candidates: Vec<(i64, String, String, String, String)> = stmt
                .query_map([], |row| Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                )))
                .map_err(|e| e.to_string())?
                .filter_map(|r| r.ok())
                .collect();

            let total = candidates.len() as u32;
            {
                let mut st = state2.fa_upgrade.lock().map_err(|_| "Lock poisoned")?;
                st.total = total;
                st.message = format!("Checking {} non-e621 posts...", total);
            }

            if total == 0 {
                let mut st = state2.fa_upgrade.lock().map_err(|_| "Lock poisoned")?;
                st.running = false;
                st.message = "No non-e621 posts to check.".into();
                return Ok(());
            }

            // 2. Collect known e621 MD5s for local fast-path dedup
            let mut e621_stmt = conn.prepare(
                "SELECT md5 FROM items WHERE source = 'e621' AND md5 IS NOT NULL AND md5 != '' AND trashed_at IS NULL"
            ).map_err(|e| e.to_string())?;

            let known_e621_md5s: std::collections::HashSet<String> = e621_stmt
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|e| e.to_string())?
                .filter_map(|r| r.ok())
                .collect();

            let (username, api_key) = load_e621_creds()?;
            let client = reqwest::blocking::Client::builder()
                .timeout(std::time::Duration::from_secs(120))
                .build()
                .map_err(|e| e.to_string())?;

            let mut enriched = 0u32;
            let mut upgraded_file = 0u32;
            let mut metadata_only = 0u32;
            let mut skipped = 0u32;
            let mut errors = 0u32;
            let mut checked = 0u32;

            for (item_id, _item_source, _source_id, md5, file_rel) in &candidates {
                if cancel_flag.load(Ordering::Relaxed) {
                    return Err("Cancelled by user.".into());
                }
                checked += 1;

                // Fast path: already have this MD5 as e621 item locally — skip
                if known_e621_md5s.contains(md5) {
                    skipped += 1;
                    update_enrich_progress(&state2, checked, total, enriched, skipped);
                    continue;
                }

                // ── Strategy 1: MD5 lookup (fast, exact match) ──
                let e621_post = match find_e621_by_md5(&client, &username, &api_key, md5) {
                    Ok(Some(post)) => Some(post),
                    Ok(None) => {
                        if cancel_flag.load(Ordering::Relaxed) {
                            return Err("Cancelled by user.".into());
                        }
                        // ── Strategy 2: IQDB visual search (slower, catches edits/recompression) ──
                        let local_path = root.join(file_rel);
                        match find_e621_by_iqdb(&client, &username, &api_key, &local_path, Some(&cancel_flag)) {
                            Ok(Some(post)) => Some(post),
                            Ok(None) => None,
                            Err(e) => {
                                eprintln!("[enrich] IQDB error for item {}: {}", item_id, e);
                                None
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("[enrich] MD5 lookup error for item {}: {}", item_id, e);
                        errors += 1;
                        update_enrich_progress(&state2, checked, total, enriched, skipped);
                        if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                            return Err("Cancelled by user.".into());
                        }
                        continue;
                    }
                };

                if cancel_flag.load(Ordering::Relaxed) {
                    return Err("Cancelled by user.".into());
                }

                let e621_post = match e621_post {
                    Some(p) => p,
                    None => {
                        skipped += 1;
                        update_enrich_progress(&state2, checked, total, enriched, skipped);
                        if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                            return Err("Cancelled by user.".into());
                        }
                        continue;
                    }
                };

                let e6_id = e621_post.get("id")
                    .and_then(|i| i.as_i64())
                    .unwrap_or(0);

                if e6_id == 0 {
                    skipped += 1;
                    update_enrich_progress(&state2, checked, total, enriched, skipped);
                    if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                        return Err("Cancelled by user.".into());
                    }
                    continue;
                }

                // ── Extract e621 metadata ──
                let tags_obj = e621_post.get("tags").cloned()
                    .unwrap_or(serde_json::Value::Null);
                let vec_from = |k: &str| -> Vec<String> {
                    tags_obj.get(k)
                        .and_then(|v| v.as_array())
                        .map(|a| a.iter()
                            .filter_map(|x| x.as_str().map(|s| s.to_string()))
                            .collect())
                        .unwrap_or_default()
                };

                let e6_tags = E621Tags {
                    general: vec_from("general"),
                    species: vec_from("species"),
                    character: vec_from("character"),
                    artist: vec_from("artist"),
                    meta: vec_from("meta"),
                    lore: vec_from("lore"),
                    copyright: vec_from("copyright"),
                };

                let e6_rating = e621_post.get("rating")
                    .and_then(|r| r.as_str())
                    .map(|s| s.to_string());
                let e6_fav_count = e621_post.get("fav_count").and_then(|f| f.as_i64());
                let e6_score = e621_post.get("score")
                    .and_then(|s| s.get("total"))
                    .and_then(|t| t.as_i64());
                let e6_created = e621_post.get("created_at")
                    .and_then(|c| c.as_str())
                    .map(|s| s.to_string());

                let e6_sources: Vec<String> = e621_post.get("sources")
                    .and_then(|s| s.as_array())
                    .map(|arr| arr.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string()))
                        .collect())
                    .unwrap_or_default();

                let primary_artist = sanitize_slug(&pick_primary_artist(&e6_tags.artist));

                // ── Check if e621 has a file (not deleted) ──
                let file_url = e621_post.get("file")
                    .and_then(|f| f.get("url"))
                    .and_then(|u| u.as_str())
                    .filter(|u| !u.is_empty())
                    .map(|s| s.to_string());
                let e6_width = e621_post.get("file")
                    .and_then(|f| f.get("width"))
                    .and_then(|w| w.as_i64())
                    .unwrap_or(0);
                let e6_height = e621_post.get("file")
                    .and_then(|f| f.get("height"))
                    .and_then(|h| h.as_i64())
                    .unwrap_or(0);
                let e6_ext = e621_post.get("file")
                    .and_then(|f| f.get("ext"))
                    .and_then(|e| e.as_str())
                    .unwrap_or("jpg")
                    .to_string();
                let e6_file_md5 = e621_post.get("file")
                    .and_then(|f| f.get("md5"))
                    .and_then(|m| m.as_str())
                    .map(|s| s.to_string());
                let e6_resolution = e6_width * e6_height;

                // ── Get local file resolution ──
                let local_path = root.join(file_rel);
                let local_resolution = get_image_resolution(&local_path);
                let same_md5 = e6_file_md5.as_deref() == Some(md5.as_str());

                // Only replace the local file if we actually measured its image resolution (> 0),
                // the e621 version is strictly higher resolution, and it's not already the identical MD5.
                let should_replace_file = file_url.is_some()
                    && !same_md5
                    && local_resolution > 0
                    && e6_resolution > local_resolution;

                if should_replace_file {
                    // ── Download higher-res e621 file & replace ──
                    let file_url_str = file_url.as_ref().unwrap();
                    let now = chrono::Local::now().to_rfc3339();
                    let e6_pools: Vec<i64> = e621_post
                        .get("pools")
                        .and_then(|p| p.as_array())
                        .map(|arr| arr.iter().filter_map(|v| v.as_i64()).collect())
                        .unwrap_or_default();

                    // Trash current item first so MD5 dedup doesn't block
                    conn.execute(
                        "UPDATE items SET trashed_at = ? WHERE item_id = ?",
                        params![now, item_id],
                    ).ok();

                    let (parent_id, children) = crate::e621::extract_relationships(&e621_post);
                    let post_input = E621PostInput {
                        id: e6_id,
                        file_url: file_url_str.clone(),
                        file_ext: e6_ext,
                        file_md5: e6_file_md5,
                        rating: e6_rating,
                        fav_count: e6_fav_count,
                        score_total: e6_score,
                        created_at: e6_created,
                        sources: e6_sources,
                        tags: e6_tags,
                        pools: e6_pools,
                        parent_id,
                        children,
                    };

                    match download_and_insert_e621_post(&app2, &client, &post_input, Some(&cancel_flag)) {
                        Ok(_) => {
                            upgraded_file += 1;
                            enriched += 1;
                        }
                        Err(e) => {
                            // Download failed — restore original item
                            conn.execute(
                                "UPDATE items SET trashed_at = NULL WHERE item_id = ?",
                                params![item_id],
                            ).ok();
                            eprintln!("[enrich] file upgrade failed for e621#{}: {}", e6_id, e);
                            errors += 1;
                        }
                    }
                } else {
                    // ── Metadata-only enrichment (keep local file) ──
                    let enrich_result: Result<(), String> = (|| {
                        // Update item metadata fields
                        conn.execute(
                            "UPDATE items SET rating = COALESCE(?, rating), \
                             fav_count = COALESCE(?, fav_count), \
                             score_total = COALESCE(?, score_total), \
                             primary_artist = ? \
                             WHERE item_id = ?",
                            params![
                                e6_rating,
                                e6_fav_count,
                                e6_score,
                                primary_artist,
                                item_id
                            ],
                        ).map_err(|e| e.to_string())?;

                        // Replace tags with e621's categorized tags
                        conn.execute(
                            "DELETE FROM item_tags WHERE item_id = ?",
                            [item_id],
                        ).map_err(|e| e.to_string())?;
                        insert_tags_for_item(&conn, *item_id, &e6_tags)?;

                        // Add e621 post link as source
                        let e6_post_url = format!("https://e621.net/posts/{}", e6_id);
                        let sid = upsert_source(&conn, &e6_post_url)?;
                        conn.execute(
                            "INSERT OR IGNORE INTO item_sources(item_id, source_row_id) VALUES(?,?)",
                            params![item_id, sid],
                        ).map_err(|e| e.to_string())?;

                        // Add e621's source links
                        for url in &e6_sources {
                            let sid = upsert_source(&conn, url)?;
                            conn.execute(
                                "INSERT OR IGNORE INTO item_sources(item_id, source_row_id) VALUES(?,?)",
                                params![item_id, sid],
                            ).map_err(|e| e.to_string())?;
                        }

                        Ok(())
                    })();

                    match enrich_result {
                        Ok(_) => {
                            metadata_only += 1;
                            enriched += 1;
                        }
                        Err(e) => {
                            eprintln!("[enrich] metadata update failed for item {}: {}", item_id, e);
                            errors += 1;
                        }
                    }
                }

                update_enrich_progress(&state2, checked, total, enriched, skipped);
                if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                    return Err("Cancelled by user.".into());
                }
            }

            {
                let mut st = state2.fa_upgrade.lock().map_err(|_| "Lock poisoned")?;
                st.running = false;
                st.current = total;
                st.message = format!(
                    "Done. {} enriched ({} file upgrades, {} metadata-only), {} not on e621, {} errors.",
                    enriched, upgraded_file, metadata_only, skipped, errors
                );
            }

            Ok(())
        })();

        if let Err(e) = result {
            if let Ok(mut st) = state2.fa_upgrade.lock() {
                st.running = false;
                st.message = format!("Error: {}", e);
            }
        }
    });

    Ok(())
}

/// Look up an e621 post by MD5 hash. Returns the post JSON if found.
fn find_e621_by_md5(
    client: &reqwest::blocking::Client,
    username: &str,
    api_key: &str,
    md5: &str,
) -> Result<Option<serde_json::Value>, String> {
    let resp = client
        .get("https://e621.net/posts.json")
        .basic_auth(username, Some(api_key))
        .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (maintenance)"))
        .query(&[
            ("tags", format!("md5:{}", md5)),
            ("limit", "1".to_string()),
            ("mode", "extended".to_string()),
        ])
        .send()
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Err(format!("e621 MD5 lookup HTTP {}", resp.status()));
    }

    let json: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
    Ok(crate::e621::normalized_posts(&json).into_iter().next())
}

/// Look up an e621 post by visual similarity using IQDB.
/// Uploads the local file and returns the best match if similarity is high enough.
fn find_e621_by_iqdb(
    client: &reqwest::blocking::Client,
    username: &str,
    api_key: &str,
    file_path: &std::path::Path,
    cancel_flag: Option<&AtomicBool>,
) -> Result<Option<serde_json::Value>, String> {
    if !file_path.exists() {
        return Ok(None);
    }

    let ext = file_path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    // IQDB only works with images, not video
    if ["mp4", "webm", "gif"].contains(&ext.as_str()) {
        return Ok(None);
    }

    // Read the file
    let file_bytes = fs::read(file_path).map_err(|e| e.to_string())?;

    // Determine MIME type
    let mime_type = match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "avif" => "image/avif",
        _ => "application/octet-stream",
    };

    let file_name = file_path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("image.jpg")
        .to_string();

    // Build multipart form
    let part = reqwest::blocking::multipart::Part::bytes(file_bytes)
        .file_name(file_name)
        .mime_str(mime_type)
        .map_err(|e| e.to_string())?;

    let form = reqwest::blocking::multipart::Form::new()
        .part("file", part);

    // Rate limit before IQDB request (interruptible on cancel)
    if let Some(cf) = cancel_flag {
        if sleep_interruptible(std::time::Duration::from_millis(1500), cf) {
            return Ok(None);
        }
    } else {
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }

    let resp = client
        .post("https://e621.net/iqdb_queries.json")
        .basic_auth(username, Some(api_key))
        .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (maintenance)"))
        .multipart(form)
        .send()
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        // IQDB can return 422 for unsupported formats or too-small images
        if resp.status().as_u16() == 422 {
            return Ok(None);
        }
        return Err(format!("IQDB HTTP {}", resp.status()));
    }

    let json: serde_json::Value = resp.json().map_err(|e| e.to_string())?;

    // The IQDB response is an array of matches.
    // Each match has: { "post": { ... }, "score": float }
    // Higher score = more similar. We want score >= ~90% for a confident match.
    let matches = json.as_array().cloned().unwrap_or_default();

    for m in &matches {
        let score = m.get("score")
            .and_then(|s| s.as_f64())
            .unwrap_or(0.0);

        // Only accept high-confidence matches (90%+)
        if score < 90.0 {
            continue;
        }

        if let Some(post) = m.get("post") {
            let post_id = post.get("id").and_then(|i| i.as_i64()).unwrap_or(0);
            if post_id == 0 {
                continue;
            }

            // IQDB returns a minimal post object — we need the full post data.
            // Fetch the complete post from the API.
            if let Some(cf) = cancel_flag {
                if sleep_interruptible(std::time::Duration::from_millis(500), cf) {
                    return Ok(None);
                }
            } else {
                std::thread::sleep(std::time::Duration::from_millis(500));
            }

            let full_post = find_e621_by_id(client, username, api_key, post_id)?;
            if let Some(fp) = full_post {
                return Ok(Some(fp));
            }
        }
    }

    Ok(None)
}

/// Fetch a single e621 post by ID. Returns the full post JSON.
fn find_e621_by_id(
    client: &reqwest::blocking::Client,
    username: &str,
    api_key: &str,
    post_id: i64,
) -> Result<Option<serde_json::Value>, String> {
    let resp = client
        .get("https://e621.net/posts.json")
        .basic_auth(username, Some(api_key))
        .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (maintenance)"))
        .query(&[
            ("tags", format!("id:{}", post_id)),
            ("limit", "1".to_string()),
            ("mode", "extended".to_string()),
        ])
        .send()
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Err(format!("e621 post fetch HTTP {}", resp.status()));
    }

    let json: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
    Ok(crate::e621::normalized_posts(&json).into_iter().next())
}

fn update_enrich_progress(
    state: &Arc<MaintenanceState>,
    checked: u32,
    total: u32,
    enriched: u32,
    skipped: u32,
) {
    if let Ok(mut st) = state.fa_upgrade.lock() {
        st.current = checked;
        st.message = format!(
            "Checked {}/{}... {} enriched, {} skipped",
            checked, total, enriched, skipped
        );
    }
}

fn get_image_resolution(path: &std::path::Path) -> i64 {
    if !path.exists() {
        return 0;
    }
    let ext = path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    // Skip videos — can't easily compare resolution
    if ["mp4", "webm"].contains(&ext.as_str()) {
        return 0;
    }

    match image::image_dimensions(path) {
        Ok((w, h)) => (w as i64) * (h as i64),
        Err(_) => 0,
    }
}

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

// ── Library Health & Integrity Check ──────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct MissingFileInfo {
    pub item_id: i64,
    pub source_id: String,
    pub file_rel: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct LibraryHealthReport {
    pub db_integrity_ok: bool,
    pub db_integrity_message: String,
    pub total_items: u64,
    pub trashed_items: u64,
    pub missing_files_count: u64,
    pub missing_files_sample: Vec<MissingFileInfo>,
    pub orphaned_files_count: u64,
    pub orphaned_bytes: u64,
    pub missing_thumbs_count: u64,
    pub duplicate_md5_groups: u64,
    pub duplicate_extra_files: u64,
    pub thumb_cache_bytes: u64,
    pub remote_cache_bytes: u64,
}

pub(super) fn compute_library_health(
    conn: &Connection,
    root: &std::path::Path,
) -> Result<LibraryHealthReport, String> {
    let integrity_msg: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap_or_else(|e| format!("Integrity check error: {e}"));
    let db_integrity_ok = integrity_msg.eq_ignore_ascii_case("ok");

    let mut items_stmt = conn
        .prepare("SELECT item_id, source_id, file_rel, trashed_at FROM items")
        .map_err(|e| e.to_string())?;
    let rows: Vec<(i64, String, String, Option<String>)> = items_stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();
    drop(items_stmt);

    let (duplicate_md5_groups, duplicate_extra_files): (u64, u64) = conn
        .query_row(
            "SELECT COUNT(*), COALESCE(SUM(c - 1), 0) FROM (SELECT COUNT(*) AS c FROM items WHERE trashed_at IS NULL AND md5 IS NOT NULL AND md5 != '' GROUP BY md5 HAVING c > 1)",
            [],
            |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, i64>(1)? as u64)),
        )
        .unwrap_or((0, 0));

    let mut total_items = 0u64;
    let mut trashed_items = 0u64;
    let mut missing_files_count = 0u64;
    let mut missing_files_sample = Vec::new();
    let mut missing_thumbs_count = 0u64;
    let mut tracked_rels = std::collections::HashSet::with_capacity(rows.len());

    let thumb_cache_dir = root.join(".cache").join("thumbs");
    for (item_id, source_id, file_rel, trashed_at) in rows {
        let norm_rel = file_rel.replace('\\', "/");
        tracked_rels.insert(norm_rel.clone());

        let is_trashed = trashed_at.is_some();
        if is_trashed {
            trashed_items += 1;
        } else {
            total_items += 1;
        }

        let abs = root.join(&norm_rel);
        if !abs.is_file() {
            missing_files_count += 1;
            if missing_files_sample.len() < 30 {
                missing_files_sample.push(MissingFileInfo {
                    item_id,
                    source_id,
                    file_rel: norm_rel,
                });
            }
        } else if !is_trashed && existing_thumb_abs(&thumb_cache_dir, &norm_rel).is_none() {
            missing_thumbs_count += 1;
        }
    }

    // Walk media/ to detect orphaned files not referenced in db.sqlite
    let mut orphaned_files_count = 0u64;
    let mut orphaned_bytes = 0u64;
    let media_dir = root.join("media");
    if let Ok(entries) = fs::read_dir(&media_dir) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    let rel = format!("media/{}", name);
                    if !tracked_rels.contains(&rel) {
                        orphaned_files_count += 1;
                        orphaned_bytes = orphaned_bytes.saturating_add(meta.len());
                    }
                }
            }
        }
    }

    let thumb_cache_bytes = dir_size_bytes(&thumb_cache_dir);
    let remote_cache_bytes = dir_size_bytes(&root.join(".cache").join("remote_media"));

    Ok(LibraryHealthReport {
        db_integrity_ok,
        db_integrity_message: integrity_msg,
        total_items,
        trashed_items,
        missing_files_count,
        missing_files_sample,
        orphaned_files_count,
        orphaned_bytes,
        missing_thumbs_count,
        duplicate_md5_groups,
        duplicate_extra_files,
        thumb_cache_bytes,
        remote_cache_bytes,
    })
}

#[tauri::command]
pub async fn run_library_health_check(app: AppHandle) -> Result<LibraryHealthReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (root, conn) = open_reader_for_app(&app)?;
        compute_library_health(&conn, &root)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn optimize_library_database(app: AppHandle) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = get_root(&app)?;
        let conn = db::open(&library::db_path(&root))?;
        conn.execute_batch("PRAGMA optimize; VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(|e| format!("Database optimization failed: {e}"))?;
        Ok("Database optimized and compacted.".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn clear_media_caches(
    app: AppHandle,
    clear_thumbs: bool,
    clear_remote: bool,
) -> Result<u64, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = get_root(&app)?;
        let mut freed = 0u64;
        let targets: &[(&str, bool)] = &[("thumbs", clear_thumbs), ("remote_media", clear_remote)];
        for (sub, enabled) in targets {
            if !enabled {
                continue;
            }
            let dir = root.join(".cache").join(sub);
            if let Ok(entries) = fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    if let Ok(meta) = entry.metadata() {
                        if meta.is_file() && fs::remove_file(entry.path()).is_ok() {
                            freed = freed.saturating_add(meta.len());
                        }
                    }
                }
            }
        }
        Ok(freed)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ── Health Check Repair Actions (Missing Files & Orphaned Media) ──

#[tauri::command]
pub fn maintenance_health_repair_status(
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<MaintenanceProgress, String> {
    Ok(state.health_repair.lock().map_err(|_| "Lock poisoned")?.clone())
}

#[tauri::command]
pub fn maintenance_cancel_health_repair(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    state.health_repair_cancel.store(true, Ordering::SeqCst);
    state.cancel_queued_by_kind(Some(&app), "repair_missing");
    state.cancel_queued_by_kind(Some(&app), "orphan_import");
    Ok(())
}

#[tauri::command]
pub fn maintenance_start_repair_missing(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    let job_id = {
        let mut prog = state.health_repair.lock().map_err(|_| "Lock poisoned")?;
        if prog.running {
            return Err("A library repair task is already running.".into());
        }
        state.health_repair_cancel.store(false, Ordering::SeqCst);
        let (job_id, waiting_for) = state.enqueue_job(&app, "repair_missing", "Re-download Missing Files")?;
        let msg = match waiting_for {
            Some(active) => format!("Queued (waiting for {})...", active),
            None => "Scanning for missing files...".into(),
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
    let cancel_flag = state.health_repair_cancel.clone();

    std::thread::spawn(move || {
        let emit_progress = |p: &MaintenanceProgress| {
            let _ = app2.emit("health-repair-progress", p);
        };

        let Some(_turn_guard) = state2.acquire_turn(&app2, job_id) else {
            if let Ok(mut p) = state2.health_repair.lock() {
                p.running = false;
                p.message = "Cancelled while queued.".into();
                emit_progress(&p);
            }
            return;
        };
        if let Ok(mut p) = state2.health_repair.lock() {
            p.started_at = Some(Utc::now().to_rfc3339());
            p.message = "Scanning for missing files...".into();
            emit_progress(&p);
        }

        let run_result: Result<String, String> = (|| {
            let (root, conn) = open_reader_for_app(&app2)?;
            let mut stmt = conn
                .prepare("SELECT item_id, source, source_id, file_rel FROM items")
                .map_err(|e| e.to_string())?;
            let missing: Vec<(i64, String, String, String)> = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                    ))
                })
                .map_err(|e| e.to_string())?
                .filter_map(Result::ok)
                .filter(|(_, _, _, rel)| !root.join(rel.replace('\\', "/")).is_file())
                .collect();
            drop(stmt);
            drop(conn);

            let total = missing.len() as u32;
            if total == 0 {
                return Ok("No missing files found.".to_string());
            }

            let has_e621_missing = missing.iter().any(|(_, src, _, _)| src == "e621");
            let creds = if has_e621_missing {
                Some(load_e621_creds()?)
            } else {
                None
            };

            let client = reqwest::blocking::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(60))
                .build()
                .map_err(|e| e.to_string())?;

            let tmp_dir = root.join(".cache").join("tmp");
            fs::create_dir_all(&tmp_dir).map_err(|e| e.to_string())?;

            let mut restored = 0u32;
            let mut deleted_online = 0u32;
            let mut local_unrecoverable = 0u32;
            let mut failed = 0u32;
            let mut cancelled = false;

            for (idx, (item_id, source, source_id, file_rel)) in missing.into_iter().enumerate() {
                if cancel_flag.load(Ordering::Relaxed) {
                    cancelled = true;
                    break;
                }

                let cur = (idx + 1) as u32;
                if let Ok(mut p) = state2.health_repair.lock() {
                    p.current = cur;
                    p.total = total;
                    p.message = format!("Repairing {}/{} (#{})...", cur, total, source_id);
                    emit_progress(&p);
                }

                if source != "e621" {
                    local_unrecoverable += 1;
                    continue;
                }
                let Ok(post_id) = source_id.parse::<i64>() else {
                    local_unrecoverable += 1;
                    continue;
                };
                let Some((ref username, ref api_key)) = creds else {
                    failed += 1;
                    continue;
                };

                let post_opt = match find_e621_by_id(&client, username, api_key, post_id) {
                    Ok(v) => v,
                    Err(_) => {
                        failed += 1;
                        if sleep_interruptible(std::time::Duration::from_millis(750), &cancel_flag) {
                            cancelled = true;
                            break;
                        }
                        continue;
                    }
                };

                let Some(post) = post_opt else {
                    deleted_online += 1;
                    if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                        cancelled = true;
                        break;
                    }
                    continue;
                };

                let file_url = post
                    .get("file")
                    .and_then(|f| f.get("url"))
                    .and_then(|u| u.as_str())
                    .map(|s| s.to_string());
                let Some(url) = file_url else {
                    deleted_online += 1;
                    if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                        cancelled = true;
                        break;
                    }
                    continue;
                };

                let norm_rel = file_rel.replace('\\', "/");
                let dest_path = root.join(&norm_rel);
                if let Some(parent) = dest_path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let tmp_path = tmp_dir.join(format!("repair_{}_{}.part", item_id, std::process::id()));

                let dl_ok: Result<(), String> = (|| {
                    let mut resp = client
                        .get(&url)
                        .header(
                            "User-Agent",
                            concat!("TailBurrow/", env!("CARGO_PKG_VERSION"), " (health-repair)"),
                        )
                        .send()
                        .map_err(|e| e.to_string())?;
                    if !resp.status().is_success() {
                        return Err(format!("HTTP {}", resp.status()));
                    }
                    let mut out = fs::File::create(&tmp_path).map_err(|e| e.to_string())?;
                    let mut buf = [0u8; 64 * 1024];
                    loop {
                        if cancel_flag.load(Ordering::Relaxed) {
                            return Err("cancelled".into());
                        }
                        let n = resp.read(&mut buf).map_err(|e| e.to_string())?;
                        if n == 0 {
                            break;
                        }
                        out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
                    }
                    out.flush().map_err(|e| e.to_string())?;
                    fs::rename(&tmp_path, &dest_path).map_err(|e| e.to_string())?;
                    Ok(())
                })();

                match dl_ok {
                    Ok(()) => {
                        let _ = generate_thumbnail_sync(&root, &norm_rel);
                        restored += 1;
                    }
                    Err(e) if e == "cancelled" => {
                        let _ = fs::remove_file(&tmp_path);
                        cancelled = true;
                        break;
                    }
                    Err(_) => {
                        let _ = fs::remove_file(&tmp_path);
                        failed += 1;
                    }
                }

                if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                    cancelled = true;
                    break;
                }
            }

            let mut parts = vec![format!("Restored {} of {} missing files", restored, total)];
            if deleted_online > 0 {
                parts.push(format!("{} deleted/blocked on e621", deleted_online));
            }
            if local_unrecoverable > 0 {
                parts.push(format!("{} missing local files", local_unrecoverable));
            }
            if failed > 0 {
                parts.push(format!("{} download errors", failed));
            }
            if cancelled {
                parts.push("cancelled".into());
            }
            Ok(format!("{}.", parts.join(" • ")))
        })();

        if let Ok(mut p) = state2.health_repair.lock() {
            p.running = false;
            match run_result {
                Ok(msg) => p.message = msg,
                Err(e) => p.message = format!("Repair failed: {}", e),
            }
            emit_progress(&p);
        }
    });

    Ok(())
}

#[tauri::command]
pub async fn remove_missing_db_entries(app: AppHandle) -> Result<u32, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = get_root(&app)?;
        let mut conn = db::open(&library::db_path(&root))?;
        let missing_ids: Vec<i64> = {
            let mut stmt = conn
                .prepare("SELECT item_id, file_rel FROM items")
                .map_err(|e| e.to_string())?;
            let ids = stmt
                .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
                .map_err(|e| e.to_string())?
                .filter_map(Result::ok)
                .filter(|(_, rel)| !root.join(rel.replace('\\', "/")).is_file())
                .map(|(id, _)| id)
                .collect();
            ids
        };

        if missing_ids.is_empty() {
            return Ok(0);
        }

        let tx = conn.transaction().map_err(|e| e.to_string())?;
        for id in &missing_ids {
            tx.execute("DELETE FROM items WHERE item_id = ?1", params![id])
                .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(missing_ids.len() as u32)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn maintenance_start_orphan_import(
    app: AppHandle,
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<(), String> {
    let job_id = {
        let mut prog = state.health_repair.lock().map_err(|_| "Lock poisoned")?;
        if prog.running {
            return Err("A library repair task is already running.".into());
        }
        state.health_repair_cancel.store(false, Ordering::SeqCst);
        let (job_id, waiting_for) = state.enqueue_job(&app, "orphan_import", "Match & Import Orphans")?;
        let msg = match waiting_for {
            Some(active) => format!("Queued (waiting for {})...", active),
            None => "Scanning media/ for orphaned files...".into(),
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
    let cancel_flag = state.health_repair_cancel.clone();

    std::thread::spawn(move || {
        let emit_progress = |p: &MaintenanceProgress| {
            let _ = app2.emit("health-repair-progress", p);
        };

        let Some(_turn_guard) = state2.acquire_turn(&app2, job_id) else {
            if let Ok(mut p) = state2.health_repair.lock() {
                p.running = false;
                p.message = "Cancelled while queued.".into();
                emit_progress(&p);
            }
            return;
        };
        if let Ok(mut p) = state2.health_repair.lock() {
            p.started_at = Some(Utc::now().to_rfc3339());
            p.message = "Scanning media/ for orphaned files...".into();
            emit_progress(&p);
        }

        let run_result: Result<String, String> = (|| {
            let (root, conn) = open_reader_for_app(&app2)?;
            let tracked_rels: std::collections::HashSet<String> = {
                let mut stmt = conn
                    .prepare("SELECT file_rel FROM items")
                    .map_err(|e| e.to_string())?;
                let set = stmt
                    .query_map([], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?
                    .filter_map(Result::ok)
                    .map(|s| s.replace('\\', "/"))
                    .collect();
                set
            };
            drop(conn);

            let media_dir = root.join("media");
            let mut orphans: Vec<(String, PathBuf)> = Vec::new();
            if let Ok(entries) = fs::read_dir(&media_dir) {
                for entry in entries.flatten() {
                    if let Ok(meta) = entry.metadata() {
                        if meta.is_file() {
                            let name = entry.file_name().to_string_lossy().to_string();
                            let rel = format!("media/{}", name);
                            if !tracked_rels.contains(&rel) {
                                orphans.push((rel, entry.path()));
                            }
                        }
                    }
                }
            }

            let total = orphans.len() as u32;
            if total == 0 {
                return Ok("No orphaned files found.".to_string());
            }

            let creds = load_e621_creds().ok();
            let client = reqwest::blocking::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(45))
                .build()
                .map_err(|e| e.to_string())?;

            let mut matched_e621 = 0u32;
            let mut imported_local = 0u32;
            let mut skipped_dup_md5 = 0u32;
            let mut errors = 0u32;
            let mut cancelled = false;
            let mut discovered_pools: std::collections::HashSet<i64> = std::collections::HashSet::new();

            for (idx, (rel, abs_path)) in orphans.into_iter().enumerate() {
                if cancel_flag.load(Ordering::Relaxed) {
                    cancelled = true;
                    break;
                }

                let cur = (idx + 1) as u32;
                let fname = abs_path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&rel)
                    .to_string();
                if let Ok(mut p) = state2.health_repair.lock() {
                    p.current = cur;
                    p.total = total;
                    p.message = format!("Matching orphan {}/{}: {}", cur, total, fname);
                    emit_progress(&p);
                }

                let bytes = match fs::read(&abs_path) {
                    Ok(b) => b,
                    Err(_) => {
                        errors += 1;
                        continue;
                    }
                };
                let md5_hex = format!("{:x}", md5::compute(&bytes));
                let ext = abs_path
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_lowercase();

                // Check if MD5 already exists in DB (avoid inserting duplicate rows)
                let mut conn = db::open(&library::db_path(&root))?;
                let md5_exists: i64 = conn
                    .query_row(
                        "SELECT COUNT(*) FROM items WHERE md5 = ?1 AND trashed_at IS NULL",
                        params![&md5_hex],
                        |r| r.get(0),
                    )
                    .unwrap_or(0);
                if md5_exists > 0 {
                    skipped_dup_md5 += 1;
                    continue;
                }

                // Try matching on e621: 1) exact MD5 lookup, 2) IQDB reverse image search
                let mut matched_post: Option<serde_json::Value> = None;
                if let Some((ref username, ref api_key)) = creds {
                    if let Ok(Some(p)) = find_e621_by_md5(&client, username, api_key, &md5_hex) {
                        matched_post = Some(p);
                    } else if !cancel_flag.load(Ordering::Relaxed) {
                        if let Ok(Some(p)) = find_e621_by_iqdb(&client, username, api_key, &abs_path, Some(&cancel_flag)) {
                            matched_post = Some(p);
                        }
                    }
                    if sleep_interruptible(std::time::Duration::from_millis(500), &cancel_flag) {
                        cancelled = true;
                        break;
                    }
                }

                let added_at = Utc::now().to_rfc3339();

                if let Some(post) = matched_post {
                    let post_id = post.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
                    let id_exists: i64 = conn
                        .query_row(
                            "SELECT COUNT(*) FROM items WHERE source = 'e621' AND source_id = ?1",
                            params![post_id.to_string()],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);

                    if post_id > 0 && id_exists > 0 {
                        // This orphan matches an e621 post already tracked in items (active or trashed);
                        // NEVER fall through to insert it as a duplicate local Safe-rated item.
                        skipped_dup_md5 += 1;
                        continue;
                    }

                    if post_id > 0 && id_exists == 0 {
                        let tags_obj = post.get("tags").cloned().unwrap_or(serde_json::Value::Null);
                        let vec_from = |k: &str| -> Vec<String> {
                            tags_obj
                                .get(k)
                                .and_then(|v| v.as_array())
                                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                                .unwrap_or_default()
                        };
                        let tags = E621Tags {
                            general: vec_from("general"),
                            species: vec_from("species"),
                            character: vec_from("character"),
                            artist: vec_from("artist"),
                            meta: vec_from("meta"),
                            lore: vec_from("lore"),
                            copyright: vec_from("copyright"),
                        };
                        let primary_artist = sanitize_slug(&pick_primary_artist(&tags.artist));
                        let rating = post.get("rating").and_then(|v| v.as_str()).map(String::from);
                        let fav_count = post.get("fav_count").and_then(|v| v.as_i64());
                        let score_total = post
                            .get("score")
                            .and_then(|s| s.get("total"))
                            .and_then(|v| v.as_i64());
                        let created_at = post.get("created_at").and_then(|v| v.as_str()).map(String::from);
                        let remote_url = post
                            .get("file")
                            .and_then(|f| f.get("url"))
                            .and_then(|u| u.as_str())
                            .map(String::from);
                        let sources: Vec<String> = post
                            .get("sources")
                            .and_then(|s| s.as_array())
                            .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                            .unwrap_or_default();
                        let (parent_id, children) = crate::e621::extract_relationships(&post);
                        let children_json = serde_json::to_string(&children).unwrap_or_else(|_| "[]".into());

                        let tx = conn.transaction().map_err(|e| e.to_string())?;
                        tx.execute(
                            "INSERT INTO items(source, source_id, md5, remote_url, file_rel, ext, rating, fav_count, score_total, created_at, added_at, primary_artist, parent_id, children_json)
                             VALUES('e621', ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                            params![
                                post_id.to_string(),
                                &md5_hex,
                                remote_url,
                                &rel,
                                &ext,
                                rating,
                                fav_count,
                                score_total,
                                created_at,
                                &added_at,
                                primary_artist,
                                parent_id,
                                children_json,
                            ],
                        )
                        .map_err(|e| e.to_string())?;
                        let item_id = tx.last_insert_rowid();
                        insert_tags_for_item(&tx, item_id, &tags)?;
                        for u in &sources {
                            let sid = upsert_source(&tx, u)?;
                            tx.execute(
                                "INSERT OR IGNORE INTO item_sources(item_id, source_row_id) VALUES(?1, ?2)",
                                params![item_id, sid],
                            )
                            .map_err(|e| e.to_string())?;
                        }
                        if let Some(pools_arr) = post.get("pools").and_then(|v| v.as_array()) {
                            for pv in pools_arr {
                                if let Some(pid) = pv.as_i64() {
                                    discovered_pools.insert(pid);
                                    tx.execute(
                                        "INSERT OR IGNORE INTO post_pools(source_id, pool_id) VALUES(?1, ?2)",
                                        params![post_id.to_string(), pid],
                                    )
                                    .ok();
                                }
                            }
                        }
                        tx.execute(
                            "INSERT OR IGNORE INTO pool_scan_log(source_id) VALUES(?1)",
                            params![post_id.to_string()],
                        )
                        .ok();
                        tx.commit().map_err(|e| e.to_string())?;
                        let _ = generate_thumbnail_sync(&root, &rel);
                        matched_e621 += 1;
                        continue;
                    }
                }

                // Fallback: import unmatched orphan cleanly as a local library item
                let local_sid = format!("orphan_{}_{}", Utc::now().timestamp_millis(), idx);
                if conn
                    .execute(
                        "INSERT INTO items(source, source_id, md5, file_rel, ext, rating, added_at, primary_artist)
                         VALUES('local', ?1, ?2, ?3, ?4, 's', ?5, 'unknown_artist')",
                        params![local_sid, &md5_hex, &rel, &ext, &added_at],
                    )
                    .is_ok()
                {
                    let _ = generate_thumbnail_sync(&root, &rel);
                    imported_local += 1;
                } else {
                    errors += 1;
                }
            }

            if !cancelled && !discovered_pools.is_empty() {
                let mut pids: Vec<i64> = discovered_pools.into_iter().collect();
                pids.sort_unstable();
                let _ = tauri::async_runtime::block_on(sync_new_pools_to_cache(&app2, &pids));
            }

            let mut parts = vec![format!(
                "Processed {} orphans: {} matched on e621, {} imported locally",
                total, matched_e621, imported_local
            )];
            if skipped_dup_md5 > 0 {
                parts.push(format!("{} already in library (same MD5)", skipped_dup_md5));
            }
            if errors > 0 {
                parts.push(format!("{} errors", errors));
            }
            if cancelled {
                parts.push("cancelled".into());
            }
            Ok(format!("{}.", parts.join(" • ")))
        })();

        if let Ok(mut p) = state2.health_repair.lock() {
            p.running = false;
            match run_result {
                Ok(msg) => p.message = msg,
                Err(e) => p.message = format!("Orphan import failed: {}", e),
            }
            emit_progress(&p);
        }
    });

    Ok(())
}

