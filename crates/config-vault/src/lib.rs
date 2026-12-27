//! `zhuye_config_vault` —— ZhuYe 配置快照、回滚、脱敏导出与健康体检医生。

pub mod config;
pub mod vault;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{err_text, mutating_tool, ok_json, opt_str, readonly_tool, req_str};

use crate::config::VaultConfig;
use crate::vault::{
    create_snapshot, diff_snapshot, export_redacted_bundle, list_snapshots, restore_snapshot,
    run_doctor,
};

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            mutating_tool(
                "cfg_snapshot_create",
                "为 `$ZHUYE_HOME` 核心配置文件创建带 SHA-256 清单的时间戳本地快照（保存点）。",
                json!({
                    "type": "object",
                    "properties": {
                        "label": { "type": "string", "default": "manual", "description": "快照备注标签" }
                    }
                }),
                false
            ),
            readonly_tool(
                "cfg_snapshot_list",
                "列出全部历史配置快照及包含文件清单。",
                json!({ "type": "object", "properties": {} })
            ),
            readonly_tool(
                "cfg_snapshot_diff",
                "输出脱敏后的配置快照行级差异（对比线上 live 配置或另一个快照）。",
                json!({
                    "type": "object",
                    "properties": {
                        "from_id": { "type": "string" },
                        "to_id": { "type": "string", "default": "live" }
                    },
                    "required": ["from_id"]
                })
            ),
            mutating_tool(
                "cfg_snapshot_restore",
                "回滚至指定配置快照（受 allow_restore=true 安全门控制，回滚前自动保存 pre-restore 快照）。",
                json!({
                    "type": "object",
                    "properties": {
                        "snapshot_id": { "type": "string" }
                    },
                    "required": ["snapshot_id"]
                }),
                true
            ),
            mutating_tool(
                "cfg_export_bundle",
                "导出可安全分享/迁移的配置包 JSON（自动将 API Key / Token / Password / Webhook 脱敏为 ***REDACTED***）。",
                json!({
                    "type": "object",
                    "properties": {
                        "output_path": { "type": "string", "description": "可选输出文件路径；省略则直接返回 JSON" }
                    }
                }),
                false
            ),
            readonly_tool(
                "cfg_doctor",
                "体检 `$ZHUYE_HOME`：校验 TOML/JSON 语法、Unix 权限过宽告警、失效软链与目录磁盘占用。",
                json!({ "type": "object", "properties": {} })
            )
        ]
    })
}

/// 分发 MCP 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &VaultConfig) -> Value {
    match name {
        "cfg_snapshot_create" => {
            let label = opt_str(args, "label").unwrap_or("manual");
            match create_snapshot(cfg, label) {
                Ok(m) => match serde_json::to_value(m) {
                    Ok(v) => ok_json(&v),
                    Err(e) => err_text(format!("序列化失败: {e}")),
                },
                Err(e) => err_text(e),
            }
        }
        "cfg_snapshot_list" => {
            let snaps = list_snapshots(cfg);
            ok_json(&json!({ "count": snaps.len(), "snapshots": snaps }))
        }
        "cfg_snapshot_diff" => {
            let from_id = match req_str(args, "from_id") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let to_id = opt_str(args, "to_id");
            match diff_snapshot(cfg, from_id, to_id) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "cfg_snapshot_restore" => {
            let id = match req_str(args, "snapshot_id") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            match restore_snapshot(cfg, id) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "cfg_export_bundle" => {
            let out = match opt_str(args, "output_path") {
                Some(raw) => match zhuye_plugin_mcp::resolve_path(raw, false) {
                    Ok(p) => Some(p),
                    Err(e) => return err_text(e),
                },
                None => None,
            };
            match export_redacted_bundle(cfg, out.as_deref()) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "cfg_doctor" => ok_json(&run_doctor(cfg)),
        other => err_text(format!("未知工具: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn snapshot_diff_redact_restore_and_doctor_work() {
        let home = TempDir::new().unwrap();
        let cfg = VaultConfig {
            allow_restore: true,
            target_home: home.path().display().to_string(),
            snapshots_dir: home.path().join("snaps").display().to_string(),
        };
        std::fs::write(
            home.path().join("config.toml"),
            "model = \"a\"\napi_key = \"sk-1234567890abcdef1234567890\"\n",
        )
        .unwrap();
        std::fs::write(home.path().join("preferences.json"), "{\"bad_json\"").unwrap();

        let snap = create_snapshot(&cfg, "before").unwrap();
        std::fs::write(
            home.path().join("config.toml"),
            "model = \"b\"\napi_key = \"sk-9999999999abcdef9999999999\"\n",
        )
        .unwrap();

        let diff = diff_snapshot(&cfg, &snap.id, None).unwrap();
        assert_eq!(diff["changed_file_count"], json!(1));
        let diff_str = diff.to_string();
        assert!(!diff_str.contains("sk-123456"));
        assert!(!diff_str.contains("sk-999999"));
        assert_eq!(diff["diffs"][0]["changed_lines"], json!(2));

        let bundle = export_redacted_bundle(&cfg, None).unwrap();
        assert!(!bundle.to_string().contains("sk-999999"));
        assert!(bundle.to_string().contains("***REDACTED***"));

        let doc = run_doctor(&cfg);
        assert_eq!(doc["healthy"], json!(false));

        let restored = restore_snapshot(&cfg, &snap.id).unwrap();
        assert!(
            restored["safety_savepoint"]
                .as_str()
                .unwrap()
                .contains("pre-restore")
        );
        assert!(
            std::fs::read_to_string(home.path().join("config.toml"))
                .unwrap()
                .contains("model = \"a\"")
        );
    }

    #[test]
    fn redacts_inline_secrets_generates_unique_snap_ids_and_checks_all_perms() {
        let inline = crate::vault::redact_config_text(
            "env api_key=my_super_secret_value; token=\"abc123456\"",
        );
        assert!(!inline.contains("my_super_secret_value"), "{inline}");
        assert!(!inline.contains("abc123456"), "{inline}");

        let home = TempDir::new().unwrap();
        let cfg = VaultConfig {
            allow_restore: false,
            target_home: home.path().display().to_string(),
            snapshots_dir: home.path().join("snaps").display().to_string(),
        };
        std::fs::write(home.path().join("hooks.json"), "{}").unwrap();
        let s1 = create_snapshot(&cfg, "dup").unwrap();
        let s2 = create_snapshot(&cfg, "dup").unwrap();
        assert_ne!(s1.id, s2.id);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(
                home.path().join("hooks.json"),
                std::fs::Permissions::from_mode(0o644),
            )
            .unwrap();
            let doc = run_doctor(&cfg);
            assert!(doc.to_string().contains("hooks.json"), "{doc}");
        }
    }
}
