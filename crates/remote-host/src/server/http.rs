//! Tailscale P2P HTTP 请求头解析、状态响应与常量。

use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

use super::auth::json_err;

const MAX_HEADER_BYTES: usize = 16 * 1024;
pub(super) const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
pub(super) const KEEPALIVE_IDLE_TIMEOUT: Duration = Duration::from_secs(45);

pub(super) struct ParsedHeader {
    pub method: String,
    pub path: String,
    pub query: Option<String>,
    pub headers: Vec<(String, String)>,
    pub content_length: usize,
    pub is_ws_upgrade: bool,
    pub keep_alive: bool,
    pub header_end: usize,
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

pub(super) fn parse_http_headers(raw: &[u8]) -> Option<ParsedHeader> {
    let header_end = find_header_end(raw)?;
    let head_str = std::str::from_utf8(&raw[..header_end]).ok()?;
    let mut lines = head_str.split("\r\n");
    let first = lines.next()?;
    let mut parts = first.split_whitespace();
    let method = parts.next()?.to_ascii_uppercase();
    let target = parts.next()?;
    let version = parts.next().unwrap_or("HTTP/1.1");
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), Some(q.to_string())),
        None => (target.to_string(), None),
    };
    let mut headers = Vec::new();
    let mut content_length = 0usize;
    let mut has_upgrade = false;
    let mut conn_close = false;
    let mut conn_keep_alive = false;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_string();
            let val = v.trim().to_string();
            if key.eq_ignore_ascii_case("content-length") {
                content_length = val.parse::<usize>().unwrap_or(0);
            } else if key.eq_ignore_ascii_case("upgrade") && val.eq_ignore_ascii_case("websocket") {
                has_upgrade = true;
            } else if key.eq_ignore_ascii_case("connection") {
                let low = val.to_ascii_lowercase();
                if low.split(',').any(|t| t.trim() == "close") {
                    conn_close = true;
                }
                if low.split(',').any(|t| t.trim() == "keep-alive") {
                    conn_keep_alive = true;
                }
            }
            headers.push((key, val));
        }
    }
    let default_ka = !version.eq_ignore_ascii_case("HTTP/1.0");
    let keep_alive = !conn_close && (default_ka || conn_keep_alive);
    Some(ParsedHeader {
        method,
        path,
        query,
        headers,
        content_length,
        is_ws_upgrade: has_upgrade,
        keep_alive,
        header_end: header_end + 4,
    })
}

pub(super) async fn peek_headers(stream: &TcpStream, wait: Duration) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; MAX_HEADER_BYTES];
    let mut last_n = 0usize;
    let deadline = tokio::time::Instant::now() + wait;
    loop {
        let remain = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remain.is_zero() {
            return None;
        }
        let n = match tokio::time::timeout(remain, stream.peek(&mut buf)).await {
            Ok(Ok(n)) if n > 0 => n,
            _ => return None,
        };
        if find_header_end(&buf[..n]).is_some() {
            buf.truncate(n);
            return Some(buf);
        }
        if n >= MAX_HEADER_BYTES {
            return None;
        }
        if n == last_n {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        last_n = n;
    }
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        426 => "Upgrade Required",
        _ => "Internal Server Error",
    }
}

pub(super) async fn write_unauthorized(stream: &mut TcpStream, msg: &str) -> std::io::Result<()> {
    let body = json_err(401, msg).1;
    let resp = format!(
        "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Bearer\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    stream.write_all(resp.as_bytes()).await
}

pub(super) async fn write_json_response(
    stream: &mut TcpStream,
    status: u16,
    body: String,
    keep_alive: bool,
) -> std::io::Result<()> {
    let conn = if keep_alive { "keep-alive" } else { "close" };
    let resp = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: {}\r\n\r\n{}",
        status,
        reason_phrase(status),
        body.len(),
        conn,
        body
    );
    stream.write_all(resp.as_bytes()).await
}
