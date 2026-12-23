//! `zhuye_api_client` —— HTTP / REST / GraphQL 调试、OpenAPI 探索与本地 Webhook 捕获 MCP 服务。

pub mod config;
pub mod spec;
pub mod webhook;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine as _;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::Method;
use reqwest::redirect::Policy;
use serde_json::{Value, json};
use sha2::Sha256;
use zhuye_plugin_mcp::{
    mutating_tool, opt_bool, opt_str, opt_u64, readonly_tool, req_str, resolve_path,
    tool_json_result,
};
use zhuye_sanitize::redact_string;

use crate::config::{ApiConfig, validate_target_url};
use crate::spec::{diff_json_values, extract_json_path, inspect_openapi_spec};
use crate::webhook::{WebhookHub, interpolate_vars, load_envs, redact_env_map, save_envs};

type HmacSha256 = Hmac<Sha256>;

/// 暴露全部 `api_*` MCP 工具清单。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            mutating_tool(
                "api_request",
                "发送结构化 HTTP/REST/GraphQL 请求（支持 Bearer/Basic/HMAC 鉴权、环境变量 {{var}} 模板替换、JSON 路径抽取、响应耗时与敏感头自动脱敏）。",
                json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string" },
                        "method": { "type": "string", "default": "GET" },
                        "headers": { "type": "object", "additionalProperties": { "type": "string" } },
                        "query": { "type": "object", "additionalProperties": { "type": "string" } },
                        "body_json": { "description": "JSON 请求体" },
                        "body_text": { "type": "string", "description": "纯文本请求体" },
                        "graphql": {
                            "type": "object",
                            "properties": {
                                "query": { "type": "string" },
                                "variables": { "type": "object" },
                                "operationName": { "type": "string" }
                            }
                        },
                        "auth": {
                            "type": "object",
                            "description": "{\"type\":\"bearer\",\"token\":\"...\"} | {\"type\":\"basic\",\"username\":\"...\",\"password\":\"...\"} | {\"type\":\"hmac_sha256\",\"secret\":\"...\",\"header\":\"X-Signature\"}"
                        },
                        "env_name": { "type": "string", "description": "从已保存的环境档案加载 {{var}} 变量" },
                        "extract": { "type": "string", "description": "从 JSON 响应提取指定路径（如 data.items.0.id 或 /data/id）" },
                        "follow_redirects": { "type": "boolean", "default": true }
                    },
                    "required": ["url"]
                }),
                false,
            ),
            mutating_tool(
                "api_batch_compare",
                "向两个端点（如 staging vs prod 或修改前后本地服务）并发发请求，返回状态码、延迟差异与深层 JSON 结构 diff。",
                json!({
                    "type": "object",
                    "properties": {
                        "left_url": { "type": "string" },
                        "right_url": { "type": "string" },
                        "method": { "type": "string", "default": "GET" },
                        "headers": { "type": "object", "additionalProperties": { "type": "string" } },
                        "body_json": {},
                        "env_name": { "type": "string" }
                    },
                    "required": ["left_url", "right_url"]
                }),
                false,
            ),
            readonly_tool(
                "api_openapi_inspect",
                "解析本地或远程 OpenAPI 3.x / Swagger 2.0 JSON 文档，按路径/方法/tag 搜索端点或展开单个 operationId 的完整 $ref 参数与响应 schema。",
                json!({
                    "type": "object",
                    "properties": {
                        "source": { "type": "string", "description": "本地文件路径或 http(s):// URL" },
                        "path_contains": { "type": "string" },
                        "method": { "type": "string" },
                        "tag": { "type": "string" },
                        "operation_id": { "type": "string", "description": "精确查看某操作完整 schema" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 200, "default": 40 }
                    },
                    "required": ["source"]
                }),
            ),
            mutating_tool(
                "api_env_manage",
                "管理 api-client 环境档案与变量模板（list / get / set / delete），供 {{base_url}} 等复用，敏感字段自动遮蔽回显。",
                json!({
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["list", "get", "set", "delete"] },
                        "env_name": { "type": "string" },
                        "vars": { "type": "object", "additionalProperties": { "type": "string" } }
                    },
                    "required": ["action"]
                }),
                false,
            ),
            mutating_tool(
                "api_webhook_listen",
                "在 127.0.0.1 启动临时 HTTP Webhook / OAuth 回调捕获器，记录到来的方法、路径、请求头与正文。",
                json!({
                    "type": "object",
                    "properties": {
                        "port": { "type": "integer", "minimum": 0, "maximum": 65535, "default": 0 }
                    }
                }),
                false,
            ),
            readonly_tool(
                "api_webhook_inspect",
                "查询当前活跃本地 Webhook 监听器与已捕获的回调请求列表（支持按路径与 listener_id 过滤）。",
                json!({
                    "type": "object",
                    "properties": {
                        "listener_id": { "type": "string" },
                        "path_contains": { "type": "string" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 },
                        "clear": { "type": "boolean", "default": false }
                    }
                }),
            ),
            mutating_tool(
                "api_webhook_stop",
                "停止指定的本地 Webhook 监听器（省略 listener_id 时停止全部）。",
                json!({
                    "type": "object",
                    "properties": {
                        "listener_id": { "type": "string" }
                    }
                }),
                false,
            ),
        ]
    })
}

/// 异步派发 `api_*` 工具调用。
pub async fn dispatch_tool(
    name: &str,
    args: &Value,
    cfg: &ApiConfig,
    hub: &Arc<WebhookHub>,
) -> Value {
    match name {
        "api_request" => tool_json_result(handle_request(args, cfg).await),
        "api_batch_compare" => tool_json_result(handle_batch_compare(args, cfg).await),
        "api_openapi_inspect" => tool_json_result(handle_openapi(args, cfg).await),
        "api_env_manage" => tool_json_result(handle_env_manage(args)),
        "api_webhook_listen" => {
            let port = opt_u64(args, "port", 0).min(65535) as u16;
            tool_json_result(hub.start_listener(port).await)
        }
        "api_webhook_inspect" => {
            let lid = opt_str(args, "listener_id");
            let psub = opt_str(args, "path_contains");
            let limit = opt_u64(args, "limit", 20).clamp(1, 100) as usize;
            let clear = opt_bool(args, "clear", false);
            zhuye_plugin_mcp::ok_json(&hub.inspect(lid, psub, limit, clear))
        }
        "api_webhook_stop" => {
            let lid = opt_str(args, "listener_id");
            zhuye_plugin_mcp::ok_json(&hub.stop(lid))
        }
        other => zhuye_plugin_mcp::err_text(format!("unknown tool: {other}")),
    }
}

async fn handle_request(args: &Value, cfg: &ApiConfig) -> Result<Value, String> {
    let vars = opt_str(args, "env_name")
        .and_then(|name| load_envs().get(name).cloned())
        .unwrap_or_default();
    let raw_url = interpolate_vars(req_str(args, "url")?, &vars);
    let method_str = opt_str(args, "method")
        .unwrap_or("GET")
        .to_ascii_uppercase();
    let headers_obj = args.get("headers").and_then(Value::as_object).cloned();
    let query_obj = args.get("query").and_then(Value::as_object).cloned();
    let body_json = args.get("body_json").cloned();
    let body_text = opt_str(args, "body_text").map(|s| interpolate_vars(s, &vars));
    let graphql = args.get("graphql").cloned();
    let auth = args.get("auth").cloned();
    let follow_redirects = opt_bool(args, "follow_redirects", true);

    let res = execute_http(
        cfg,
        &raw_url,
        &method_str,
        headers_obj.as_ref(),
        query_obj.as_ref(),
        body_json.as_ref(),
        body_text.as_deref(),
        graphql.as_ref(),
        auth.as_ref(),
        &vars,
        follow_redirects,
    )
    .await?;

    if let Some(extract_path) = opt_str(args, "extract") {
        let extracted = res
            .get("bodyJson")
            .and_then(|j| extract_json_path(j, extract_path))
            .cloned()
            .unwrap_or(Value::Null);
        let mut out = res;
        out["extracted"] = extracted;
        return Ok(out);
    }
    Ok(res)
}

#[allow(clippy::too_many_arguments)]
async fn execute_http(
    cfg: &ApiConfig,
    raw_url: &str,
    method_str: &str,
    headers_obj: Option<&serde_json::Map<String, Value>>,
    query_obj: Option<&serde_json::Map<String, Value>>,
    body_json: Option<&Value>,
    body_text: Option<&str>,
    graphql: Option<&Value>,
    auth: Option<&Value>,
    vars: &BTreeMap<String, String>,
    follow_redirects: bool,
) -> Result<Value, String> {
    let initial_method = Method::from_bytes(method_str.as_bytes())
        .map_err(|e| format!("无效 HTTP 方法 `{method_str}`: {e}"))?;

    let mut base_headers: Vec<(String, String)> = Vec::new();
    if let Some(hdrs) = headers_obj {
        for (k, v) in hdrs {
            let raw = v
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| v.to_string());
            base_headers.push((k.clone(), interpolate_vars(&raw, vars)));
        }
    }

    let mut current_method = if graphql.is_some() && initial_method == Method::GET {
        Method::POST
    } else {
        initial_method
    };
    let mut current_content_type: Option<&'static str> = None;
    let mut current_body: Option<String> = None;
    let mut payload_bytes_for_hmac = Vec::new();
    if let Some(gql) = graphql {
        let body_str = serde_json::to_string(gql).map_err(|e| e.to_string())?;
        payload_bytes_for_hmac = body_str.as_bytes().to_vec();
        current_content_type = Some("application/json");
        current_body = Some(body_str);
    } else if let Some(bj) = body_json {
        let body_str =
            interpolate_vars(&serde_json::to_string(bj).map_err(|e| e.to_string())?, vars);
        payload_bytes_for_hmac = body_str.as_bytes().to_vec();
        current_content_type = Some("application/json");
        current_body = Some(body_str);
    } else if let Some(bt) = body_text {
        payload_bytes_for_hmac = bt.as_bytes().to_vec();
        current_body = Some(bt.to_string());
    }

    if let Some(a) = auth {
        let kind = a
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        match kind.as_str() {
            "bearer" => {
                let tok = a.get("token").and_then(Value::as_str).unwrap_or("");
                base_headers.push((
                    "Authorization".to_string(),
                    format!("Bearer {}", interpolate_vars(tok, vars)),
                ));
            }
            "basic" => {
                let u = a.get("username").and_then(Value::as_str).unwrap_or("");
                let p = a.get("password").and_then(Value::as_str).unwrap_or("");
                let creds = format!(
                    "{}:{}",
                    interpolate_vars(u, vars),
                    interpolate_vars(p, vars)
                );
                let encoded = base64::engine::general_purpose::STANDARD.encode(creds.as_bytes());
                base_headers.push(("Authorization".to_string(), format!("Basic {encoded}")));
            }
            "hmac_sha256" => {
                let sec = a.get("secret").and_then(Value::as_str).unwrap_or("");
                let hdr = a
                    .get("header")
                    .and_then(Value::as_str)
                    .unwrap_or("X-Signature-256");
                let sec_resolved = interpolate_vars(sec, vars);
                let mut mac = HmacSha256::new_from_slice(sec_resolved.as_bytes())
                    .map_err(|e| format!("初始化 HMAC 密钥失败: {e}"))?;
                mac.update(&payload_bytes_for_hmac);
                let sig = hex::encode(mac.finalize().into_bytes());
                base_headers.push((hdr.to_string(), format!("sha256={sig}")));
            }
            other => return Err(format!("不支持的 auth.type: `{other}`")),
        }
    }

    let query_pairs: Vec<(String, String)> = query_obj
        .map(|q| {
            q.iter()
                .map(|(k, v)| {
                    let raw = v
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| v.to_string());
                    (k.clone(), interpolate_vars(&raw, vars))
                })
                .collect()
        })
        .unwrap_or_default();

    let mut current_url_str = raw_url.to_string();
    let mut initial_origin: Option<(String, String, Option<u16>)> = None;
    let mut is_first_hop = true;
    let max_hops = if follow_redirects { 5 } else { 0 };
    let started = Instant::now();
    let resp = {
        let mut hop = 0usize;
        loop {
            let (url, pinned_addrs) =
                validate_target_url(&current_url_str, cfg.allow_private_networks).await?;
            let origin = (
                url.scheme().to_string(),
                url.host_str().unwrap_or("").to_ascii_lowercase(),
                url.port_or_known_default(),
            );
            let same_origin = match &initial_origin {
                None => {
                    initial_origin = Some(origin);
                    true
                }
                Some(orig) => *orig == origin,
            };
            let mut builder = reqwest::Client::builder()
                .timeout(Duration::from_secs(cfg.timeout_secs))
                .redirect(Policy::none())
                .user_agent(&cfg.default_user_agent);
            if !pinned_addrs.is_empty()
                && let Some(domain) = url.host_str()
            {
                builder = builder.resolve_to_addrs(domain, &pinned_addrs);
            }
            let client = builder
                .build()
                .map_err(|e| format!("构造 HTTP 客户端失败: {e}"))?;

            let mut req = client.request(current_method.clone(), url.clone());
            if is_first_hop && !query_pairs.is_empty() {
                req = req.query(&query_pairs);
            }
            for (k, v) in &base_headers {
                if !same_origin
                    && matches!(
                        k.to_ascii_lowercase().as_str(),
                        "authorization" | "proxy-authorization" | "cookie"
                    )
                {
                    continue;
                }
                req = req.header(k.as_str(), v.as_str());
            }
            if let Some(body) = &current_body {
                if let Some(ct) = current_content_type {
                    req = req.header("Content-Type", ct);
                }
                req = req.body(body.clone());
            }

            let resp = req
                .send()
                .await
                .map_err(|e| format!("HTTP 请求失败: {e}"))?;
            let status_code = resp.status().as_u16();
            if follow_redirects
                && matches!(status_code, 301 | 302 | 303 | 307 | 308)
                && let Some(loc_raw) = resp.headers().get(reqwest::header::LOCATION)
            {
                if hop >= max_hops {
                    return Err(format!("重定向次数超过上限（{max_hops}）"));
                }
                let loc = loc_raw
                    .to_str()
                    .map_err(|_| "重定向 Location 头包含非法 UTF-8".to_string())?;
                let next_url = url
                    .join(loc)
                    .map_err(|e| format!("无效重定向 Location `{loc}`: {e}"))?;
                if status_code == 303
                    || (matches!(status_code, 301 | 302) && current_method == Method::POST)
                {
                    current_method = Method::GET;
                    current_body = None;
                    current_content_type = None;
                }
                current_url_str = next_url.to_string();
                is_first_hop = false;
                hop += 1;
                continue;
            }
            break resp;
        }
    };
    let elapsed_ms = started.elapsed().as_millis() as u64;
    let status = resp.status().as_u16();
    let final_url = resp.url().to_string();

    let mut resp_headers = BTreeMap::new();
    for (k, v) in resp.headers() {
        let name = k.as_str().to_ascii_lowercase();
        let val = v.to_str().unwrap_or("<binary>");
        let redacted = if cfg.redact_auth_headers
            && matches!(
                name.as_str(),
                "authorization" | "proxy-authorization" | "set-cookie" | "x-api-key"
            ) {
            "***".to_string()
        } else {
            val.to_string()
        };
        resp_headers.insert(name, redacted);
    }

    let max_bytes = cfg.max_body_kb * 1024;
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("读取响应体失败: {e}"))?;
    let truncated = bytes.len() > max_bytes;
    let slice = &bytes[..bytes.len().min(max_bytes)];
    let raw_text = String::from_utf8_lossy(slice).into_owned();
    let safe_text = if cfg.redact_auth_headers {
        redact_string(&raw_text)
    } else {
        raw_text
    };
    let parsed_json = (!truncated)
        .then(|| serde_json::from_str::<Value>(&safe_text).ok())
        .flatten();

    Ok(json!({
        "status": status,
        "finalUrl": final_url,
        "elapsedMs": elapsed_ms,
        "headers": resp_headers,
        "truncated": truncated,
        "bodyBytes": bytes.len(),
        "bodyJson": parsed_json,
        "bodyText": if parsed_json.is_some() { Value::Null } else { Value::String(safe_text) },
    }))
}

async fn handle_batch_compare(args: &Value, cfg: &ApiConfig) -> Result<Value, String> {
    let vars = opt_str(args, "env_name")
        .and_then(|name| load_envs().get(name).cloned())
        .unwrap_or_default();
    let left_url = interpolate_vars(req_str(args, "left_url")?, &vars);
    let right_url = interpolate_vars(req_str(args, "right_url")?, &vars);
    let method = opt_str(args, "method")
        .unwrap_or("GET")
        .to_ascii_uppercase();
    let headers_obj = args.get("headers").and_then(Value::as_object).cloned();
    let body_json = args.get("body_json").cloned();

    let (l_res, r_res) = tokio::join!(
        execute_http(
            cfg,
            &left_url,
            &method,
            headers_obj.as_ref(),
            None,
            body_json.as_ref(),
            None,
            None,
            None,
            &vars,
            true
        ),
        execute_http(
            cfg,
            &right_url,
            &method,
            headers_obj.as_ref(),
            None,
            body_json.as_ref(),
            None,
            None,
            None,
            &vars,
            true
        )
    );
    let left = l_res?;
    let right = r_res?;
    let mut json_diffs = Vec::new();
    if let (Some(lj), Some(rj)) = (
        left.get("bodyJson").filter(|v| !v.is_null()),
        right.get("bodyJson").filter(|v| !v.is_null()),
    ) {
        diff_json_values(lj, rj, "", &mut json_diffs);
    }

    Ok(json!({
        "left": { "url": left_url, "status": left["status"], "elapsedMs": left["elapsedMs"] },
        "right": { "url": right_url, "status": right["status"], "elapsedMs": right["elapsedMs"] },
        "statusMatch": left["status"] == right["status"],
        "diffCount": json_diffs.len(),
        "diffs": json_diffs,
    }))
}

async fn handle_openapi(args: &Value, cfg: &ApiConfig) -> Result<Value, String> {
    let source = req_str(args, "source")?;
    let doc: Value = if source.starts_with("http://") || source.starts_with("https://") {
        let resp = execute_http(
            cfg,
            source,
            "GET",
            None,
            None,
            None,
            None,
            None,
            None,
            &BTreeMap::new(),
            true,
        )
        .await?;
        resp.get("bodyJson")
            .filter(|v| !v.is_null())
            .cloned()
            .ok_or_else(|| "远程 OpenAPI 地址未返回有效 JSON 文档".to_string())?
    } else {
        let path = resolve_path(source, false)?;
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| format!("读取 OpenAPI 文件 {} 失败: {e}", path.display()))?;
        serde_json::from_str(&raw).map_err(|e| format!("解析 OpenAPI JSON 失败: {e}"))?
    };

    let limit = opt_u64(args, "limit", 40).clamp(1, 200) as usize;
    inspect_openapi_spec(
        &doc,
        opt_str(args, "path_contains"),
        opt_str(args, "method"),
        opt_str(args, "tag"),
        opt_str(args, "operation_id"),
        limit,
    )
}

fn handle_env_manage(args: &Value) -> Result<Value, String> {
    let action = req_str(args, "action")?.to_ascii_lowercase();
    let mut store = load_envs();
    match action.as_str() {
        "list" => {
            let summary: BTreeMap<String, BTreeMap<String, String>> = store
                .iter()
                .map(|(k, v)| (k.clone(), redact_env_map(v)))
                .collect();
            Ok(json!({ "environments": summary }))
        }
        "get" => {
            let name = req_str(args, "env_name")?;
            let vars = store
                .get(name)
                .ok_or_else(|| format!("环境档案 `{name}` 不存在"))?;
            Ok(json!({ "envName": name, "vars": redact_env_map(vars) }))
        }
        "set" => {
            let name = req_str(args, "env_name")?;
            let incoming = args
                .get("vars")
                .and_then(Value::as_object)
                .ok_or_else(|| "set 操作需要 vars 对象".to_string())?;
            let entry = store.entry(name.to_string()).or_default();
            for (k, v) in incoming {
                let s = v
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| v.to_string());
                entry.insert(k.clone(), s);
            }
            let saved_keys = entry.len();
            save_envs(&store)?;
            Ok(json!({ "envName": name, "savedKeys": saved_keys }))
        }
        "delete" => {
            let name = req_str(args, "env_name")?;
            let removed = store.remove(name).is_some();
            save_envs(&store)?;
            Ok(json!({ "envName": name, "removed": removed }))
        }
        other => Err(format!(
            "未知 action `{other}`（支持 list / get / set / delete）"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn ssrf_blocks_localhost_by_default_and_allows_when_enabled() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/ping"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "ok": true,
                "nested": { "id": 42 }
            })))
            .mount(&server)
            .await;

        let hub = Arc::new(WebhookHub::default());
        let strict_cfg = ApiConfig::default();
        let blocked = dispatch_tool(
            "api_request",
            &json!({ "url": format!("{}/ping", server.uri()) }),
            &strict_cfg,
            &hub,
        )
        .await;
        assert_eq!(blocked["isError"], json!(true));
        assert!(
            blocked["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("安全策略")
        );

        let local_cfg = ApiConfig {
            allow_private_networks: true,
            ..Default::default()
        };
        let ok = dispatch_tool(
            "api_request",
            &json!({
                "url": format!("{}/ping", server.uri()),
                "extract": "nested.id"
            }),
            &local_cfg,
            &hub,
        )
        .await;
        assert_eq!(ok["isError"], json!(false));
        assert!(
            ok["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("\"extracted\": 42")
        );
    }

    #[tokio::test]
    async fn webhook_hub_captures_and_stops_cleanly() {
        let hub = Arc::new(WebhookHub::default());
        let cfg = ApiConfig {
            allow_private_networks: true,
            ..Default::default()
        };

        let started = dispatch_tool("api_webhook_listen", &json!({ "port": 0 }), &cfg, &hub).await;
        assert_eq!(started["isError"], json!(false));
        let info: Value =
            serde_json::from_str(started["content"][0]["text"].as_str().unwrap()).unwrap();
        let url = info["url"].as_str().unwrap();

        let sent = dispatch_tool(
            "api_request",
            &json!({
                "url": format!("{url}/hook/test"),
                "method": "POST",
                "body_json": { "event": "push" }
            }),
            &cfg,
            &hub,
        )
        .await;
        assert_eq!(sent["isError"], json!(false));

        let inspected = dispatch_tool("api_webhook_inspect", &json!({}), &cfg, &hub).await;
        let txt = inspected["content"][0]["text"].as_str().unwrap();
        assert!(txt.contains("/hook/test"));
        assert!(txt.contains("push"));

        let stopped = dispatch_tool("api_webhook_stop", &json!({}), &cfg, &hub).await;
        assert_eq!(stopped["isError"], json!(false));
    }

    #[test]
    fn openapi_and_json_diff_work_offline() {
        let spec = json!({
            "openapi": "3.0.3",
            "info": { "title": "Demo", "version": "1.0.0" },
            "components": {
                "schemas": {
                    "User": { "type": "object", "properties": { "id": { "type": "integer" } } }
                }
            },
            "paths": {
                "/users": {
                    "get": {
                        "operationId": "listUsers",
                        "tags": ["users"],
                        "responses": {
                            "200": { "description": "ok", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/User" } } } }
                        }
                    }
                }
            }
        });
        let res = inspect_openapi_spec(&spec, None, None, None, Some("listUsers"), 10).unwrap();
        assert_eq!(res["matchedOperations"], json!(1));
        assert_eq!(
            res["operations"][0]["responses"]["200"]["content"]["application/json"]["schema"]["type"],
            json!("object")
        );

        let mut diffs = Vec::new();
        diff_json_values(
            &json!({"a": 1, "b": [1, 2]}),
            &json!({"a": 2, "b": [1, 3], "c": true}),
            "",
            &mut diffs,
        );
        assert_eq!(diffs.len(), 3);
    }

    #[tokio::test]
    async fn blocks_ssrf_edge_cases_and_strips_sensitive_headers_on_cross_origin_redirect() {
        assert!(
            validate_target_url("http://240.0.0.1/", false)
                .await
                .is_err()
        );
        assert!(
            validate_target_url("http://localhost./", false)
                .await
                .is_err()
        );
        assert!(
            validate_target_url("http://[::ffff:169.254.169.254]/latest/meta-data", false)
                .await
                .is_err()
        );

        let origin_b = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/dest"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "ok": true })))
            .mount(&origin_b)
            .await;

        let origin_a = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/start"))
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("Location", format!("{}/dest", origin_b.uri())),
            )
            .mount(&origin_a)
            .await;

        let cfg = ApiConfig {
            allow_private_networks: true,
            ..Default::default()
        };
        let mut hdrs = serde_json::Map::new();
        hdrs.insert("Cookie".to_string(), json!("sid=secret"));
        let res = execute_http(
            &cfg,
            &format!("{}/start", origin_a.uri()),
            "POST",
            Some(&hdrs),
            None,
            Some(&json!({"hello": "world"})),
            None,
            None,
            Some(&json!({"type": "bearer", "token": "tok_secret"})),
            &BTreeMap::new(),
            true,
        )
        .await
        .unwrap();
        assert_eq!(res["status"], json!(200));

        let received = origin_b.received_requests().await.unwrap();
        assert_eq!(received.len(), 1);
        assert_eq!(received[0].method.as_str(), "GET");
        assert!(received[0].body.is_empty());
        assert!(received[0].headers.get("authorization").is_none());
        assert!(received[0].headers.get("cookie").is_none());
    }
}
