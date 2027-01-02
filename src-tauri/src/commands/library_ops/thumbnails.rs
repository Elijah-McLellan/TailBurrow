//! Atomic image/video thumbnail generation (`ffmpeg`), Linux decoder probing, and SWF Ruffle launcher.

use crate::commands::*;

pub fn generate_and_save_thumb(root: &std::path::Path, file_rel: &str) {
    let _ = generate_thumbnail_sync(root, file_rel);
}


static THUMB_GEN_LIMIT: LazyLock<tokio::sync::Semaphore> =
    LazyLock::new(|| tokio::sync::Semaphore::new(4));
pub(super) static THUMB_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize)]
pub struct FfmpegStatus {
    pub available: bool,
    pub version: Option<String>,
    pub platform: String,
    pub av1_fast_decoder: Option<String>,
    pub vaapi_available: bool,
}

#[cfg(target_os = "linux")]
pub(in crate::commands) fn probe_linux_video_decoders() -> (Option<String>, bool) {
    let has_elem = |name: &str| -> bool {
        std::process::Command::new("gst-inspect-1.0")
            .arg(name)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    };
    let av1_fast = if has_elem("vaav1dec") {
        Some("vaav1dec (VA-API)".to_string())
    } else if has_elem("dav1ddec") {
        Some("dav1ddec".to_string())
    } else if has_elem("avdec_av1") {
        Some("avdec_av1".to_string())
    } else {
        None
    };
    let vaapi = has_elem("vah264dec") || has_elem("vavp9dec") || has_elem("vaav1dec");
    (av1_fast, vaapi)
}

#[cfg(not(target_os = "linux"))]
pub(in crate::commands) fn probe_linux_video_decoders() -> (Option<String>, bool) {
    (Some("native".to_string()), true)
}

#[tauri::command]
pub async fn check_ffmpeg_status() -> FfmpegStatus {
    tauri::async_runtime::spawn_blocking(|| {
        let mut cmd = std::process::Command::new("ffmpeg");
        cmd.arg("-version")
            .stdin(std::process::Stdio::null());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }

        let (available, version) = match cmd.output() {
            Ok(out) if out.status.success() => {
                let first_line = String::from_utf8_lossy(&out.stdout)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string();
                let short_ver = first_line
                    .split_whitespace()
                    .take(3)
                    .collect::<Vec<_>>()
                    .join(" ");
                (true, if short_ver.is_empty() { None } else { Some(short_ver) })
            }
            _ => (false, None),
        };

        let (av1_fast_decoder, vaapi_available) = probe_linux_video_decoders();

        FfmpegStatus {
            available,
            version,
            platform: std::env::consts::OS.to_string(),
            av1_fast_decoder,
            vaapi_available,
        }
    })
    .await
    .unwrap_or_else(|_| FfmpegStatus {
        available: false,
        version: None,
        platform: std::env::consts::OS.to_string(),
        av1_fast_decoder: None,
        vaapi_available: false,
    })
}

pub(in crate::commands) fn existing_thumb_abs(cache_dir: &std::path::Path, file_rel: &str) -> Option<String> {
    let name_hash = format!("{:x}", md5::compute(file_rel.as_bytes()));
    let thumb_path = cache_dir.join(format!("{}.jpg", name_hash));
    if thumb_path.is_file() {
        Some(thumb_path.to_string_lossy().to_string())
    } else {
        None
    }
}

pub(in crate::commands) enum ThumbGenOutcome {
    Generated(String),
    FfmpegMissing,
    Unsupported(String),
}

enum VideoThumbResult {
    Created,
    FfmpegMissing,
    DecodeFailed,
}

fn generate_video_thumbnail(
    src_path: &std::path::Path,
    thumb_path: &std::path::Path,
    tmp_path: &std::path::Path,
) -> Result<VideoThumbResult, String> {
    // Fast input-seeking first (-ss before -i jumps to the nearest keyframe in ~30-80ms
    // instead of software-decoding 30 full frames through thumbnail=30, which is 10-20x slower
    // on high-res VP9/AV1 videos). Fall back to -ss 0 for sub-0.5s clips, then thumbnail=15.
    let attempts: &[&[&str]] = &[
        &["-ss", "0.5", "-vf", "scale='min(400,iw*sar)':-2,setsar=1"],
        &["-ss", "0", "-vf", "scale='min(400,iw*sar)':-2,setsar=1"],
        &["-vf", "thumbnail=15,scale='min(400,iw*sar)':-2,setsar=1"],
    ];

    for extra_args in attempts {
        let mut cmd = std::process::Command::new("ffmpeg");
        cmd.args(["-nostdin", "-loglevel", "error", "-y", "-threads", "2"]);
        if extra_args.first() == Some(&"-ss") {
            cmd.args(&extra_args[..2]);
        }
        cmd.arg("-i").arg(src_path);
        if extra_args.first() == Some(&"-ss") {
            cmd.args(&extra_args[2..]);
        } else {
            cmd.args(*extra_args);
        }
        cmd.args([
            "-frames:v",
            "1",
            "-q:v",
            "5",
            "-f",
            "image2",
        ])
        .arg(tmp_path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());

        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }

        match cmd.status() {
            Ok(status) if status.success() => {
                if let Ok(meta) = std::fs::metadata(tmp_path) {
                    if meta.len() > 0 {
                        if let Err(e) = std::fs::rename(tmp_path, thumb_path) {
                            let _ = std::fs::remove_file(tmp_path);
                            return Err(e.to_string());
                        }
                        return Ok(VideoThumbResult::Created);
                    }
                }
                let _ = std::fs::remove_file(tmp_path);
            }
            Ok(_) => {
                let _ = std::fs::remove_file(tmp_path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let _ = std::fs::remove_file(tmp_path);
                return Ok(VideoThumbResult::FfmpegMissing);
            }
            Err(_) => {
                let _ = std::fs::remove_file(tmp_path);
            }
        }
    }
    Ok(VideoThumbResult::DecodeFailed)
}

pub(in crate::commands) fn generate_thumbnail_sync(
    root: &std::path::Path,
    file_rel: &str,
) -> Result<ThumbGenOutcome, String> {
    let cache_dir = root.join(".cache").join("thumbs");
    if !cache_dir.exists() {
        std::fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
    }

    let name_hash = format!("{:x}", md5::compute(file_rel.as_bytes()));
    let thumb_path = cache_dir.join(format!("{}.jpg", name_hash));
    if thumb_path.is_file() {
        return Ok(ThumbGenOutcome::Generated(thumb_path.to_string_lossy().to_string()));
    }

    let canon_root = root
        .canonicalize()
        .map_err(|e| format!("Invalid library root: {e}"))?;
    let norm_rel = file_rel.replace('\\', "/");
    let raw_path = root.join(&norm_rel);
    let path = raw_path
        .canonicalize()
        .map_err(|_| format!("Source file not found: {:?}", raw_path))?;
    if !path.starts_with(&canon_root) || !path.is_file() {
        return Err("Refusing to thumbnail file outside library root".into());
    }

    let seq = THUMB_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = cache_dir.join(format!("{}.{}.tmp.jpg", name_hash, seq));
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();

    // Flash / non-raster formats cannot be thumbnailed
    if ["swf", "zip", "rar", "7z"].contains(&ext.as_str()) {
        return Ok(ThumbGenOutcome::Unsupported(ext));
    }

    // Video poster frame via ffmpeg
    if ["mp4", "webm", "mov", "mkv", "m4v"].contains(&ext.as_str()) {
        return match generate_video_thumbnail(&path, &thumb_path, &tmp_path)? {
            VideoThumbResult::Created => Ok(ThumbGenOutcome::Generated(
                thumb_path.to_string_lossy().to_string(),
            )),
            VideoThumbResult::FfmpegMissing => Ok(ThumbGenOutcome::FfmpegMissing),
            VideoThumbResult::DecodeFailed => Ok(ThumbGenOutcome::Unsupported(ext)),
        };
    }

    // Static images & GIFs via image crate; fall back to ffmpeg for animated WebP / AVIF / edge-case files
    if let Ok(img) = image::open(&path) {
        let thumb = img.resize(400, u32::MAX, image::imageops::FilterType::Triangle);
        let rgb = image::DynamicImage::ImageRgb8(thumb.to_rgb8());

        let mut bytes: Vec<u8> = Vec::new();
        if rgb
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageOutputFormat::Jpeg(75))
            .is_ok()
        {
            std::fs::write(&tmp_path, &bytes).map_err(|e| e.to_string())?;
            if let Err(e) = std::fs::rename(&tmp_path, &thumb_path) {
                let _ = std::fs::remove_file(&tmp_path);
                return Err(e.to_string());
            }
            return Ok(ThumbGenOutcome::Generated(
                thumb_path.to_string_lossy().to_string(),
            ));
        }
    }

    // Fallback: try ffmpeg single-frame extraction (handles animated WebP, AVIF, unusual GIF/PNGs)
    match generate_video_thumbnail(&path, &thumb_path, &tmp_path)? {
        VideoThumbResult::Created => Ok(ThumbGenOutcome::Generated(
            thumb_path.to_string_lossy().to_string(),
        )),
        VideoThumbResult::FfmpegMissing => Ok(ThumbGenOutcome::FfmpegMissing),
        VideoThumbResult::DecodeFailed => Ok(ThumbGenOutcome::Unsupported(
            if ext.is_empty() { "unknown".to_string() } else { ext },
        )),
    }
}

#[tauri::command]
pub async fn ensure_thumbnail(app: tauri::AppHandle, file_rel: String) -> Result<String, String> {
    let root = get_root(&app)?;
    let cache_dir = root.join(".cache").join("thumbs");
    if let Some(existing) = existing_thumb_abs(&cache_dir, &file_rel) {
        return Ok(existing);
    }

    // Throttle concurrent thumbnail generation so loading a grid never saturates CPU/RAM
    let _permit = THUMB_GEN_LIMIT.acquire().await.map_err(|e| e.to_string())?;

    if let Some(existing) = existing_thumb_abs(&cache_dir, &file_rel) {
        return Ok(existing);
    }

    tauri::async_runtime::spawn_blocking(move || match generate_thumbnail_sync(&root, &file_rel)? {
        ThumbGenOutcome::Generated(p) => Ok(p),
        ThumbGenOutcome::FfmpegMissing | ThumbGenOutcome::Unsupported(_) => Ok(String::new()),
    })
    .await
    .map_err(|e| e.to_string())?
}


#[derive(Debug, Clone, Serialize)]
pub struct RuffleStatus {
    pub available: bool,
    pub command: Option<String>,
    pub platform: String,
}

fn find_ruffle_command() -> Option<String> {
    for bin in ["ruffle", "ruffle_desktop"] {
        let mut cmd = std::process::Command::new(bin);
        cmd.arg("--version")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        if cmd.status().map(|s| s.success()).unwrap_or(false) {
            return Some(bin.to_string());
        }
    }
    #[cfg(target_os = "linux")]
    {
        if std::process::Command::new("flatpak")
            .args(["info", "rs.ruffle.Ruffle"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
        {
            return Some("flatpak:rs.ruffle.Ruffle".to_string());
        }
    }
    None
}

#[tauri::command]
pub async fn check_ruffle_status() -> RuffleStatus {
    tauri::async_runtime::spawn_blocking(|| {
        let command = find_ruffle_command();
        RuffleStatus {
            available: command.is_some(),
            command,
            platform: std::env::consts::OS.to_string(),
        }
    })
    .await
    .unwrap_or_else(|_| RuffleStatus {
        available: false,
        command: None,
        platform: std::env::consts::OS.to_string(),
    })
}

#[tauri::command]
pub async fn open_swf_with_ruffle(app: AppHandle, file_rel: String) -> Result<(), String> {
    let root = get_root(&app)?;
    let canon_root = root.canonicalize().map_err(|e| e.to_string())?;
    let target = root.join(file_rel.replace('\\', "/"));
    let canon_target = target.canonicalize().map_err(|_| "SWF file not found on disk".to_string())?;
    if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
        return Err("Refusing to open file outside library root".into());
    }

    tauri::async_runtime::spawn_blocking(move || {
        let Some(cmd_name) = find_ruffle_command() else {
            return Err("Ruffle desktop player is not installed.".to_string());
        };
        if cmd_name == "flatpak:rs.ruffle.Ruffle" {
            std::process::Command::new("flatpak")
                .args(["run", "rs.ruffle.Ruffle"])
                .arg(&canon_target)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("Failed to launch Ruffle (Flatpak): {e}"))?;
        } else {
            std::process::Command::new(&cmd_name)
                .arg(&canon_target)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("Failed to launch Ruffle: {e}"))?;
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

