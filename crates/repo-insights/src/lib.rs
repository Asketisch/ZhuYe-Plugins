//! `zhuye_repo_insights` —— 零配置代码库统计、多语言大纲、Git 热点/风险分析与安全 Codemod MCP 服务。

pub mod config;
pub mod git_analysis;
pub mod metrics;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    mutating_tool, opt_bool, opt_str, opt_u64, readonly_tool, req_str, resolve_path,
    tool_json_result,
};

use crate::config::RepoConfig;
use crate::git_analysis::{analyze_diff_risk, compute_git_hotspots, run_codemod};
use crate::metrics::{compute_repo_overview, extract_file_outline, scan_tech_debt};

/// 暴露全部 `repo_*` MCP 工具清单。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            readonly_tool(
                "repo_overview",
                "免配置盘点仓库语言占比、文件数量、代码/注释/空行统计、构建清单与最大源文件排行。",
                json!({
                    "type": "object",
                    "properties": {
                        "root_path": { "type": "string", "description": "目标仓库根目录绝对路径（请勿传 .）" },
                        "top_n": { "type": "integer", "minimum": 1, "maximum": 100, "default": 15 }
                    },
                    "required": ["root_path"]
                }),
            ),
            readonly_tool(
                "repo_outline",
                "免 LSP 秒级提取单文件结构化符号大纲（Rust/TS/JS/Python/Go/Markdown/TOML），避免整文件吞读大文件。",
                json!({
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string" }
                    },
                    "required": ["file_path"]
                }),
            ),
            readonly_tool(
                "repo_hotspots",
                "结合近期 git log 修改频次与文件当前行数计算维护热点排行榜。",
                json!({
                    "type": "object",
                    "properties": {
                        "root_path": { "type": "string", "description": "目标 Git 仓库根目录绝对路径" },
                        "days": { "type": "integer", "minimum": 1, "maximum": 3650 },
                        "top_n": { "type": "integer", "minimum": 1, "maximum": 100, "default": 20 }
                    },
                    "required": ["root_path"]
                }),
            ),
            readonly_tool(
                "repo_tech_debt",
                "扫描 TODO/FIXME/HACK/XXX/SAFETY 债务注释与超出单文件行数预算（默认 500 行）的超限源码文件。",
                json!({
                    "type": "object",
                    "properties": {
                        "root_path": { "type": "string", "description": "目标仓库根目录绝对路径" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 500, "default": 100 }
                    },
                    "required": ["root_path"]
                }),
            ),
            readonly_tool(
                "repo_diff_risk",
                "评估 git diff（工作区、暂存区或 base..HEAD）的风险域（CI/安全/数据库/依赖）与测试同步覆盖率。",
                json!({
                    "type": "object",
                    "properties": {
                        "root_path": { "type": "string", "description": "目标 Git 仓库根目录绝对路径" },
                        "base_ref": { "type": "string", "description": "可选基线比较（如 main..HEAD 或 HEAD~1）" },
                        "staged": { "type": "boolean", "default": false }
                    },
                    "required": ["root_path"]
                }),
            ),
            mutating_tool(
                "repo_codemod",
                "多文件正则批量重构工具：默认强制 dry_run = true 输出 diff 预览；真正应用需插件配置 allow_codemod_apply = true 并自动保存回滚备份。",
                json!({
                    "type": "object",
                    "properties": {
                        "root_path": { "type": "string", "description": "目标代码库根目录绝对路径" },
                        "find_regex": { "type": "string" },
                        "replace_with": { "type": "string" },
                        "include_glob": { "type": "string", "description": "如 crates/**/*.rs,src/*.ts" },
                        "dry_run": { "type": "boolean", "default": true }
                    },
                    "required": ["root_path", "find_regex", "replace_with"]
                }),
                true,
            ),
        ]
    })
}

/// 分派 `repo_*` 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &RepoConfig) -> Value {
    match name {
        "repo_overview" => tool_json_result((|| {
            let root = resolve_path(req_str(args, "root_path")?, false)?;
            let top_n = opt_u64(args, "top_n", 15).clamp(1, 100) as usize;
            compute_repo_overview(&root, cfg, top_n)
        })()),
        "repo_outline" => tool_json_result((|| {
            let path = resolve_path(req_str(args, "file_path")?, false)?;
            extract_file_outline(&path)
        })()),
        "repo_hotspots" => tool_json_result((|| {
            let root = resolve_path(req_str(args, "root_path")?, false)?;
            let days = opt_u64(args, "days", cfg.default_git_days).clamp(1, 3650);
            let top_n = opt_u64(args, "top_n", 20).clamp(1, 100) as usize;
            compute_git_hotspots(&root, days, top_n)
        })()),
        "repo_tech_debt" => tool_json_result((|| {
            let root = resolve_path(req_str(args, "root_path")?, false)?;
            let limit = opt_u64(args, "limit", 100).clamp(1, 500) as usize;
            scan_tech_debt(&root, cfg, limit)
        })()),
        "repo_diff_risk" => tool_json_result((|| {
            let root = resolve_path(req_str(args, "root_path")?, false)?;
            analyze_diff_risk(
                &root,
                opt_str(args, "base_ref"),
                opt_bool(args, "staged", false),
            )
        })()),
        "repo_codemod" => tool_json_result((|| {
            let root = resolve_path(req_str(args, "root_path")?, false)?;
            let find = req_str(args, "find_regex")?;
            let repl = args
                .get("replace_with")
                .and_then(Value::as_str)
                .ok_or_else(|| "缺少必需参数 `replace_with`".to_string())?;
            let dry = opt_bool(args, "dry_run", true);
            run_codemod(&root, cfg, find, repl, opt_str(args, "include_glob"), dry)
        })()),
        other => zhuye_plugin_mcp::err_text(format!("unknown tool: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn overview_outline_tech_debt_and_codemod_work() {
        let dir = TempDir::new().unwrap();
        let src = dir.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        let rs_file = src.join("lib.rs");
        std::fs::write(
            &rs_file,
            "pub struct Demo {\n    pub id: u64,\n}\n\n// TODO: split helper\npub fn compute_old(x: i32) -> i32 {\n    x + 1\n}\n",
        )
        .unwrap();

        let cfg = RepoConfig::default();
        let ov = dispatch_tool(
            "repo_overview",
            &json!({ "root_path": dir.path().to_str().unwrap() }),
            &cfg,
        );
        assert_eq!(ov["isError"], json!(false));
        assert!(
            ov["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("\"language\": \"Rust\"")
        );

        let ol = dispatch_tool(
            "repo_outline",
            &json!({ "file_path": rs_file.to_str().unwrap() }),
            &cfg,
        );
        assert_eq!(ol["isError"], json!(false));
        let ol_txt = ol["content"][0]["text"].as_str().unwrap();
        assert!(ol_txt.contains("Demo"));
        assert!(ol_txt.contains("compute_old"));

        let debt = dispatch_tool(
            "repo_tech_debt",
            &json!({ "root_path": dir.path().to_str().unwrap() }),
            &cfg,
        );
        assert!(
            debt["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("split helper")
        );

        let preview = dispatch_tool(
            "repo_codemod",
            &json!({
                "root_path": dir.path().to_str().unwrap(),
                "find_regex": "compute_old",
                "replace_with": "compute_new",
                "include_glob": "**/*.rs",
                "dry_run": true
            }),
            &cfg,
        );
        assert_eq!(preview["isError"], json!(false));
        assert!(
            preview["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("\"totalReplacements\": 1")
        );
        assert!(
            std::fs::read_to_string(&rs_file)
                .unwrap()
                .contains("compute_old")
        );

        let blocked = dispatch_tool(
            "repo_codemod",
            &json!({
                "root_path": dir.path().to_str().unwrap(),
                "find_regex": "compute_old",
                "replace_with": "compute_new",
                "dry_run": false
            }),
            &cfg,
        );
        assert_eq!(blocked["isError"], json!(true));
    }
}
