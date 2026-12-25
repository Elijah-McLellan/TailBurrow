//! Local HTTP range-streaming server for smooth video playback and cached remote media proxying.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rand::RngCore;

#[derive(Clone)]
pub struct MediaServer {
  port: u16,
  token: Arc<String>,
  root: Arc<Mutex<Option<PathBuf>>>,
}

impl MediaServer {
  pub fn start() -> Result<Self, String> {
    let listener = TcpListener::bind("127.0.0.1:0")
      .map_err(|e| format!("Failed to bind media server on 127.0.0.1:0: {e}"))?;
    let port = listener
      .local_addr()
      .map_err(|e| format!("Failed to read media server address: {e}"))?
      .port();

    let mut token_bytes = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut token_bytes);
    let token = Arc::new(hex::encode(token_bytes));
    let root: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));

    let accept_token = Arc::clone(&token);
    let accept_root = Arc::clone(&root);
    thread::Builder::new()
      .name("tailburrow-media-server".to_string())
      .spawn(move || {
        for incoming in listener.incoming() {
          let Ok(stream) = incoming else { continue };
          let t = Arc::clone(&accept_token);
          let r = Arc::clone(&accept_root);
          thread::spawn(move || {
            let _ = handle_connection(stream, &t, &r);
          });
        }
      })
      .map_err(|e| format!("Failed to spawn media server thread: {e}"))?;

    Ok(Self { port, token, root })
  }

  pub fn set_root(&self, root: Option<PathBuf>) {
    if let Ok(mut guard) = self.root.lock() {
      *guard = root;
    }
  }

  #[cfg(test)]
  pub fn port(&self) -> u16 {
    self.port
  }

  pub fn url_for_file(&self, root: &Path, file_abs: &Path) -> Option<String> {
    let media_dir = root.join("media");
    let remote_dir = root.join(".cache").join("remote_media");

    let (scope, rel) = if let Ok(rel) = file_abs.strip_prefix(&media_dir) {
      ("media", rel.to_path_buf())
    } else if let Ok(rel) = file_abs.strip_prefix(&remote_dir) {
      ("remote_media", rel.to_path_buf())
    } else if let (Ok(canon_file), Ok(canon_media)) = (file_abs.canonicalize(), media_dir.canonicalize()) {
      if let Ok(rel) = canon_file.strip_prefix(&canon_media) {
        ("media", rel.to_path_buf())
      } else if let Ok(canon_remote) = remote_dir.canonicalize() {
        let rel = canon_file.strip_prefix(&canon_remote).ok()?;
        ("remote_media", rel.to_path_buf())
      } else {
        return None;
      }
    } else if let (Ok(canon_file), Ok(canon_remote)) = (file_abs.canonicalize(), remote_dir.canonicalize()) {
      let rel = canon_file.strip_prefix(&canon_remote).ok()?;
      ("remote_media", rel.to_path_buf())
    } else {
      return None;
    };

    let mut encoded_parts = Vec::new();
    for comp in rel.components() {
      match comp {
        Component::Normal(s) => encoded_parts.push(percent_encode_segment(&s.to_string_lossy())),
        _ => return None,
      }
    }
    if encoded_parts.is_empty() {
      return None;
    }

    Some(format!(
      "http://127.0.0.1:{}/{}/{}/{}",
      self.port,
      self.token,
      scope,
      encoded_parts.join("/")
    ))
  }
}

fn handle_connection(
  mut stream: TcpStream,
  expected_token: &str,
  root_state: &Arc<Mutex<Option<PathBuf>>>,
) -> std::io::Result<()> {
  let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
  // Do NOT set a short write timeout: while GStreamer buffers a long video at 1x speed,
  // TCP backpressure can pause writes for >30s; a timeout would prematurely close the socket
  // mid-video (~60% in) and make the player loop early. Client disconnects still return BrokenPipe.
  let _ = stream.set_write_timeout(None);
  let _ = stream.set_nodelay(true);

  let Some(req_bytes) = read_http_headers(&mut stream)? else {
    return Ok(());
  };
  let req_str = String::from_utf8_lossy(&req_bytes);
  let mut lines = req_str.split("\r\n");
  let Some(request_line) = lines.next() else {
    return write_simple(&mut stream, 400, "Bad Request");
  };

  let mut parts = request_line.split_whitespace();
  let (Some(method), Some(raw_target)) = (parts.next(), parts.next()) else {
    return write_simple(&mut stream, 400, "Bad Request");
  };

  if method == "OPTIONS" {
    let header = "HTTP/1.1 204 No Content\r\n\
      Access-Control-Allow-Origin: *\r\n\
      Access-Control-Allow-Methods: GET, HEAD, OPTIONS\r\n\
      Access-Control-Allow-Headers: Range\r\n\
      Connection: close\r\n\r\n";
    return stream.write_all(header.as_bytes());
  }

  if method != "GET" && method != "HEAD" {
    return write_simple(&mut stream, 405, "Method Not Allowed");
  }

  let mut range_header: Option<String> = None;
  for line in lines {
    if line.is_empty() {
      break;
    }
    if let Some((name, value)) = line.split_once(':') {
      if name.trim().eq_ignore_ascii_case("range") {
        range_header = Some(value.trim().to_string());
      }
    }
  }

  let path_only = raw_target.split('?').next().unwrap_or(raw_target);
  let Some(stripped) = path_only.strip_prefix('/') else {
    return write_simple(&mut stream, 400, "Bad Request");
  };
  let mut segs = stripped.splitn(3, '/');
  let (Some(token), Some(scope), Some(encoded_rel)) = (segs.next(), segs.next(), segs.next()) else {
    return write_simple(&mut stream, 403, "Forbidden");
  };

  if !constant_time_eq(token.as_bytes(), expected_token.as_bytes()) {
    return write_simple(&mut stream, 403, "Forbidden");
  }

  let root = match root_state.lock() {
    Ok(g) => g.clone(),
    Err(_) => None,
  };
  let Some(root) = root else {
    return write_simple(&mut stream, 404, "Library root not configured");
  };

  let base_dir = match scope {
    "media" => root.join("media"),
    "remote_media" => root.join(".cache").join("remote_media"),
    _ => return write_simple(&mut stream, 403, "Forbidden"),
  };

  let Some(rel_path) = decode_safe_rel_path(encoded_rel) else {
    return write_simple(&mut stream, 403, "Forbidden");
  };

  let Ok(canon_base) = base_dir.canonicalize() else {
    return write_simple(&mut stream, 404, "Not Found");
  };
  let candidate = base_dir.join(rel_path);
  let Ok(canon_target) = candidate.canonicalize() else {
    return write_simple(&mut stream, 404, "Not Found");
  };
  if !canon_target.starts_with(&canon_base) || !canon_target.is_file() {
    return write_simple(&mut stream, 403, "Forbidden");
  }

  let mut file = match File::open(&canon_target) {
    Ok(f) => f,
    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
      return write_simple(&mut stream, 404, "Not Found");
    }
    Err(_) => return write_simple(&mut stream, 500, "Internal Server Error"),
  };

  let total_len = file.metadata()?.len();
  let content_type = mime_for_path(&canon_target);

  let (status_line, start, end) = if let Some(rh) = range_header {
    match parse_range(&rh, total_len) {
      Some((s, e)) => ("HTTP/1.1 206 Partial Content", s, e),
      None => {
        let header = format!(
          "HTTP/1.1 416 Range Not Satisfiable\r\n\
           Content-Range: bytes */{total_len}\r\n\
           Accept-Ranges: bytes\r\n\
           Content-Length: 0\r\n\
           Access-Control-Allow-Origin: *\r\n\
           Connection: close\r\n\r\n"
        );
        return stream.write_all(header.as_bytes());
      }
    }
  } else {
    ("HTTP/1.1 200 OK", 0, total_len.saturating_sub(1))
  };

  let content_len = if total_len == 0 {
    0
  } else {
    end - start + 1
  };

  let content_range_hdr = if status_line.starts_with("HTTP/1.1 206") {
    format!("Content-Range: bytes {start}-{end}/{total_len}\r\n")
  } else {
    String::new()
  };

  let headers = format!(
    "{status_line}\r\n\
     Content-Type: {content_type}\r\n\
     Content-Length: {content_len}\r\n\
     {content_range_hdr}\
     Accept-Ranges: bytes\r\n\
     Access-Control-Allow-Origin: *\r\n\
     Access-Control-Expose-Headers: Content-Range, Content-Length, Accept-Ranges\r\n\
     Cache-Control: private, max-age=3600\r\n\
     Connection: close\r\n\r\n"
  );
  stream.write_all(headers.as_bytes())?;

  if method == "HEAD" || content_len == 0 {
    return stream.flush();
  }

  file.seek(SeekFrom::Start(start))?;
  let mut remaining = content_len;
  let mut buf = [0u8; 65536];
  while remaining > 0 {
    let to_read = (remaining as usize).min(buf.len());
    let n = file.read(&mut buf[..to_read])?;
    if n == 0 {
      break;
    }
    if let Err(e) = stream.write_all(&buf[..n]) {
      if matches!(
        e.kind(),
        std::io::ErrorKind::BrokenPipe
          | std::io::ErrorKind::ConnectionReset
          | std::io::ErrorKind::ConnectionAborted
      ) {
        return Ok(());
      }
      return Err(e);
    }
    remaining -= n as u64;
  }
  let _ = stream.flush();
  Ok(())
}

fn read_http_headers(stream: &mut TcpStream) -> std::io::Result<Option<Vec<u8>>> {
  let mut buf = Vec::with_capacity(1024);
  let mut tmp = [0u8; 1024];
  loop {
    let n = match stream.read(&mut tmp) {
      Ok(0) => return Ok(None),
      Ok(n) => n,
      Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {
        return Ok(None);
      }
      Err(e) => return Err(e),
    };
    buf.extend_from_slice(&tmp[..n]);
    if buf.windows(4).any(|w| w == b"\r\n\r\n") {
      return Ok(Some(buf));
    }
    if buf.len() > 16384 {
      return Ok(None);
    }
  }
}

fn write_simple(stream: &mut TcpStream, code: u16, msg: &str) -> std::io::Result<()> {
  let body = msg.as_bytes();
  let resp = format!(
    "HTTP/1.1 {code} {msg}\r\n\
     Content-Type: text/plain; charset=utf-8\r\n\
     Content-Length: {}\r\n\
     Access-Control-Allow-Origin: *\r\n\
     Connection: close\r\n\r\n",
    body.len()
  );
  stream.write_all(resp.as_bytes())?;
  stream.write_all(body)?;
  stream.flush()
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
  if a.len() != b.len() {
    return false;
  }
  let mut diff = 0u8;
  for (&x, &y) in a.iter().zip(b.iter()) {
    diff |= x ^ y;
  }
  diff == 0
}

fn percent_encode_segment(s: &str) -> String {
  let mut out = String::with_capacity(s.len());
  for b in s.bytes() {
    let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
    if unreserved {
      out.push(b as char);
    } else {
      out.push_str(&format!("%{b:02X}"));
    }
  }
  out
}

fn percent_decode(s: &str) -> Option<String> {
  let bytes = s.as_bytes();
  let mut out = Vec::with_capacity(bytes.len());
  let mut i = 0;
  while i < bytes.len() {
    if bytes[i] == b'%' {
      if i + 2 >= bytes.len() {
        return None;
      }
      let hi = (bytes[i + 1] as char).to_digit(16)?;
      let lo = (bytes[i + 2] as char).to_digit(16)?;
      out.push(((hi << 4) | lo) as u8);
      i += 3;
    } else {
      out.push(bytes[i]);
      i += 1;
    }
  }
  String::from_utf8(out).ok()
}

fn decode_safe_rel_path(encoded: &str) -> Option<PathBuf> {
  if encoded.is_empty() {
    return None;
  }
  let mut rel = PathBuf::new();
  for seg in encoded.split('/') {
    let decoded = percent_decode(seg)?;
    if decoded.is_empty() || decoded == "." || decoded == ".." {
      return None;
    }
    if decoded.contains('\0') || decoded.contains('/') || decoded.contains('\\') {
      return None;
    }
    rel.push(decoded);
  }
  Some(rel)
}

fn parse_range(header: &str, total_len: u64) -> Option<(u64, u64)> {
  if total_len == 0 {
    return None;
  }
  let spec = header.strip_prefix("bytes=")?.trim();
  // Only support single-range requests (all video players issue single ranges)
  if spec.contains(',') {
    return None;
  }
  let (start_str, end_str) = spec.split_once('-')?;
  let start_str = start_str.trim();
  let end_str = end_str.trim();

  if start_str.is_empty() {
    let suffix: u64 = end_str.parse().ok()?;
    if suffix == 0 {
      return None;
    }
    let start = total_len.saturating_sub(suffix);
    Some((start, total_len - 1))
  } else {
    let start: u64 = start_str.parse().ok()?;
    if start >= total_len {
      return None;
    }
    let end = if end_str.is_empty() {
      total_len - 1
    } else {
      let parsed: u64 = end_str.parse().ok()?;
      parsed.min(total_len - 1)
    };
    if end < start {
      return None;
    }
    Some((start, end))
  }
}

fn mime_for_path(path: &Path) -> &'static str {
  match path
    .extension()
    .and_then(|s| s.to_str())
    .unwrap_or("")
    .to_ascii_lowercase()
    .as_str()
  {
    "mp4" | "m4v" => "video/mp4",
    "webm" => "video/webm",
    "mov" => "video/quicktime",
    "ogg" | "ogv" => "video/ogg",
    "gif" => "image/gif",
    "jpg" | "jpeg" => "image/jpeg",
    "png" => "image/png",
    "webp" => "image/webp",
    "mp3" => "audio/mpeg",
    "wav" => "audio/wav",
    "swf" => "application/x-shockwave-flash",
    _ => "application/octet-stream",
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::fs;

  fn http_request(port: u16, req: &str) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.write_all(req.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
  }

  #[test]
  fn serves_full_range_and_blocks_traversal() {
    let base = std::env::temp_dir().join(format!("tailburrow-media-test-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let media_dir = base.join("media");
    let cache_dir = base.join(".cache");
    fs::create_dir_all(&media_dir).unwrap();
    fs::create_dir_all(&cache_dir).unwrap();
    let sample = media_dir.join("clip (1).mp4");
    fs::write(&sample, b"0123456789ABCDEF").unwrap();
    fs::write(cache_dir.join("secrets.json"), b"TOP_SECRET").unwrap();

    let server = MediaServer::start().unwrap();
    server.set_root(Some(base.clone()));

    let url = server.url_for_file(&base, &sample).unwrap();
    let path = url.strip_prefix(&format!("http://127.0.0.1:{}", server.port())).unwrap();

    // 200 OK
    let res = http_request(
      server.port(),
      &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"),
    );
    assert!(res.starts_with("HTTP/1.1 200 OK"), "got: {res}");
    assert!(res.contains("Content-Type: video/mp4"));
    assert!(res.ends_with("0123456789ABCDEF"));

    // 206 Partial Content
    let res = http_request(
      server.port(),
      &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes=2-5\r\n\r\n"),
    );
    assert!(res.starts_with("HTTP/1.1 206 Partial Content"), "got: {res}");
    assert!(res.contains("Content-Range: bytes 2-5/16"));
    assert!(res.ends_with("2345"));

    // 416 Range Not Satisfiable
    let res = http_request(
      server.port(),
      &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes=100-200\r\n\r\n"),
    );
    assert!(res.starts_with("HTTP/1.1 416 Range Not Satisfiable"), "got: {res}");

    // 403 wrong token
    let res = http_request(
      server.port(),
      "GET /deadbeef/media/clip.mp4 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
    );
    assert!(res.starts_with("HTTP/1.1 403 Forbidden"), "got: {res}");

    // 403 traversal to .cache/secrets.json
    let res = http_request(
      server.port(),
      &format!(
        "GET /{}/media/%2e%2e/.cache/secrets.json HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        server.token
      ),
    );
    assert!(res.starts_with("HTTP/1.1 403 Forbidden"), "got: {res}");

    // url_for_file refuses .cache/secrets.json
    assert!(server
      .url_for_file(&base, &cache_dir.join("secrets.json"))
      .is_none());

    let _ = fs::remove_dir_all(&base);
  }
}
