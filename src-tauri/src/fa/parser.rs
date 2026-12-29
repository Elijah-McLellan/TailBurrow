//! Pure FurAffinity parsing, cookie/username validation, filename sanitization, and media verification helpers.

use serde::{Deserialize, Serialize};

pub const FA_BASE_URL: &str = "https://www.furaffinity.net";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FaAuthStatus {
    pub url: String,
    pub title: String,
    pub is_challenge: bool,
    pub is_logged_in: bool,
    pub username: Option<String>,
    pub user_agent: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FaGalleryItem {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub rating: String,
    #[serde(default)]
    pub gallery_tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FaGalleryPage {
    pub url: String,
    pub title: String,
    pub is_challenge: bool,
    pub is_restricted: bool,
    pub is_logged_in: bool,
    #[serde(default)]
    pub posts: Vec<FaGalleryItem>,
    pub next_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FaSubmissionPage {
    pub url: String,
    pub title: String,
    pub is_challenge: bool,
    pub is_system_message: bool,
    pub submission_title: String,
    pub artist: String,
    pub rating: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub date: String,
    pub download_url: String,
    pub fallback_img_url: String,
}

const CHALLENGE_TITLE_MARKERS: &[&str] = &[
    "just a moment",
    "attention required",
    "verify you are human",
    "checking your browser",
    "please wait",
    "one moment",
    "請稍候",
    "tunggu sebentar",
    "un momento",
    "einem moment",
    "un instant",
    "momentje",
    "пожалуйста, подождите",
    "um momento",
    "chvíli",
    "een ogenblik",
];

/// Read-only check for Cloudflare / human-verification pages so sync can pause and prompt the user.
pub fn looks_like_challenge(title: &str, body_hint: &str) -> bool {
    let t = title.trim().to_lowercase();
    if t.contains("fur affinity") || t.contains("furaffinity") {
        return false;
    }
    if CHALLENGE_TITLE_MARKERS.iter().any(|m| t.contains(m)) {
        return true;
    }
    let h = body_hint.to_lowercase();
    h.contains("cf-turnstile")
        || h.contains("challenges.cloudflare.com")
        || h.contains("challenge-platform")
        || h.contains("cf_chl_opt")
}

/// Parses FA cookie strings in formats:
/// - `"a=xxx; b=yyy"`
/// - `"b=yyy; a=xxx"`
/// - `"xxx yyy"` or `"xxx,yyy"`
pub fn parse_cookie_pair(raw: &str) -> Option<(String, String)> {
    let mut a: Option<String> = None;
    let mut b: Option<String> = None;

    for part in raw.split(|c: char| c == ';' || c == ',' || c.is_whitespace()) {
        let token = part.trim().trim_matches('"').trim_matches('\'');
        if token.is_empty() {
            continue;
        }
        if let Some((k, v)) = token.split_once('=') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
            if val.is_empty() {
                continue;
            }
            if key == "a" {
                a = Some(val);
            } else if key == "b" {
                b = Some(val);
            }
        } else if a.is_none() {
            a = Some(token.to_string());
        } else if b.is_none() {
            b = Some(token.to_string());
        }
    }

    match (a, b) {
        (Some(av), Some(bv)) if is_plausible_cookie_value(&av) && is_plausible_cookie_value(&bv) => {
            Some((av, bv))
        }
        _ => None,
    }
}

pub fn is_plausible_cookie_value(v: &str) -> bool {
    let trimmed = v.trim();
    trimmed.len() >= 8
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Validates and normalizes an FA username (letters, digits, `_`, `.`, `-`, `~`, 1..=32 chars).
pub fn sanitize_fa_username(raw: &str) -> Option<String> {
    let cleaned = raw
        .trim()
        .trim_start_matches('@')
        .trim_matches('/')
        .to_string();
    if cleaned.is_empty() || cleaned.len() > 32 {
        return None;
    }
    if cleaned
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | '~'))
    {
        Some(cleaned)
    } else {
        None
    }
}

/// Maps FurAffinity rating strings to TailBurrow's `'s' | 'q' | 'e'` ratings.
pub fn map_fa_rating(raw: &str) -> &'static str {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.contains("adult") || lower == "e" || lower == "explicit" {
        "e"
    } else if lower.contains("mature") || lower == "q" || lower == "questionable" {
        "q"
    } else {
        "s"
    }
}

/// Normalizes a protocol-relative or relative FurAffinity URL into an absolute `https://` URL.
pub fn normalize_fa_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.starts_with("//") {
        format!("https:{}", trimmed)
    } else if trimmed.starts_with('/') {
        format!("{}{}", FA_BASE_URL, trimmed)
    } else {
        trimmed.to_string()
    }
}

/// Sanitizes an artist or title segment so it is safe on Linux and Windows filesystems.
pub fn sanitize_filename_segment(raw: &str, max_len: usize) -> String {
    let mut out = String::with_capacity(raw.len().min(max_len));
    for ch in raw.chars() {
        if out.len() >= max_len {
            break;
        }
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-') {
            out.push(ch.to_ascii_lowercase());
        } else if (ch.is_whitespace() || ch == '.') && !out.ends_with('_') && !out.is_empty() {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "unknown".to_string()
    } else {
        trimmed
    }
}

/// Extracts a clean lowercase file extension from a download URL, stripping query strings & fragments.
pub fn extract_clean_ext(url: &str) -> String {
    let without_frag = url.split('#').next().unwrap_or(url);
    let without_query = without_frag.split('?').next().unwrap_or(without_frag);
    let last_segment = without_query.rsplit('/').next().unwrap_or("");
    let raw_ext = last_segment
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();

    let clean: String = raw_ext
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();

    match clean.as_str() {
        "jpeg" => "jpg".to_string(),
        "jpg" | "png" | "gif" | "webp" | "avif" | "mp4" | "webm" | "mov" | "swf" => clean,
        _ => "jpg".to_string(),
    }
}

/// Normalizes FurAffinity human-readable submission dates (e.g. `"Dec 25, 2026 10:00 PM"`,
/// `"December 5, 2026 09:15 AM"`, `"on Dec 25, 2026 10:00 PM"`) into ISO-8601 UTC (`YYYY-MM-DDTHH:MM:SSZ`)
/// so SQLite `ORDER BY created_at` and Stats year extraction work consistently with e621 posts.
pub fn parse_fa_date_to_iso(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Already ISO-8601 / RFC3339 (e.g. "2026-12-25T22:00:00Z" or "2026-12-25 22:00:00")
    if trimmed.len() >= 10
        && trimmed.is_char_boundary(10)
        && trimmed[..4].chars().all(|c| c.is_ascii_digit())
        && trimmed.as_bytes()[4] == b'-'
        && trimmed.as_bytes()[7] == b'-'
    {
        return Some(trimmed.to_string());
    }

    // Strip optional leading "on " and ordinal suffixes ("25th" -> "25", "1st" -> "1", etc.)
    let cleaned_prefix = trimmed
        .strip_prefix("on ")
        .or_else(|| trimmed.strip_prefix("On "))
        .unwrap_or(trimmed);
    let normalized: String = cleaned_prefix
        .split_whitespace()
        .map(|tok| {
            let trailing_comma = tok.ends_with(',');
            let core = tok.trim_end_matches(',');
            let stripped = core
                .strip_suffix("st")
                .or_else(|| core.strip_suffix("nd"))
                .or_else(|| core.strip_suffix("rd"))
                .or_else(|| core.strip_suffix("th"));
            if let Some(num) = stripped {
                if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit()) {
                    return if trailing_comma {
                        format!("{},", num)
                    } else {
                        num.to_string()
                    };
                }
            }
            tok.to_string()
        })
        .collect::<Vec<_>>()
        .join(" ");

    const FORMATS: &[&str] = &[
        "%b %e, %Y %I:%M %p",
        "%B %e, %Y %I:%M %p",
        "%b %e, %Y %H:%M",
        "%B %e, %Y %H:%M",
        "%b %e %Y %I:%M %p",
        "%B %e %Y %I:%M %p",
        "%e %b %Y %I:%M %p",
        "%e %B %Y %I:%M %p",
        "%Y-%m-%d %H:%M:%S",
    ];

    for fmt in FORMATS {
        if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(&normalized, fmt) {
            return Some(dt.format("%Y-%m-%dT%H:%M:%SZ").to_string());
        }
    }

    const DATE_ONLY: &[&str] = &["%b %e, %Y", "%B %e, %Y", "%b %e %Y", "%B %e %Y"];
    for fmt in DATE_ONLY {
        if let Ok(d) = chrono::NaiveDate::parse_from_str(&normalized, fmt) {
            return Some(format!("{}T00:00:00Z", d.format("%Y-%m-%d")));
        }
    }

    None
}

/// Checks downloaded bytes & HTTP Content-Type so HTML error/challenge pages are never saved as media.
pub fn validate_media_payload(bytes: &[u8], content_type: Option<&str>) -> Result<(), String> {
    if bytes.len() < 32 {
        return Err(format!("Downloaded payload too small ({} bytes)", bytes.len()));
    }
    if let Some(ct) = content_type {
        let lower = ct.to_ascii_lowercase();
        if lower.contains("text/html") || lower.contains("application/xhtml") {
            return Err(format!("Server returned HTML ({}) instead of media", ct));
        }
    }

    // Inspect leading non-whitespace bytes for HTML error/challenge documents
    let trimmed_start = bytes
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(0);
    let head = &bytes[trimmed_start..bytes.len().min(trimmed_start + 64)];
    let head_lower = String::from_utf8_lossy(head).to_ascii_lowercase();
    if head_lower.starts_with("<!doctype html")
        || head_lower.starts_with("<html")
        || head_lower.starts_with("<head")
    {
        return Err("Downloaded payload is an HTML page, not a media file".to_string());
    }

    Ok(())
}

/// Infers a MIME type from a normalized file extension.
pub fn mime_for_ext(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "swf" => "application/x-shockwave-flash",
        _ => "image/jpeg",
    }
}

/// Extracts a numeric FurAffinity submission ID from `/view/<id>` or `/full/<id>` URLs.
pub fn extract_fa_submission_id_from_url(url: &str) -> Option<String> {
    let lower = url.trim().to_ascii_lowercase();
    let idx = lower.find("furaffinity.net/")?;
    let after_host = &lower[idx + "furaffinity.net/".len()..];
    let rest = after_host
        .strip_prefix("view/")
        .or_else(|| after_host.strip_prefix("full/"))?;
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        Some(digits)
    }
}

/// Normalizes a FurAffinity tag into clean lowercase underscore form (consistent with e621/local tags).
pub fn normalize_fa_tag(raw: &str) -> Option<String> {
    let cleaned = raw
        .trim()
        .trim_start_matches('#')
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("_");
    if cleaned.is_empty() || cleaned.len() > 100 {
        None
    } else {
        Some(cleaned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cookie_pairs_in_all_formats() {
        assert_eq!(
            parse_cookie_pair("a=abc123456789; b=xyz987654321"),
            Some(("abc123456789".into(), "xyz987654321".into()))
        );
        assert_eq!(
            parse_cookie_pair("b=\"xyz987654321\"; a='abc123456789'"),
            Some(("abc123456789".into(), "xyz987654321".into()))
        );
        assert_eq!(
            parse_cookie_pair("abc123456789 xyz987654321"),
            Some(("abc123456789".into(), "xyz987654321".into()))
        );
        assert_eq!(parse_cookie_pair("short bad"), None);
        assert_eq!(parse_cookie_pair("a=only_one_value"), None);
    }

    #[test]
    fn sanitizes_usernames_and_filenames_safely() {
        assert_eq!(sanitize_fa_username("  @Furry_Artist-01  "), Some("Furry_Artist-01".into()));
        assert_eq!(sanitize_fa_username("../evil"), None);
        assert_eq!(sanitize_fa_username("has spaces"), None);

        assert_eq!(sanitize_filename_segment("Artist/Name..\\foo", 40), "artistname_foo");
        assert_eq!(sanitize_filename_segment("///", 40), "unknown");
    }

    #[test]
    fn extracts_clean_extensions_stripping_query_params() {
        assert_eq!(
            extract_clean_ext("https://d.furaffinity.net/art/foo/12345.png?token=abc#frag"),
            "png"
        );
        assert_eq!(
            extract_clean_ext("//d.furaffinity.net/art/foo/12345.JPEG?x=1"),
            "jpg"
        );
        assert_eq!(
            extract_clean_ext("https://d.furaffinity.net/art/foo/12345.webm"),
            "webm"
        );
        assert_eq!(
            extract_clean_ext("https://d.furaffinity.net/art/foo/noext"),
            "jpg"
        );
    }

    #[test]
    fn parses_fa_dates_to_iso() {
        assert_eq!(
            parse_fa_date_to_iso("Dec 25, 2026 10:00 PM").as_deref(),
            Some("2026-12-25T22:00:00Z")
        );
        assert_eq!(
            parse_fa_date_to_iso("on December 5th, 2025 09:15 AM").as_deref(),
            Some("2025-12-05T09:15:00Z")
        );
        assert_eq!(
            parse_fa_date_to_iso("2026-01-02T03:04:05Z").as_deref(),
            Some("2026-01-02T03:04:05Z")
        );
        assert_eq!(parse_fa_date_to_iso("3 hours ago"), None);
    }

    #[test]
    fn maps_fa_ratings_accurately() {
        assert_eq!(map_fa_rating("r-general"), "s");
        assert_eq!(map_fa_rating("General"), "s");
        assert_eq!(map_fa_rating("r-mature"), "q");
        assert_eq!(map_fa_rating("Mature"), "q");
        assert_eq!(map_fa_rating("r-adult"), "e");
        assert_eq!(map_fa_rating("Adult"), "e");
    }

    #[test]
    fn detects_challenge_pages_vs_real_fa_pages() {
        assert!(looks_like_challenge("Just a moment...", ""));
        assert!(looks_like_challenge("Attention Required! | Cloudflare", ""));
        assert!(looks_like_challenge("", "<div class='cf-turnstile'></div>"));
        assert!(!looks_like_challenge("Favorites of Example -- Fur Affinity [dot] net", ""));
        assert!(!looks_like_challenge("Cool Art by Artist -- Fur Affinity [dot] net", "cf-turnstile"));
    }

    #[test]
    fn rejects_html_and_accepts_binary_media() {
        let html = b"   <!DOCTYPE html><html><head><title>403 Forbidden</title></head><body>Blocked</body></html>";
        assert!(validate_media_payload(html, Some("image/jpeg")).is_err());

        let fake_png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert!(validate_media_payload(&fake_png, Some("image/png")).is_ok());
        assert!(validate_media_payload(&fake_png, Some("text/html; charset=utf-8")).is_err());
        assert!(validate_media_payload(b"tiny", Some("image/png")).is_err());
    }

    #[test]
    fn extracts_fa_submission_ids_from_source_urls() {
        assert_eq!(
            extract_fa_submission_id_from_url("https://www.furaffinity.net/view/65855682/"),
            Some("65855682".into())
        );
        assert_eq!(
            extract_fa_submission_id_from_url("http://furaffinity.net/full/123456?foo=bar"),
            Some("123456".into())
        );
        assert_eq!(
            extract_fa_submission_id_from_url("HTTPS://WWW.FURAFFINITY.NET/VIEW/98765"),
            Some("98765".into())
        );
        assert_eq!(
            extract_fa_submission_id_from_url("https://www.furaffinity.net/user/someone/"),
            None
        );
        assert_eq!(
            extract_fa_submission_id_from_url("https://e621.net/posts/12345"),
            None
        );
    }
}
