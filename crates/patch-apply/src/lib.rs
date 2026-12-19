//! `zhuye_patch_apply` —— 全有或全无原子多文件 Unified Diff 补丁 MCP 插件。

pub mod config;
pub mod patcher;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{err_text, mutating_tool, ok_json, readonly_tool, req_str, resolve_path};

use crate::config::PatchConfig;
use crate::patcher::{execute_patch, parse_unified_diff};

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            readonly_tool(
                "patch_validate",
                "仅解析并校验 unified diff 语法与文件/hunk 统计，不访问磁盘。",
                json!({
                    "type": "object",
                    "properties": { "diff": { "type": "string" } },
                    "required": ["diff"]
                })
            ),
            readonly_tool(
                "patch_preview",
                "在目标工作区上 Dry-Run 校验全部 hunk（含模糊行号偏移匹配），报告是否可无冲突原子应用而不改动任何文件。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "diff": { "type": "string" }
                    },
                    "required": ["repo_path", "diff"]
                })
            ),
            mutating_tool(
                "patch_apply",
                "全有或全无（all-or-nothing）原子应用多文件 unified diff；任一 hunk 冲突则全盘回滚不落盘，默认保留 .bak 备份。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string" },
                        "diff": { "type": "string" }
                    },
                    "required": ["repo_path", "diff"]
                }),
                false
            )
        ]
    })
}

/// 分发 MCP 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &PatchConfig) -> Value {
    match name {
        "patch_validate" => {
            let diff = match req_str(args, "diff") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            match parse_unified_diff(diff) {
                Ok(files) => {
                    let summary: Vec<Value> = files
                        .iter()
                        .map(|f| json!({ "old": f.old_path, "new": f.new_path, "hunks": f.hunks.len() }))
                        .collect();
                    ok_json(&json!({ "valid": true, "file_count": files.len(), "files": summary }))
                }
                Err(e) => err_text(e),
            }
        }
        "patch_preview" | "patch_apply" => {
            let raw_repo = match req_str(args, "repo_path") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let diff = match req_str(args, "diff") {
                Ok(v) => v,
                Err(e) => return err_text(e),
            };
            let repo = match resolve_path(raw_repo, false) {
                Ok(p) => p,
                Err(e) => return err_text(e),
            };
            let dry_run = name == "patch_preview";
            match execute_patch(&repo, diff, cfg, dry_run) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        other => err_text(format!("未知工具: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn atomic_patch_rolls_back_on_conflict_and_applies_with_fuzz_and_backup() {
        let dir = TempDir::new().unwrap();
        let cfg = PatchConfig::default();
        std::fs::write(dir.path().join("a.txt"), "top\nhello\nworld\n").unwrap();
        std::fs::write(dir.path().join("b.txt"), "alpha\nbeta\n").unwrap();

        // 第二文件冲突时，第一文件绝不可被部分改写！
        let bad_diff = "\
--- a/a.txt
+++ b/a.txt
@@ -1,2 +1,2 @@
-hello
+HELLO
 world
--- a/b.txt
+++ b/b.txt
@@ -1,1 +1,1 @@
-NO_MATCH
+BETA
";
        assert!(execute_patch(dir.path(), bad_diff, &cfg, false).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
            "top\nhello\nworld\n"
        );

        // 模糊行号偏移 + 新建文件应原子成功并产生 .bak 备份
        let good_diff = "\
--- a/a.txt
+++ b/a.txt
@@ -1,2 +1,2 @@
-hello
+HELLO
 world
--- /dev/null
+++ b/new.txt
@@ -0,0 +1,2 @@
+line1
+line2
";
        let preview = execute_patch(dir.path(), good_diff, &cfg, true).unwrap();
        assert_eq!(preview["file_count"], json!(2));
        assert!(!dir.path().join("new.txt").exists());

        let applied = execute_patch(dir.path(), good_diff, &cfg, false).unwrap();
        assert_eq!(applied["dry_run"], json!(false));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
            "top\nHELLO\nworld\n"
        );
        assert!(dir.path().join("a.txt.bak").is_file());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("new.txt")).unwrap(),
            "line1\nline2\n"
        );
    }
}
