//! `zhuye_security_guard` —— 密钥防泄露扫描、依赖 CVE 审计、SAST-Lite 与加密工具 MCP 服务。

pub mod config;
pub mod deps;
pub mod scanners;

use base64::Engine as _;
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::{Digest, Sha256, Sha512};
use zhuye_plugin_mcp::{
    opt_bool, opt_str, opt_u64, readonly_tool, req_str, resolve_path, tool_json_result,
};

use crate::config::SecurityConfig;
use crate::deps::audit_dependencies;
use crate::scanners::{scan_path_sast, scan_path_secrets, scan_text_for_secrets};

type HmacSha256 = Hmac<Sha256>;

/// 暴露全部 `sec_*` MCP 工具清单。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            readonly_tool(
                "sec_scan_secrets",
                "扫描目录、文件或指定文本中的硬编码凭据与高熵密钥（30+ 规则 + 香农熵；所有命中均严格打码，绝不回显原始密钥）。",
                json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "要扫描的文件或工作区目录绝对路径（与 text 二选一，请勿省略为 .）" },
                        "text": { "type": "string", "description": "直接传入待检查文本（与 path 二选一）" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 500, "default": 100 }
                    }
                }),
            ),
            readonly_tool(
                "sec_audit_dependencies",
                "解析 Cargo.lock / package-lock.json / requirements.txt / go.mod，统计重复版本与不安全源并可选批量查询 OSV.dev CVE 漏洞。",
                json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "目标锁文件或工作区根目录绝对路径" },
                        "online_osv": { "type": "boolean", "default": true }
                    },
                    "required": ["path"]
                }),
            ),
            readonly_tool(
                "sec_scan_sast",
                "多语言轻量静态安全模式扫描（Rust unsafe/shell、JS eval/XSS、Python pickle/yaml/shell=True、Dockerfile、GitHub Actions 脚本注入）。",
                json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string", "description": "目标源码文件或工作区根目录绝对路径" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 500, "default": 100 }
                    },
                    "required": ["path"]
                }),
            ),
            readonly_tool(
                "sec_inspect_crypto",
                "离线密码学与校验辅助：解码 JWT 头与载荷（可选 HMAC-SHA256 验签）、计算文件/文本 SHA-256/SHA-512/HMAC-SHA256。",
                json!({
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["jwt_decode", "hash_file", "hash_text", "hmac_sha256"] },
                        "input": { "type": "string", "description": "JWT 字符串、文件路径或待摘要文本" },
                        "secret": { "type": "string", "description": "可选 HS256 密钥（用于 JWT 验签或 hmac_sha256）" }
                    },
                    "required": ["action", "input"]
                }),
            ),
        ]
    })
}

/// 异步派发 `sec_*` 工具调用。
pub async fn dispatch_tool(name: &str, args: &Value, cfg: &SecurityConfig) -> Value {
    match name {
        "sec_scan_secrets" => tool_json_result(handle_scan_secrets(args, cfg)),
        "sec_audit_dependencies" => tool_json_result(handle_audit_deps(args, cfg).await),
        "sec_scan_sast" => tool_json_result(handle_scan_sast(args, cfg)),
        "sec_inspect_crypto" => tool_json_result(handle_crypto(args)),
        other => zhuye_plugin_mcp::err_text(format!("unknown tool: {other}")),
    }
}

fn handle_scan_secrets(args: &Value, cfg: &SecurityConfig) -> Result<Value, String> {
    let limit = opt_u64(args, "limit", 100).clamp(1, 500) as usize;
    if let Some(text) = opt_str(args, "text") {
        let findings = scan_text_for_secrets(text, "<inline>", cfg.entropy_threshold, limit);
        return Ok(json!({
            "findingCount": findings.len(),
            "findings": findings,
        }));
    }
    let path = resolve_path(req_str(args, "path")?, false)?;
    scan_path_secrets(&path, cfg, limit)
}

async fn handle_audit_deps(args: &Value, cfg: &SecurityConfig) -> Result<Value, String> {
    let path = resolve_path(req_str(args, "path")?, false)?;
    let online = opt_bool(args, "online_osv", cfg.enable_online_osv);
    audit_dependencies(&path, cfg, online).await
}

fn handle_scan_sast(args: &Value, cfg: &SecurityConfig) -> Result<Value, String> {
    let path = resolve_path(req_str(args, "path")?, false)?;
    let limit = opt_u64(args, "limit", 100).clamp(1, 500) as usize;
    scan_path_sast(&path, cfg, limit)
}

fn handle_crypto(args: &Value) -> Result<Value, String> {
    let action = req_str(args, "action")?.to_ascii_lowercase();
    let input = req_str(args, "input")?;
    match action.as_str() {
        "jwt_decode" => decode_jwt(input, opt_str(args, "secret")),
        "hash_file" => {
            const MAX_HASH_FILE_BYTES: u64 = 64 * 1024 * 1024;
            let p = resolve_path(input, false)?;
            let meta = std::fs::metadata(&p)
                .map_err(|e| format!("读取文件元数据 {} 失败: {e}", p.display()))?;
            if meta.len() > MAX_HASH_FILE_BYTES {
                return Err(format!(
                    "文件 {} 大小（{} 字节）超过 hash_file 上限（{} 字节）",
                    p.display(),
                    meta.len(),
                    MAX_HASH_FILE_BYTES
                ));
            }
            let bytes =
                std::fs::read(&p).map_err(|e| format!("读取文件 {} 失败: {e}", p.display()))?;
            Ok(json!({
                "path": p.display().to_string(),
                "sizeBytes": bytes.len(),
                "sha256": hex::encode(Sha256::digest(&bytes)),
                "sha512": hex::encode(Sha512::digest(&bytes)),
            }))
        }
        "hash_text" => Ok(json!({
            "bytes": input.len(),
            "sha256": hex::encode(Sha256::digest(input.as_bytes())),
            "sha512": hex::encode(Sha512::digest(input.as_bytes())),
        })),
        "hmac_sha256" => {
            let secret = req_str(args, "secret")?;
            let mut mac = HmacSha256::new_from_slice(secret.as_bytes())
                .map_err(|e| format!("无效密钥: {e}"))?;
            mac.update(input.as_bytes());
            Ok(json!({ "hmacSha256": hex::encode(mac.finalize().into_bytes()) }))
        }
        other => Err(format!("未知 action `{other}`")),
    }
}

fn decode_jwt(token: &str, secret: Option<&str>) -> Result<Value, String> {
    let parts: Vec<&str> = token.trim().split('.').collect();
    if parts.len() != 3 {
        return Err("不是标准三段式 JWT（header.payload.signature）".to_string());
    }
    let eng = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let hdr_bytes = eng
        .decode(parts[0])
        .map_err(|e| format!("解码 JWT header 失败: {e}"))?;
    let pay_bytes = eng
        .decode(parts[1])
        .map_err(|e| format!("解码 JWT payload 失败: {e}"))?;
    let header: Value =
        serde_json::from_slice(&hdr_bytes).map_err(|e| format!("解析 header JSON 失败: {e}"))?;
    let payload: Value =
        serde_json::from_slice(&pay_bytes).map_err(|e| format!("解析 payload JSON 失败: {e}"))?;

    let sig_verified = if let Some(sec) = secret
        && header.get("alg").and_then(Value::as_str) == Some("HS256")
        && let Ok(sig_bytes) = eng.decode(parts[2])
        && let Ok(mut mac) = HmacSha256::new_from_slice(sec.as_bytes())
    {
        mac.update(format!("{}.{}", parts[0], parts[1]).as_bytes());
        Some(mac.verify_slice(&sig_bytes).is_ok())
    } else {
        None
    };

    Ok(json!({
        "header": header,
        "payload": payload,
        "signatureVerified": sig_verified,
        "warning": if sig_verified.is_none() { "签名未校验（仅解码）" } else { "" },
    }))
}

/// 评估 `PreToolUse` Hook 事件载荷并返回 `allow` / `inject` / `deny` JSON 决策。
pub fn evaluate_pre_tool_hook(raw: &str, cfg: &SecurityConfig) -> Value {
    let mode = cfg.secret_guard_mode.as_str();
    if mode == "off" {
        return json!({ "decision": "allow" });
    }
    if raw.trim().is_empty() {
        return if mode == "block" {
            json!({
                "decision": "deny",
                "reason": "[security-guard] PreToolUse 载荷为空，block 模式下拒绝放行"
            })
        } else {
            json!({ "decision": "allow" })
        };
    }
    let Ok(ev) = serde_json::from_str::<Value>(raw) else {
        return if mode == "block" {
            json!({
                "decision": "deny",
                "reason": "[security-guard] PreToolUse 载荷 JSON 解析失败，block 模式下拒绝放行"
            })
        } else {
            json!({
                "decision": "inject",
                "content": "[security-guard] PreToolUse 载荷 JSON 解析失败，本次写入未完成密钥扫描"
            })
        };
    };
    let args = ev.get("args").unwrap_or(&Value::Null);
    let file_label = args
        .get("path")
        .or_else(|| args.get("file_path"))
        .and_then(Value::as_str)
        .unwrap_or("<write>");

    let mut text = String::new();
    for key in ["content", "new_string", "source"] {
        if let Some(s) = args.get(key).and_then(Value::as_str) {
            text.push_str(s);
            text.push('\n');
        }
    }
    if text.trim().is_empty() {
        return json!({ "decision": "allow" });
    }

    let hits = scan_text_for_secrets(&text, file_label, cfg.entropy_threshold, 5);
    if hits.is_empty() {
        return json!({ "decision": "allow" });
    }

    let summary: Vec<String> = hits
        .iter()
        .filter_map(|h| {
            let rule = h.get("rule")?.as_str()?;
            let preview = h.get("preview")?.as_str()?;
            Some(format!("{rule} ({preview})"))
        })
        .collect();
    let msg = format!(
        "[security-guard] 在写入 `{file_label}` 中检测到疑似明文密钥: {}。建议使用环境变量或 secret://<key> 引用，不要硬编码在源码中。",
        summary.join(", ")
    );

    if mode == "block" {
        json!({ "decision": "deny", "reason": msg })
    } else {
        json!({ "decision": "inject", "content": msg })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn secret_scanner_masks_hits_and_detects_sast() {
        let dir = TempDir::new().unwrap();
        let fake_gh = format!("ghp_{}", "a1b2c3d4e5f6g7h8i9j0k1l2m3n4o5p6");
        std::fs::write(
            dir.path().join("leak.ts"),
            format!("const token = \"{fake_gh}\";\neval(userInput);\n"),
        )
        .unwrap();

        let cfg = SecurityConfig::default();
        let sec =
            handle_scan_secrets(&json!({ "path": dir.path().to_str().unwrap() }), &cfg).unwrap();
        assert_eq!(sec["findingCount"], json!(1));
        let dumped = serde_json::to_string(&sec).unwrap();
        assert!(
            !dumped.contains(&fake_gh),
            "raw secret must never be echoed"
        );
        assert!(dumped.contains("ghp_***"));

        let sast =
            handle_scan_sast(&json!({ "path": dir.path().to_str().unwrap() }), &cfg).unwrap();
        assert_eq!(sast["findingCount"], json!(1));
        assert_eq!(sast["findings"][0]["rule"], json!("js-eval-or-xss"));
    }

    #[tokio::test]
    async fn audit_dependencies_parses_cargo_lock_and_queries_osv_stub() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/querybatch"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "results": [{ "vulns": [{ "id": "RUSTSEC-2026-0001" }] }]
            })))
            .mount(&server)
            .await;

        let dir = TempDir::new().unwrap();
        std::fs::write(
            dir.path().join("Cargo.lock"),
            "[[package]]\nname = \"demo-crate\"\nversion = \"0.1.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n",
        )
        .unwrap();

        let blocked_cfg = SecurityConfig {
            osv_api_url: format!("{}/v1/querybatch", server.uri()),
            ..Default::default()
        };
        let blocked_res = audit_dependencies(dir.path(), &blocked_cfg, true)
            .await
            .unwrap();
        assert_eq!(blocked_res["osv"]["blocked"], json!(true));

        let cfg = SecurityConfig {
            osv_api_url: format!("{}/v1/querybatch", server.uri()),
            allow_custom_osv_url: true,
            allow_private_networks: true,
            ..Default::default()
        };
        let res = audit_dependencies(dir.path(), &cfg, true).await.unwrap();
        assert_eq!(res["totalDependencies"], json!(1));
        assert_eq!(res["osv"]["vulnerablePackageCount"], json!(1));
    }

    #[test]
    fn jwt_decode_and_hs256_verify_works() {
        let eng = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let h = eng.encode(br#"{"alg":"HS256","typ":"JWT"}"#);
        let p = eng.encode(br#"{"sub":"u1"}"#);
        let mut mac = HmacSha256::new_from_slice(b"mysecret").unwrap();
        mac.update(format!("{h}.{p}").as_bytes());
        let sig = eng.encode(mac.finalize().into_bytes());
        let tok = format!("{h}.{p}.{sig}");

        let ok =
            handle_crypto(&json!({ "action": "jwt_decode", "input": tok, "secret": "mysecret" }))
                .unwrap();
        assert_eq!(ok["signatureVerified"], json!(true));
        assert_eq!(ok["payload"]["sub"], json!("u1"));
    }

    #[test]
    fn pre_tool_hook_warns_and_blocks_on_real_zhuye_events() {
        let fake_gh = format!("ghp_{}", "a1b2c3d4e5f6g7h8i9j0k1l2m3n4o5p6");
        let write_ev = json!({
            "kind": "pre_tool_use",
            "tool": "write",
            "args": { "path": "src/cfg.rs", "content": format!("const TOKEN: &str = \"{fake_gh}\";") }
        })
        .to_string();
        let edit_ev = json!({
            "kind": "pre_tool_use",
            "tool": "edit",
            "args": { "path": "src/cfg.rs", "old_string": "x", "new_string": format!("k=\"{fake_gh}\"") }
        })
        .to_string();
        let nb_ev = json!({
            "kind": "pre_tool_use",
            "tool": "notebook_edit",
            "args": { "action": "edit", "path": "demo.ipynb", "source": format!("api = '{fake_gh}'") }
        })
        .to_string();

        let warn_cfg = SecurityConfig::default();
        for ev in [&write_ev, &edit_ev, &nb_ev] {
            let d = evaluate_pre_tool_hook(ev, &warn_cfg);
            assert_eq!(d["decision"], json!("inject"));
            assert!(d["content"].as_str().unwrap().contains("ghp_***"));
        }

        let block_cfg = SecurityConfig {
            secret_guard_mode: "block".to_string(),
            ..Default::default()
        };
        let d_block = evaluate_pre_tool_hook(&write_ev, &block_cfg);
        assert_eq!(d_block["decision"], json!("deny"));
        assert!(d_block["reason"].as_str().unwrap().contains("ghp_***"));

        let clean = json!({
            "kind": "pre_tool_use",
            "tool": "write",
            "args": { "path": "src/lib.rs", "content": "pub fn ok() -> i32 { 1 }" }
        })
        .to_string();
        assert_eq!(
            evaluate_pre_tool_hook(&clean, &block_cfg)["decision"],
            json!("allow")
        );

        assert_eq!(
            evaluate_pre_tool_hook("{not-json", &block_cfg)["decision"],
            json!("deny")
        );
        assert_eq!(
            evaluate_pre_tool_hook("", &block_cfg)["decision"],
            json!("deny")
        );
        assert_eq!(
            evaluate_pre_tool_hook("{not-json", &warn_cfg)["decision"],
            json!("inject")
        );
    }

    #[tokio::test]
    async fn blocks_unapproved_or_insecure_osv_api_url() {
        let custom_unapproved = SecurityConfig {
            osv_api_url: "https://evil.example/v1/querybatch".to_string(),
            ..Default::default()
        };
        assert!(
            custom_unapproved
                .validate_osv_url()
                .await
                .unwrap_err()
                .contains("allow_custom_osv_url")
        );

        let custom_http = SecurityConfig {
            osv_api_url: "http://mirror.example/v1/querybatch".to_string(),
            allow_custom_osv_url: true,
            ..Default::default()
        };
        assert!(
            custom_http
                .validate_osv_url()
                .await
                .unwrap_err()
                .contains("https")
        );
    }

    #[test]
    fn placeholder_comment_on_same_line_does_not_hide_real_secret() {
        let line =
            r#"api_key = "ghp_1234567890abcdefghijklmnopqrstuvwx1234" # not a placeholder ***"#;
        let findings = scan_text_for_secrets(line, "test.py", 3.5, 20);
        assert!(
            !findings.is_empty(),
            "同行占位词注释不得屏蔽真实密钥: {findings:?}"
        );

        let fake_only = r#"aws_key = "AKIAIOSFODNN7EXAMPLE" # demo"#;
        let fake_findings = scan_text_for_secrets(fake_only, "doc.md", 3.5, 20);
        assert!(
            fake_findings.is_empty(),
            "匹配值本身含 EXAMPLE 应跳过: {fake_findings:?}"
        );
    }
}
