//! HAR 解析：把浏览器 / 代理抓包归并为 API 面（host、端点模板、状态码、鉴权方式、第三方域）。
//!
//! HAR 是不可信 JSON：结构缺失按空处理，超过 `max_entries` 的条目截断并计数，任何位置都不 panic。

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

const MAX_ENDPOINTS: usize = 2000;
const MAX_HOSTS: usize = 500;
const MAX_PARAMS: usize = 200;

static ID_SEGMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+$").unwrap());
static UUID_SEGMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$")
        .unwrap()
});
static HEX_SEGMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[0-9a-fA-F]{16,}$").unwrap());
static LONG_SEGMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_\-]{24,}$").unwrap());

fn str<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// 把 URL 拆成 `(scheme, host, 路径, 查询串)`；解析不了主机时返回 `None`。
fn split_url(url: &str) -> Option<(&str, &str, &str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (host, tail) = rest.split_at(end);
    if host.is_empty() {
        return None;
    }
    let (path, query) = match tail.split_once('?') {
        Some((p, q)) => (p, q),
        None => (tail, ""),
    };
    Some((
        scheme,
        host,
        if path.is_empty() { "/" } else { path },
        query,
    ))
}

/// 把路径里的具体取值归一为模板：纯数字 → `{id}`，UUID → `{uuid}`，长十六进制 → `{hash}`，长随机串 → `{token}`。
fn path_template(path: &str) -> String {
    path.split('/')
        .map(|seg| {
            if ID_SEGMENT.is_match(seg) {
                "{id}"
            } else if UUID_SEGMENT.is_match(seg) {
                "{uuid}"
            } else if HEX_SEGMENT.is_match(seg) {
                "{hash}"
            } else if LONG_SEGMENT.is_match(seg) {
                "{token}"
            } else {
                seg
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// 值鉴权头 / 凭据头的名字（小写）。
/// 端点聚合：同一主机上的同一方法 + 路径模板。
struct EndpointAgg {
    key: String,
    host: String,
    count: usize,
    codes: Vec<u64>,
    mimes: Vec<String>,
}

fn auth_header(name: &str) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "authorization" => Some("authorization"),
        "x-api-key" | "api-key" | "apikey" | "x-auth-token" | "x-access-token"
        | "private-token" => Some("credential"),
        _ => None,
    }
}

/// 解析 HAR 1.2 JSON，最多统计 `max_entries` 条请求。
pub fn parse_har(bytes: &[u8], max_entries: usize) -> Result<Value, String> {
    let v: Value = serde_json::from_slice(bytes).map_err(|e| format!("HAR 不是合法 JSON: {e}"))?;
    let entries = v
        .pointer("/log/entries")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();

    let mut hosts: Vec<(String, usize)> = Vec::new();
    let mut endpoints: Vec<EndpointAgg> = Vec::new();
    let mut schemes = Vec::new();
    let mut credential_headers = Vec::new();
    let mut third = Vec::new();
    let mut statuses: Vec<(u64, usize)> = Vec::new();
    let mut mimes: Vec<(String, usize)> = Vec::new();
    let mut params = Vec::new();
    let mut cookies = 0usize;
    let mut post_bodies = 0usize;

    let take = v
        .pointer("/log/entries")
        .and_then(Value::as_array)
        .map_or(0, |a| a.len())
        .min(max_entries);
    for entry in entries.iter().take(take) {
        let req = entry.get("request").unwrap_or(&Value::Null);
        let resp = entry.get("response").unwrap_or(&Value::Null);
        let method = str(req, "method").unwrap_or("GET").to_ascii_uppercase();
        let (host, template) = match str(req, "url").and_then(split_url) {
            Some((_, h, p, q)) => {
                if !q.is_empty() {
                    for pair in q.split('&').take(50) {
                        if let Some(k) = pair.split('=').next().filter(|k| !k.is_empty())
                            && !params.iter().any(|p: &String| p == k)
                            && params.len() < MAX_PARAMS
                        {
                            params.push(k.to_string());
                        }
                    }
                }
                (h.to_string(), path_template(p))
            }
            None => (String::new(), String::new()),
        };
        if !host.is_empty() && hosts.len() < MAX_HOSTS {
            match hosts.iter_mut().find(|(h, _)| *h == host) {
                Some((_, n)) => *n += 1,
                None => hosts.push((host.clone(), 1)),
            }
            if !third.contains(&host) {
                third.push(host.clone());
            }
        }
        let status = resp.get("status").and_then(Value::as_u64);
        if let Some(code) = status {
            match statuses.iter_mut().find(|(c, _)| *c == code) {
                Some((_, n)) => *n += 1,
                None => statuses.push((code, 1)),
            }
        }
        let mime = resp.pointer("/content/mimeType").and_then(Value::as_str);
        if let Some(m) = mime {
            let base = m.split(';').next().unwrap_or("").trim().to_string();
            if !base.is_empty() {
                match mimes.iter_mut().find(|(x, _)| *x == base) {
                    Some((_, n)) => *n += 1,
                    None => mimes.push((base, 1)),
                }
            }
        }
        if let Some(headers) = req.get("headers").and_then(Value::as_array) {
            for h in headers.iter().take(200) {
                let (Some(name), Some(value)) = (str(h, "name"), str(h, "value")) else {
                    continue;
                };
                match auth_header(name) {
                    Some("authorization") => {
                        if let Some(scheme) = value.split_whitespace().next()
                            && !schemes.iter().any(|s: &String| s == scheme)
                        {
                            schemes.push(scheme.to_string());
                        }
                    }
                    Some(_) => {
                        let lower = name.to_ascii_lowercase();
                        if !credential_headers.contains(&lower) {
                            credential_headers.push(lower);
                        }
                    }
                    None => {}
                }
            }
        }
        if req.pointer("/postData/text").is_some() || req.pointer("/postData/postData").is_some() {
            post_bodies += 1;
        }
        if let Some(c) = req.pointer("/cookies").and_then(Value::as_array) {
            cookies += c.len();
        }
        if !host.is_empty() {
            let key = format!("{method} {template}");
            let room = endpoints.len() < MAX_ENDPOINTS;
            match endpoints
                .iter_mut()
                .find(|e| e.key == key && e.host == host)
            {
                Some(e) => {
                    let EndpointAgg {
                        key: _,
                        host: _,
                        count: n,
                        codes,
                        mimes: ms,
                    } = e;
                    *n += 1;
                    if let Some(code) = status
                        && !codes.contains(&code)
                    {
                        codes.push(code);
                    }
                    if let Some(m) = mime
                        && !ms.iter().any(|x| x == m)
                    {
                        ms.push(m.chars().take(80).collect());
                    }
                }
                None if room => endpoints.push(EndpointAgg {
                    key,
                    host: host.clone(),
                    count: 1,
                    codes: status.into_iter().collect(),
                    mimes: mime
                        .into_iter()
                        .map(|m| m.chars().take(80).collect())
                        .collect(),
                }),
                None => {}
            }
        }
    }

    hosts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    endpoints.sort_by(|a, b| b.count.cmp(&a.count).then(a.key.cmp(&b.key)));
    statuses.sort_by_key(|a| std::cmp::Reverse(a.1));
    mimes.sort_by_key(|a| std::cmp::Reverse(a.1));
    params.sort();
    let primary = hosts.first().map(|(h, _)| h.clone());
    let third_party: Vec<&String> = third
        .iter()
        .filter(|h| Some(h.as_str()) != primary.as_deref())
        .collect();
    let count_map = |items: Vec<(u64, usize)>| -> Value {
        Value::Object(
            items
                .into_iter()
                .map(|(k, n)| (k.to_string(), json!(n)))
                .collect(),
        )
    };
    let mime_map = |items: Vec<(String, usize)>| -> Value {
        Value::Object(items.into_iter().map(|(k, n)| (k, json!(n))).collect())
    };

    Ok(json!({
        "entries": take,
        "truncated": entries.len() > take,
        "hosts": hosts.into_iter().map(|(host, count)| json!({ "host": host, "count": count })).collect::<Vec<_>>(),
        "endpoints": endpoints.into_iter().map(|e| json!({
            "endpoint": e.key, "host": e.host, "count": e.count, "statuses": e.codes, "mime_types": e.mimes,
        })).collect::<Vec<_>>(),
        "auth": { "schemes": schemes, "credential_headers": credential_headers },
        "third_party_hosts": third_party,
        "status_codes": count_map(statuses),
        "mime_types": mime_map(mimes),
        "query_params": params,
        "cookies": cookies,
        "has_post_bodies": post_bodies > 0,
    }))
}
