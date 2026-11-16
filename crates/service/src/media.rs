//! HTTP file responses with Range support (needed for seeking in <video> elements).

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use tiny_http::{Header, Request, Response, StatusCode};

pub fn header(k: &str, v: &str) -> Header {
    Header::from_bytes(k.as_bytes(), v.as_bytes()).unwrap_or_else(|_| Header::from_bytes(&b"X-Invalid"[..], &b"1"[..]).unwrap())
}

pub fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("mp4") | Some("m4v") => "video/mp4",
        Some("m4a") => "audio/mp4",
        Some("png") => "image/png",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        _ => "application/octet-stream",
    }
}

fn parse_range(h: &str, len: u64) -> Option<(u64, u64)> {
    let r = h.trim().strip_prefix("bytes=")?;
    let (a, b) = r.split(',').next()?.split_once('-')?;
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        (len.saturating_sub(n), len - 1)
    } else {
        let s: u64 = a.parse().ok()?;
        let e: u64 = if b.is_empty() { len - 1 } else { b.parse::<u64>().ok()?.min(len - 1) };
        (s, e)
    };
    if start > end || start >= len {
        return None;
    }
    Some((start, end))
}

/// Serves a file. `download_name` adds Content-Disposition: attachment.
pub fn serve_file(req: Request, path: &Path, download_name: Option<&str>, extra: Vec<Header>) {
    let Ok(mut f) = File::open(path) else {
        let _ = req.respond(Response::from_string("not found").with_status_code(404));
        return;
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let range = req.headers().iter().find(|h| h.field.equiv("Range")).and_then(|h| parse_range(h.value.as_str(), len));
    let mut headers = vec![header("Content-Type", content_type(path)), header("Accept-Ranges", "bytes"), header("Cache-Control", "private, max-age=3600")];
    if let Some(name) = download_name {
        let safe: String = name.chars().filter(|c| !c.is_control() && *c != '"').collect();
        let encoded = percent_encoding::utf8_percent_encode(&safe, percent_encoding::NON_ALPHANUMERIC).to_string();
        let ascii: String = safe.chars().map(|c| if c.is_ascii() { c } else { '_' }).collect();
        headers.push(header("Content-Disposition", &format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")));
    }
    headers.extend(extra);
    match range {
        Some((start, end)) => {
            if f.seek(SeekFrom::Start(start)).is_err() {
                let _ = req.respond(Response::empty(500));
                return;
            }
            let n = end - start + 1;
            headers.push(header("Content-Range", &format!("bytes {start}-{end}/{len}")));
            let resp = Response::new(StatusCode(206), headers, f.take(n), Some(n as usize), None);
            let _ = req.respond(resp);
        }
        None => {
            let resp = Response::new(StatusCode(200), headers, f, Some(len as usize), None);
            let _ = req.respond(resp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=990-2000", 1000), Some((990, 999)));
        assert_eq!(parse_range("bytes=1000-", 1000), None);
        assert_eq!(parse_range("items=0-1", 1000), None);
    }
}
