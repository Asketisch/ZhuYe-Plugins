//! 移动端 Web 静态资源嵌入与分发（零构建、零外部 CDN、严格 CSP）。

use std::net::IpAddr;

use tokio::net::TcpStream;

use super::auth::{build_auth_cookie, is_forwarded_https, json_err, query_has_token};
use super::http::{ParsedHeader, write_http_response, write_json_response, write_redirect};

const INDEX_HTML: &str = include_str!("web/index.html");
const STYLE_CSS: &str = include_str!("web/style.css");
const APP_JS: &str = include_str!("web/app.js");
const APP_WORKSPACE_JS: &str = include_str!("web/app_workspace.js");
const MANIFEST_JSON: &str = include_str!("web/manifest.webmanifest");
const ICON_SVG: &str = include_str!("web/icon.svg");

const HTML_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; connect-src 'self' ws: wss:; img-src 'self' data: blob:; base-uri 'none'; frame-ancestors 'none'";

pub(super) fn is_web_shell_path(path: &str) -> bool {
    matches!(
        path,
        "/" | "/mobile"
            | "/mobile/"
            | "/mobile/style.css"
            | "/mobile/app.js"
            | "/mobile/app_workspace.js"
            | "/mobile/manifest.webmanifest"
            | "/mobile/icon.svg"
            | "/manifest.webmanifest"
            | "/favicon.svg"
            | "/favicon.ico"
    )
}

/// 分发内嵌移动端 PWA 静态资源；若首页携带有效 `?token=` 则签发 `HttpOnly` Cookie 并 302 剥离 URL 参数。
pub(super) async fn serve_web_asset(
    stream: &mut TcpStream,
    peer_ip: IpAddr,
    parsed: &ParsedHeader,
    provided_token: Option<&str>,
    auth_allowed: bool,
) -> std::io::Result<()> {
    let path = parsed.path.as_str();
    let query = parsed.query.as_deref();
    let headers = &parsed.headers;
    let keep_alive = parsed.keep_alive;

    // 携带 ?token= 且已通过鉴权时立即转为 Cookie 并清除地址栏明文口令。
    if matches!(path, "/" | "/mobile" | "/mobile/")
        && auth_allowed
        && query_has_token(query)
        && let Some(tok) = provided_token
    {
        let cookie = build_auth_cookie(tok, is_forwarded_https(peer_ip, headers));
        return write_redirect(stream, "/mobile", &[("Set-Cookie", cookie)], keep_alive).await;
    }

    let (content_type, body, is_html) = match path {
        "/" | "/mobile" | "/mobile/" => ("text/html; charset=utf-8", INDEX_HTML.as_bytes(), true),
        "/mobile/style.css" => ("text/css; charset=utf-8", STYLE_CSS.as_bytes(), false),
        "/mobile/app.js" => (
            "application/javascript; charset=utf-8",
            APP_JS.as_bytes(),
            false,
        ),
        "/mobile/app_workspace.js" => (
            "application/javascript; charset=utf-8",
            APP_WORKSPACE_JS.as_bytes(),
            false,
        ),
        "/mobile/manifest.webmanifest" | "/manifest.webmanifest" => (
            "application/manifest+json; charset=utf-8",
            MANIFEST_JSON.as_bytes(),
            false,
        ),
        "/mobile/icon.svg" | "/favicon.svg" => ("image/svg+xml", ICON_SVG.as_bytes(), false),
        "/favicon.ico" => {
            return write_http_response(stream, 204, "image/x-icon", &[], b"", keep_alive).await;
        }
        _ => {
            return write_json_response(
                stream,
                404,
                json_err(404, "web asset not found").1,
                keep_alive,
            )
            .await;
        }
    };

    let mut extra = vec![("Cache-Control", "no-store".to_string())];
    if is_html {
        extra.push(("Content-Security-Policy", HTML_CSP.to_string()));
    }
    write_http_response(stream, 200, content_type, &extra, body, keep_alive).await
}
