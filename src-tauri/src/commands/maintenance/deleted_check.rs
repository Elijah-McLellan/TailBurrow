//! Checks e621 favorites for deleted posts, extracts deletion reasons, and auto-tags them.

use crate::commands::*;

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

pub(in crate::commands) fn extract_deletion_reason(html: &str) -> String {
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
                if e == "Cancelled by user." || cancel_flag.load(Ordering::Relaxed) {
                    st.message = "Cancelled by user.".into();
                } else {
                    st.message = format!("Error: {}", e);
                }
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
pub fn maintenance_get_deleted_results(
    state: tauri::State<'_, Arc<MaintenanceState>>,
) -> Result<Vec<DeletedPostInfo>, String> {
    let res = state.deleted_results.lock().map_err(|_| "Lock poisoned")?;
    Ok(res.clone())
}

