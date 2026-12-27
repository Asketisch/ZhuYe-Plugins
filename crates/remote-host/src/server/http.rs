//! Tailscale P2P 与移动端 Web HTTP 请求头解析、Cookie 读取、安全响应头与响应写出。

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use super::auth::json_err;

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
pub(super) const KEEPALIVE_IDLE_TIMEOUT: Duration = Duration::from_secs(45);

pub(super) struct ParsedHeader {
    pub method: String,
    pub path: String,
    pub query: Option<String>,
    pub headers: Vec<(String, String)>,
    pub content_length: usize,
    pub has_transfer_encoding: bool,
    pub is_ws_upgrade: bool,
    pub keep_alive: bool,
    pub header_end: usize,
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

pub(super) fn header_value<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

pub(super) fn parse_cookie_value(headers: &[(String, String)], name: &str) -> Option<String> {
    for (k, v) in headers {
        if !k.eq_ignore_ascii_case("cookie") {
            continue;
        }
        for part in v.split(';') {
            let trimmed = part.trim();
            if let Some((ck, cv)) = trimmed.split_once('=')
                && ck.trim() == name
            {
                let val = cv.trim();
                if !val.is_empty() {
                    return Some(val.to_string());
                }
            }
        }
    }
    None
}

pub(super) fn is_transient_accept_error(err: &std::io::Error) -> bool {
    use std::io::ErrorKind;
    if matches!(
        err.kind(),
        ErrorKind::ConnectionRefused
            | ErrorKind::ConnectionAborted
            | ErrorKind::ConnectionReset
            | ErrorKind::Interrupted
            | ErrorKind::WouldBlock
            | ErrorKind::TimedOut
    ) {
        return true;
    }
    // Unix 文件描述符耗尽（EMFILE=24 / ENFILE=23，macOS 亦同为 24/23）视为瞬时可恢复错误。
    #[cfg(unix)]
    if matches!(err.raw_os_error(), Some(23 | 24)) {
        return true;
    }
    false
}

pub(super) fn parse_http_headers(raw: &[u8]) -> Result<ParsedHeader, (u16, &'static str)> {
    let header_end = find_header_end(raw).ok_or((400, "malformed http headers"))?;
    let head_str =
        std::str::from_utf8(&raw[..header_end]).map_err(|_| (400, "invalid utf-8 headers"))?;
    let mut lines = head_str.split("\r\n");
    let first = lines.next().ok_or((400, "empty http request"))?;
    let mut parts = first.split_whitespace();
    let method = parts
        .next()
        .ok_or((400, "missing http method"))?
        .to_ascii_uppercase();
    let target = parts.next().ok_or((400, "missing http target"))?;
    let version = parts.next().unwrap_or("HTTP/1.1");
    if parts.next().is_some() {
        return Err((400, "unexpected extra token in request line"));
    }
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), Some(q.to_string())),
        None => (target.to_string(), None),
    };
    let mut headers: Vec<(String, String)> = Vec::new();
    let mut content_length: Option<usize> = None;
    let mut has_transfer_encoding = false;
    let mut has_upgrade = false;
    let mut conn_close = false;
    let mut conn_keep_alive = false;
    for line in lines {
        let Some((k, v)) = line.split_once(':') else {
            return Err((400, "malformed header line missing colon"));
        };
        if k.is_empty() || k.bytes().any(|b| b.is_ascii_whitespace()) {
            return Err((400, "malformed header name"));
        }
        let key = k.to_string();
        let val = v.trim().to_string();
        // 修复原因/依据：拒绝重复 Host / Origin / Authorization，防止前置校验与后端读取不同副本引发走私或绕过。
        if (key.eq_ignore_ascii_case("host")
            || key.eq_ignore_ascii_case("origin")
            || key.eq_ignore_ascii_case("authorization"))
            && headers.iter().any(|(ek, _)| ek.eq_ignore_ascii_case(&key))
        {
            return Err((400, "duplicate singular header"));
        }
        if key.eq_ignore_ascii_case("content-length") {
            if val.is_empty() || !val.bytes().all(|b| b.is_ascii_digit()) {
                return Err((400, "invalid Content-Length header"));
            }
            let parsed_len = val
                .parse::<usize>()
                .map_err(|_| (400, "Content-Length out of range"))?;
            if let Some(prev) = content_length
                && prev != parsed_len
            {
                return Err((400, "conflicting Content-Length headers"));
            }
            content_length = Some(parsed_len);
        } else if key.eq_ignore_ascii_case("transfer-encoding") {
            has_transfer_encoding = true;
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
    if has_transfer_encoding && content_length.is_some() {
        return Err((400, "conflicting Transfer-Encoding and Content-Length"));
    }
    let default_ka = !version.eq_ignore_ascii_case("HTTP/1.0");
    let keep_alive = !conn_close && (default_ka || conn_keep_alive);
    Ok(ParsedHeader {
        method,
        path,
        query,
        headers,
        content_length: content_length.unwrap_or(0),
        has_transfer_encoding,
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
        204 => "No Content",
        302 => "Found",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        426 => "Upgrade Required",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "Internal Server Error",
    }
}

pub(super) async fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    extra_headers: &[(&str, String)],
    body: &[u8],
    keep_alive: bool,
) -> std::io::Result<()> {
    let conn = if keep_alive { "keep-alive" } else { "close" };
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: {}\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nReferrer-Policy: no-referrer\r\n",
        status,
        reason_phrase(status),
        content_type,
        body.len(),
        conn,
    );
    for (k, v) in extra_headers {
        // 严格防 CRLF 响应头注入。
        if !k.contains(['\r', '\n', ':']) && !v.contains(['\r', '\n']) {
            head.push_str(k);
            head.push_str(": ");
            head.push_str(v);
            head.push_str("\r\n");
        }
    }
    head.push_str("\r\n");
    let write_op = async {
        stream.write_all(head.as_bytes()).await?;
        if !body.is_empty() {
            stream.write_all(body).await?;
        }
        stream.flush().await?;
        if !keep_alive {
            // 先半关闭写端发 FIN，避免对端尚有未读请求体时直接 close 触发 macOS TCP RST。
            let _ = stream.shutdown().await;
        }
        Ok::<(), std::io::Error>(())
    };
    tokio::time::timeout(Duration::from_secs(15), write_op)
        .await
        .map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::TimedOut, "http response write timeout")
        })?
}

pub(super) async fn write_unauthorized(stream: &mut TcpStream, msg: &str) -> std::io::Result<()> {
    let body = json_err(401, msg).1;
    let extra = [
        ("WWW-Authenticate", "Bearer".to_string()),
        ("Cache-Control", "no-store".to_string()),
    ];
    write_http_response(
        stream,
        401,
        "application/json",
        &extra,
        body.as_bytes(),
        false,
    )
    .await
}

pub(super) async fn write_json_response(
    stream: &mut TcpStream,
    status: u16,
    body: String,
    keep_alive: bool,
) -> std::io::Result<()> {
    let extra = [("Cache-Control", "no-store".to_string())];
    write_http_response(
        stream,
        status,
        "application/json",
        &extra,
        body.as_bytes(),
        keep_alive,
    )
    .await
}

pub(super) async fn write_json_with_headers(
    stream: &mut TcpStream,
    status: u16,
    body: String,
    extra_headers: &[(&str, String)],
    keep_alive: bool,
) -> std::io::Result<()> {
    let mut headers = Vec::with_capacity(extra_headers.len() + 1);
    headers.push(("Cache-Control", "no-store".to_string()));
    headers.extend_from_slice(extra_headers);
    write_http_response(
        stream,
        status,
        "application/json",
        &headers,
        body.as_bytes(),
        keep_alive,
    )
    .await
}

pub(super) async fn write_redirect(
    stream: &mut TcpStream,
    location: &str,
    extra_headers: &[(&str, String)],
    keep_alive: bool,
) -> std::io::Result<()> {
    let mut headers = Vec::with_capacity(extra_headers.len() + 2);
    headers.push(("Location", location.to_string()));
    headers.push(("Cache-Control", "no-store".to_string()));
    headers.extend_from_slice(extra_headers);
    write_http_response(
        stream,
        302,
        "text/plain; charset=utf-8",
        &headers,
        b"",
        keep_alive,
    )
    .await
}

/// 按请求头长度读取并校验完整 HTTP 请求体，拒绝任意 Transfer-Encoding 与超限载荷。
pub(super) async fn read_request_body(
    stream: &mut TcpStream,
    parsed: &ParsedHeader,
) -> Result<Vec<u8>, (u16, String)> {
    if parsed.has_transfer_encoding {
        return Err(json_err(501, "transfer encoding not supported"));
    }
    if parsed.content_length > MAX_BODY_BYTES {
        return Err(json_err(413, "request body too large"));
    }
    let mut raw = vec![0u8; parsed.header_end + parsed.content_length];
    if tokio::time::timeout(Duration::from_secs(15), stream.read_exact(&mut raw))
        .await
        .is_err()
    {
        return Err(json_err(400, "request body timeout"));
    }
    Ok(raw[parsed.header_end..].to_vec())
}
