//! 移动端 Web 静态资源嵌入与分发（零构建、零外部 CDN、严格 CSP）。

use std::net::IpAddr;

use tokio::net::TcpStream;

use super::auth::{build_auth_cookie, is_forwarded_https, json_err, query_has_token};
use super::http::{ParsedHeader, write_http_response, write_json_response, write_redirect};

const INDEX_HTML: &str = include_str!("web/index.html");
const TOKENS_CSS: &str = include_str!("web/tokens.css");
const LAYOUT_CSS: &str = include_str!("web/layout.css");
const MARKDOWN_CSS: &str = include_str!("web/markdown.css");
const VIEWS_CSS: &str = include_str!("web/views.css");
const APP_JS: &str = include_str!("web/app.js");
const APP_WORKSPACE_JS: &str = include_str!("web/app_workspace.js");
const CHAT_ITEMS_JS: &str = include_str!("web/chat_items.js");
const HIGHLIGHT_JS: &str = include_str!("web/highlight.js");
const ICONS_JS: &str = include_str!("web/icons.js");
const MARKDOWN_JS: &str = include_str!("web/markdown.js");
const MODALS_JS: &str = include_str!("web/modals.js");
const MOTION_JS: &str = include_str!("web/motion.js");
const TERMINAL_JS: &str = include_str!("web/terminal.js");
const MANIFEST_JSON: &str = include_str!("web/manifest.webmanifest");
const ICON_SVG: &str = include_str!("web/icon.svg");

const HTML_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; connect-src 'self' ws: wss:; img-src 'self' data: blob:; base-uri 'none'; frame-ancestors 'none'";

pub(super) fn is_web_shell_path(path: &str) -> bool {
    matches!(
        path,
        "/" | "/mobile"
            | "/mobile/"
            | "/mobile/tokens.css"
            | "/mobile/layout.css"
            | "/mobile/markdown.css"
            | "/mobile/views.css"
            | "/mobile/app.js"
            | "/mobile/app_workspace.js"
            | "/mobile/chat_items.js"
            | "/mobile/highlight.js"
            | "/mobile/icons.js"
            | "/mobile/markdown.js"
            | "/mobile/modals.js"
            | "/mobile/motion.js"
            | "/mobile/terminal.js"
            | "/mobile/manifest.webmanifest"
            | "/mobile/icon.svg"
            | "/manifest.webmanifest"
            | "/favicon.svg"
            | "/favicon.ico"
    )
}

fn asset_entry(path: &str) -> Option<(&'static str, &'static [u8], bool)> {
    let js = "application/javascript; charset=utf-8";
    let css = "text/css; charset=utf-8";
    match path {
        "/" | "/mobile" | "/mobile/" => {
            Some(("text/html; charset=utf-8", INDEX_HTML.as_bytes(), true))
        }
        "/mobile/tokens.css" => Some((css, TOKENS_CSS.as_bytes(), false)),
        "/mobile/layout.css" => Some((css, LAYOUT_CSS.as_bytes(), false)),
        "/mobile/markdown.css" => Some((css, MARKDOWN_CSS.as_bytes(), false)),
        "/mobile/views.css" => Some((css, VIEWS_CSS.as_bytes(), false)),
        "/mobile/app.js" => Some((js, APP_JS.as_bytes(), false)),
        "/mobile/app_workspace.js" => Some((js, APP_WORKSPACE_JS.as_bytes(), false)),
        "/mobile/chat_items.js" => Some((js, CHAT_ITEMS_JS.as_bytes(), false)),
        "/mobile/highlight.js" => Some((js, HIGHLIGHT_JS.as_bytes(), false)),
        "/mobile/icons.js" => Some((js, ICONS_JS.as_bytes(), false)),
        "/mobile/markdown.js" => Some((js, MARKDOWN_JS.as_bytes(), false)),
        "/mobile/modals.js" => Some((js, MODALS_JS.as_bytes(), false)),
        "/mobile/motion.js" => Some((js, MOTION_JS.as_bytes(), false)),
        "/mobile/terminal.js" => Some((js, TERMINAL_JS.as_bytes(), false)),
        "/mobile/manifest.webmanifest" | "/manifest.webmanifest" => Some((
            "application/manifest+json; charset=utf-8",
            MANIFEST_JSON.as_bytes(),
            false,
        )),
        "/mobile/icon.svg" | "/favicon.svg" => Some(("image/svg+xml", ICON_SVG.as_bytes(), false)),
        _ => None,
    }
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

    if path == "/favicon.ico" {
        return write_http_response(stream, 204, "image/x-icon", &[], b"", keep_alive).await;
    }

    let Some((content_type, body, is_html)) = asset_entry(path) else {
        return write_json_response(
            stream,
            404,
            json_err(404, "web asset not found").1,
            keep_alive,
        )
        .await;
    };

    let mut extra = vec![("Cache-Control", "no-store".to_string())];
    if is_html {
        extra.push(("Content-Security-Policy", HTML_CSP.to_string()));
    }
    write_http_response(stream, 200, content_type, &extra, body, keep_alive).await
}
