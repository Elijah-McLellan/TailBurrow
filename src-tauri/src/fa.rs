//! Experimental FurAffinity scraper (feature-gated under `experimental-scrapers`).
use parking_lot::Mutex;
use serde::Serialize;
use std::sync::Arc;
#[cfg(not(feature = "experimental-scrapers"))]
use tauri::{AppHandle, Manager};

// --- Data Structures ---

#[derive(Serialize, Clone, Default)]
pub struct FASyncStatus {
    pub running: bool,
    pub scanned: u32,
    pub skipped_url: u32,
    pub skipped_md5: u32,
    pub imported: u32,
    pub upgraded: u32,
    pub errors: u32,
    pub current_message: String,
    pub last_error: Option<String>,
    pub started_at: Option<String>,
}

pub struct FAState {
    pub status: Arc<Mutex<FASyncStatus>>,
    pub should_cancel: Arc<Mutex<bool>>,
}

impl FAState {
    pub fn new() -> Self {
        Self {
            status: Arc::new(Mutex::new(FASyncStatus::default())),
            should_cancel: Arc::new(Mutex::new(false)),
        }
    }
}

impl Default for FAState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(not(feature = "experimental-scrapers"))]
pub async fn run_sync(app: AppHandle, _cookie_a: String, _cookie_b: String, _stop_after: u32) {
    let state = app.state::<FAState>();
    let mut s = state.status.lock();
    s.running = false;
    s.last_error = Some(
        "FurAffinity sync requires an experimental build (--features experimental-scrapers)."
            .to_string(),
    );
}

#[cfg(feature = "experimental-scrapers")]
pub use scraper::run_sync;

#[cfg(feature = "experimental-scrapers")]
mod scraper {
use super::{FAState, FASyncStatus};
use crate::{chrome, db, library};
use rusqlite::{params, Connection};
use serde::Deserialize;
use std::fs;
use std::io::Write;
use std::time::Duration;
use tauri::{AppHandle, Manager};

#[derive(Deserialize)]
#[allow(dead_code)]
struct E621File {
    url: Option<String>,
    ext: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct E621Tags {
    general: Vec<String>,
    artist: Vec<String>,
    copyright: Vec<String>,
    character: Vec<String>,
    species: Vec<String>,
    meta: Vec<String>,
    lore: Vec<String>,
}

#[derive(Deserialize)]
#[allow(dead_code)]
struct E621Post {
    id: i64,
    tags: E621Tags,
    file: E621File,
    rating: Option<String>,
    fav_count: Option<i64>,
    created_at: Option<String>,
}

// --- Helper Functions ---

fn check_db_exists(conn: &Connection, source: &str, id: &str) -> bool {
    let count: u32 = conn
        .query_row(
            "SELECT COUNT(*) FROM items WHERE source = ? AND source_id = ?",
            [source, id],
            |row| row.get(0),
        )
        .unwrap_or(0);
    count > 0
}

fn check_local_md5(conn: &Connection, hash: &str) -> bool {
    let count: u32 = conn
        .query_row(
            "SELECT COUNT(*) FROM items WHERE md5 = ?",
            [hash],
            |row| row.get(0),
        )
        .unwrap_or(0);
    count > 0
}

async fn check_e621_md5(client: &reqwest::Client, hash: &str) -> Option<E621Post> {
    let resp = client
        .get("https://e621.net/posts.json")
        .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION")))
        .query(&[
            ("tags", format!("md5:{}", hash)),
            ("limit", "1".to_string()),
            ("mode", "extended".to_string()),
        ])
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let json: serde_json::Value = resp.json().await.ok()?;
    let post = crate::e621::normalized_posts(&json).into_iter().next()?;
    serde_json::from_value(post).ok()
}

fn insert_typed_tags(
    tx: &rusqlite::Transaction,
    item_id: i64,
    tags: &[String],
    tag_type: &str,
) -> Result<(), String> {
    for tag in tags {
        let clean = tag.trim().to_lowercase();
        if clean.is_empty() {
            continue;
        }
        tx.execute(
            "INSERT OR IGNORE INTO tags (name, type) VALUES (?, ?)",
            params![&clean, tag_type],
        )
        .map_err(|e| e.to_string())?;

        let tag_id: i64 = tx
            .query_row(
                "SELECT tag_id FROM tags WHERE name = ?",
                [&clean],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;

        tx.execute(
            "INSERT OR IGNORE INTO item_tags (item_id, tag_id) VALUES (?, ?)",
            [item_id, tag_id],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn insert_source_link(
    tx: &rusqlite::Transaction,
    item_id: i64,
    url: &str,
) -> Result<(), String> {
    tx.execute(
        "INSERT OR IGNORE INTO sources (url) VALUES (?)",
        [url],
    )
    .map_err(|e| e.to_string())?;

    let source_row_id: i64 = tx
        .query_row(
            "SELECT source_row_id FROM sources WHERE url = ?",
            [url],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;

    tx.execute(
        "INSERT OR IGNORE INTO item_sources (item_id, source_row_id) VALUES (?, ?)",
        [item_id, source_row_id],
    )
    .map_err(|e| e.to_string())?;

    Ok(())
}

/// Stealth JS injected before navigation to hide automation and bypass Cloudflare.
/// Overrides navigator.webdriver, adds real-looking plugins, fixes chrome.runtime, etc.
const STEALTH_JS: &str = r#"
Object.defineProperty(navigator, 'webdriver', { get: () => undefined });
Object.defineProperty(navigator, 'plugins', { get: () => [1, 2, 3, 4, 5] });
Object.defineProperty(navigator, 'languages', { get: () => ['en-US', 'en'] });
window.chrome = { runtime: {} };
"#;

/// JS snippet to extract submission IDs from an FA favorites page
const EXTRACT_FA_IDS_JS: &str = r#"
JSON.stringify(
    Array.from(document.querySelectorAll('figure.t-image'))
        .map(f => (f.id || '').replace('sid-', ''))
        .filter(id => id.length > 0)
)
"#;

/// JS snippet to extract submission data from an FA view page.
/// Returns JSON object with downloadUrl, tags[], artist, rating.
const EXTRACT_FA_VIEW_JS: &str = r#"
    // Download URL — target known FA structure
    let downloadUrl = '';
    // Try #submission-options first (always present on view pages)
    const opts = document.querySelector('#submission-options');
    if (opts) {
        for (const a of opts.querySelectorAll('a')) {
            if (a.textContent.trim() === 'Download') {
                let href = a.getAttribute('href') || '';
                if (href.startsWith('//')) href = 'https:' + href;
                downloadUrl = href;
                break;
            }
        }
    }
    // Fallback: submission-controls-upper
    if (!downloadUrl) {
        const controls = document.querySelector('.submission-controls-upper');
        if (controls) {
            for (const a of controls.querySelectorAll('a')) {
                if (a.textContent.trim() === 'Download') {
                    let href = a.getAttribute('href') || '';
                    if (href.startsWith('//')) href = 'https:' + href;
                    downloadUrl = href;
                    break;
                }
            }
        }
    }
    // Fallback: data-fullview-src on the main image
    if (!downloadUrl) {
        const img = document.getElementById('submissionImg');
        if (img) {
            const src = img.getAttribute('data-fullview-src') || '';
            if (src) {
                downloadUrl = src.startsWith('//') ? 'https:' + src : src;
            }
        }
    }
    // Fallback: any d.furaffinity.net link on the page
    if (!downloadUrl) {
        for (const a of document.querySelectorAll('a[href*="d.furaffinity.net"]')) {
            let href = a.getAttribute('href') || '';
            if (href.startsWith('//')) href = 'https:' + href;
            downloadUrl = href;
            break;
        }
    }

    // Tags — try multiple selectors
    let tags = [];
    const tagSelectors = [
        'section.tags-row span.tags a',
        '.tags-row a',
        '[class*="tag"] a',
        'a[href*="/gallery/"][class]',
    ];
    for (const sel of tagSelectors) {
        const found = Array.from(document.querySelectorAll(sel))
            .map(a => a.textContent.trim())
            .filter(t => t.length > 0 && !t.includes(' ') && t.length < 50);
        if (found.length > 0) { tags = found; break; }
    }

    // Artist — try various selectors
    let artist = 'unknown';
    const artistSelectors = [
        'div.submission-id-sub-container a strong',
        'div.submission-id-sub-container a[href*="/user/"]',
        '.submission-sidebar .user-name',
        'a[href*="/user/"] strong',
        'a[href*="/user/"]'
    ];
    for (const sel of artistSelectors) {
        const el = document.querySelector(sel);
        if (el) {
            const text = el.textContent.trim();
            if (text && text.length > 0 && text.length < 50) {
                artist = text;
                break;
            }
        }
    }
    // Fallback: extract from page title "ART '...' by <artist>"
    if (artist === 'unknown') {
        const title = document.title;
        const match = title.match(/by\s+(\S+)/i);
        if (match) artist = match[1];
    }
    artist = artist.replace(/ /g, '_').toLowerCase();

    // Rating — text-based detection
    let rating = 's';
    const pageText = document.body.innerText.toLowerCase();
    if (pageText.includes('adult') || pageText.includes('explicit')) rating = 'e';
    else if (pageText.includes('mature')) rating = 'q';
    const ratingEl = document.querySelector('div.rating span, [class*="rating"] span, .rating');
    if (ratingEl) {
        const text = ratingEl.textContent.trim().toLowerCase();
        if (text === 'adult') rating = 'e';
        else if (text === 'mature') rating = 'q';
    }

    return { downloadUrl, tags, artist, rating };
})())
"#;

// --- Main Logic ---

pub async fn run_sync(app: AppHandle, cookie_a: String, cookie_b: String, stop_after: u32) {
    let state = app.state::<FAState>();

    {
        let mut s = state.status.lock();
        *s = FASyncStatus {
            running: true,
            started_at: Some(chrono::Utc::now().to_rfc3339()),
            ..Default::default()
        };
        *state.should_cancel.lock() = false;
    }

    let result = run_sync_inner(&app, &state, cookie_a, cookie_b, stop_after).await;

    let mut s = state.status.lock();
    s.running = false;
    if let Err(e) = result {
        s.last_error = Some(e.clone());
        s.current_message = format!("Error: {}", e);
    } else {
        s.current_message = "Done.".to_string();
    }
}

async fn run_sync_inner(
    app: &AppHandle,
    state: &FAState,
    cookie_a: String,
    cookie_b: String,
    stop_after: u32,
) -> Result<(), String> {
    let e621_client = reqwest::Client::new();
    let root = crate::commands::get_root(app)?;
    let db_path = library::db_path(&root);
    let media_dir = root.join("media");

    if !media_dir.exists() {
        fs::create_dir_all(&media_dir).map_err(|e| e.to_string())?;
    }

    // ── Launch Headless Chrome ──
    {
        let mut s = state.status.lock();
        s.current_message = "Launching Chrome...".to_string();
    }

    let browser = chrome::ChromeInstance::launch_stealth().await?;
    let page = browser.new_page().await?;

    // Inject stealth JS to hide automation and bypass Cloudflare
    page.add_init_script(STEALTH_JS).await?;

    // Set cookies for furaffinity.net
    browser.set_cookie("www.furaffinity.net", "a", &cookie_a).await?;
    browser.set_cookie("www.furaffinity.net", "b", &cookie_b).await?;

    let mut page_num = 1;

    loop {
        if *state.should_cancel.lock() {
            break;
        }

        {
            let mut s = state.status.lock();
            s.current_message = format!("Scanning page {}...", page_num);
        }

        let url = if page_num == 1 {
            "https://www.furaffinity.net/controls/favorites/".to_string()
        } else {
            format!("https://www.furaffinity.net/controls/favorites/{}/", page_num)
        };

        page.goto(&url).await?;
        tokio::time::sleep(Duration::from_secs(3)).await;

        // Cloudflare challenge redirect: if the URL still has __cf_chl_f_tk, navigate
        // to the clean URL to complete the redirect
        let current_url = page.current_url().await.unwrap_or_default();
        if current_url.contains("__cf_chl_f_tk") {
            tokio::time::sleep(Duration::from_secs(3)).await;
            page.goto(&url).await?;
            tokio::time::sleep(Duration::from_secs(2)).await;
        }

        // Wait for favorite thumbnails with a long timeout for Cloudflare
        match page.wait_for_element("figure.t-image", 30000).await {
            Ok(_) => {},
            Err(e) => {
                let title = page.title().await.unwrap_or_default();
                let url = page.current_url().await.unwrap_or_default();
                let snippet = page.evaluate_str(
                    r#"document.body.innerText.substring(0, 800)"#
                ).await.unwrap_or_default();
                return Err(format!(
                    "FA scrape failed on page {}: page did not contain favorites list.\n\
                     Page title: {}\nURL: {}\nPage text: {}\nWait error: {}",
                    page_num, title, url, snippet, e
                ));
            }
        }
        let ids_json = page.evaluate_str(EXTRACT_FA_IDS_JS).await?;
        let ids: Vec<String> = serde_json::from_str(&ids_json)
            .map_err(|e| format!("Failed to parse submission IDs: {}", e))?;

        if ids.is_empty() {
            // Try waiting a bit more and retry
            tokio::time::sleep(Duration::from_millis(3000)).await;
            let ids_json = page.evaluate_str(EXTRACT_FA_IDS_JS).await?;
            let ids_retry: Vec<String> = serde_json::from_str(&ids_json).unwrap_or_default();
            if ids_retry.is_empty() {
                println!("No favorites found on page {}. Ending.", page_num);
                break;
            }
        }

        let ids: Vec<String> = if ids.is_empty() {
            // After retry, try again from the fresh ids
            let ids_json = page.evaluate_str(EXTRACT_FA_IDS_JS).await?;
            serde_json::from_str(&ids_json).unwrap_or_default()
        } else {
            ids
        };

        if ids.is_empty() {
            println!("No favorites found on page {}. Ending.", page_num);
            break;
        }

        for id_str in &ids {
            if *state.should_cancel.lock() {
                break;
            }
            if id_str.is_empty() {
                continue;
            }

            {
                let mut s = state.status.lock();
                s.scanned += 1;
                s.current_message = format!("Processing #{}...", id_str);
            }

            let conn = db::open(&db_path).map_err(|e| e.to_string())?;

            // 1. FAST LOCAL CHECK
            if check_db_exists(&conn, "furaffinity", id_str) {
                let mut s = state.status.lock();
                s.skipped_url += 1;
                continue;
            }
            // 2. Fetch Submission Page via Chrome
            let view_url = format!("https://www.furaffinity.net/view/{}/", id_str);
            tokio::time::sleep(Duration::from_millis(800)).await;

            page.goto(&view_url).await?;
            tokio::time::sleep(Duration::from_secs(2)).await;

            // Cloudflare redirect check (view pages also have challenges)
            let cf_check = page.current_url().await.unwrap_or_default();
            if cf_check.contains("__cf_chl_f_tk") {
                tokio::time::sleep(Duration::from_secs(2)).await;
                page.goto(&view_url).await?;
                tokio::time::sleep(Duration::from_secs(2)).await;
            }

            // Wait for the page to have meaningful content (not a Cloudflare challenge)
            let content_check = page.evaluate_str(
                r#"JSON.stringify({ len: document.body.innerText.length, title: document.title })"#
            ).await.unwrap_or_default();
            if content_check.contains("\"len\":0") || content_check.contains("\"Just a moment") {
                // Wait longer and retry once
                tokio::time::sleep(Duration::from_secs(5)).await;
                page.goto(&view_url).await?;
                tokio::time::sleep(Duration::from_secs(3)).await;
            }

            // Extract data via JS
            let view_json = match page.evaluate_str(EXTRACT_FA_VIEW_JS).await {
                Ok(j) => j,
                Err(e) => {
                    let msg = format!("JS extraction failed for #{}: {}", id_str, e);
                    let mut s = state.status.lock();
                    s.errors += 1;
                    s.last_error = Some(msg);
                    continue;
                }
            };

            #[derive(Deserialize)]
            struct FaViewData {
                #[serde(default)]
                download_url: String,
                #[serde(default)]
                tags: Vec<String>,
                #[serde(default)]
                artist: String,
                #[serde(default)]
                rating: String,
            }

            let data: FaViewData = match serde_json::from_str(&view_json) {
                Ok(d) => d,
                Err(e) => {
                    let msg = format!("Failed to parse view data for #{}: {}", id_str, e);
                    let mut s = state.status.lock();
                    s.errors += 1;
                    s.last_error = Some(msg);
                    continue;
                }
            };

            let download_url = data.download_url;
            let fa_tags = data.tags;
            let artist_name = data.artist;
            let rating_char = data.rating;

            if download_url.is_empty() {
                let mut s = state.status.lock();
                s.errors += 1;
                s.last_error = Some(format!("No download URL found for #{}", id_str));
                continue;
            }

            // 3. Download FA File via reqwest
            let fa_client = reqwest::Client::builder()
                .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36")
                .build()
                .map_err(|e| e.to_string())?;

            let cookie_header = format!("a={}; b={}", cookie_a, cookie_b);

            let fa_bytes = match fa_client
                .get(&download_url)
                .header("Cookie", &cookie_header)
                .send()
                .await
            {
                Ok(r) => match r.bytes().await {
                    Ok(b) => b,
                    Err(e) => {
                        eprintln!("Failed to read FA file bytes {}: {}", id_str, e);
                        state.status.lock().errors += 1;
                        continue;
                    }
                },
                Err(e) => {
                    eprintln!("Failed to download FA file {}: {}", id_str, e);
                    state.status.lock().errors += 1;
                    continue;
                }
            };

            let digest = md5::compute(&fa_bytes);
            let hash_str = format!("{:x}", digest);

            // 4. CHECK LOCAL MD5
            if check_local_md5(&conn, &hash_str) {
                let mut s = state.status.lock();
                s.skipped_md5 += 1;
                continue;
            }

            // 5. CHECK E621
            tokio::time::sleep(Duration::from_millis(500)).await;

            if let Some(e621_post) = check_e621_md5(&e621_client, &hash_str).await {
                // --- FOUND ON E621 (UPGRADE PATH) ---
                if check_db_exists(&conn, "e621", &e621_post.id.to_string()) {
                    let mut s = state.status.lock();
                    s.skipped_md5 += 1;
                    continue;
                }

                if let Some(file_url) = e621_post.file.url {
                    let e621_bytes = match e621_client
                        .get(&file_url)
                        .header("User-Agent", concat!("TailBurrow/", env!("CARGO_PKG_VERSION")))
                        .send()
                        .await
                    {
                        Ok(r) => match r.bytes().await {
                            Ok(b) => b,
                            Err(e) => {
                                eprintln!("Failed to read e621 bytes {}: {}", e621_post.id, e);
                                state.status.lock().errors += 1;
                                continue;
                            }
                        },
                        Err(e) => {
                            eprintln!("Failed to download e621 file {}: {}", e621_post.id, e);
                            state.status.lock().errors += 1;
                            continue;
                        }
                    };

                    let ext = e621_post.file.ext.unwrap_or("jpg".to_string());
                    let filename = format!("e621_{}.{}", e621_post.id, ext);
                    let target_path = media_dir.join(&filename);

                    let mut file = fs::File::create(&target_path).map_err(|e| e.to_string())?;
                    file.write_all(&e621_bytes).map_err(|e| e.to_string())?;

                    let file_rel_for_thumb = format!("media/{}", filename);
                    crate::commands::generate_and_save_thumb(&root, &file_rel_for_thumb);

                    let now = chrono::Local::now().to_rfc3339();
                    let file_rel = format!("media/{}", filename);

                    let mut conn_mut = db::open(&db_path).map_err(|e| e.to_string())?;
                    let tx = conn_mut.transaction().map_err(|e| e.to_string())?;

                    let insert_res = tx.execute(
                        "INSERT INTO items (source, source_id, file_rel, md5, ext, rating, fav_count, score_total, created_at, added_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                        params![
                            "e621",
                            e621_post.id.to_string(),
                            file_rel,
                            hash_str,
                            ext,
                            e621_post.rating,
                            e621_post.fav_count,
                            0,
                            e621_post.created_at,
                            now
                        ],
                    );

                    if insert_res.is_err() {
                        println!("Skipping duplicate e621 insert: {}", e621_post.id);
                        continue;
                    }

                    let item_id = tx.last_insert_rowid();

                    insert_typed_tags(&tx, item_id, &e621_post.tags.artist, "artist")?;
                    insert_typed_tags(&tx, item_id, &e621_post.tags.copyright, "copyright")?;
                    insert_typed_tags(&tx, item_id, &e621_post.tags.character, "character")?;
                    insert_typed_tags(&tx, item_id, &e621_post.tags.species, "species")?;
                    insert_typed_tags(&tx, item_id, &e621_post.tags.general, "general")?;
                    insert_typed_tags(&tx, item_id, &e621_post.tags.meta, "meta")?;
                    insert_typed_tags(&tx, item_id, &e621_post.tags.lore, "lore")?;

                    insert_source_link(&tx, item_id, &format!("https://e621.net/posts/{}", e621_post.id))?;
                    insert_source_link(&tx, item_id, &view_url)?;

                    tx.commit().map_err(|e| e.to_string())?;

                    let mut s = state.status.lock();
                    s.upgraded += 1;

                    if stop_after > 0 && (s.imported + s.upgraded) >= stop_after {
                        break;
                    }
                    continue;
                }
            }

            // --- NOT ON E621 (EXCLUSIVE PATH) ---
            let ext = download_url.split('.').next_back().unwrap_or("jpg");
            let filename = format!("{}_fa_{}.{}", artist_name, id_str, ext);
            let target_path = media_dir.join(&filename);

            let mut file = fs::File::create(&target_path).map_err(|e| e.to_string())?;
            file.write_all(&fa_bytes).map_err(|e| e.to_string())?;

            let now = chrono::Local::now().to_rfc3339();
            let file_rel = format!("media/{}", filename);
            crate::commands::generate_and_save_thumb(&root, &file_rel);

            let mut conn_mut = db::open(&db_path).map_err(|e| e.to_string())?;
            let tx = conn_mut.transaction().map_err(|e| e.to_string())?;

            let insert_res = tx.execute(
                "INSERT INTO items (source, source_id, file_rel, md5, ext, rating, created_at, added_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params!["furaffinity", id_str, file_rel, hash_str, ext, rating_char, now, now],
            );

            if insert_res.is_err() {
                println!("Skipping duplicate FA insert: {}", id_str);
                continue;
            }

            let item_id = tx.last_insert_rowid();
            insert_source_link(&tx, item_id, &view_url)?;
            insert_typed_tags(&tx, item_id, std::slice::from_ref(&artist_name), "artist")?;
            insert_typed_tags(&tx, item_id, &fa_tags, "general")?;

            tx.commit().map_err(|e| e.to_string())?;

            let mut s = state.status.lock();
            s.imported += 1;

            if stop_after > 0 && (s.imported + s.upgraded) >= stop_after {
                break;
            }
        }

        if stop_after > 0 {
            let s = state.status.lock();
            if (s.imported + s.upgraded) >= stop_after {
                break;
            }
        }

        page_num += 1;
        if page_num > 500 {
            let mut s = state.status.lock();
            s.current_message = "Reached page limit (500). If you have more favorites, run sync again.".to_string();
            break;
        }
    }

    browser.close().await?;
    Ok(())
}
}
