//! `zhuye_openwiki` —— 增量代码库 Wiki 自动生成、依赖图、校验与检索 MCP 插件。

pub mod config;
pub mod generator;
pub mod scanner;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    err_text, mutating_tool, ok_json, ok_text, opt_bool, opt_str, opt_u64, readonly_tool, req_str,
    resolve_path,
};

use crate::config::OpenWikiConfig;
use crate::generator::{
    export_agents_block, query_wiki, resolve_wiki_dir, sync_wiki, update_page_notes, verify_wiki,
    wiki_status,
};

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            mutating_tool(
                "openwiki_sync",
                "扫描代码库结构并增量生成/更新 Markdown Wiki（含模块依赖 Mermaid 图、符号索引、环境变量表），自动保留 BEGIN:NOTES 区块。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string", "description": "目标仓库绝对路径" },
                        "force": { "type": "boolean", "default": false, "description": "是否强制全量重写未变更模块页" }
                    },
                    "required": ["repo_path"]
                }),
                false
            ),
            readonly_tool(
                "openwiki_status",
                "检查 Wiki 页面新鲜度（fresh / stale / missing / orphan）及与当前 Git HEAD 的差异。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string", "description": "目标仓库绝对路径" }
                    },
                    "required": ["repo_path"]
                })
            ),
            readonly_tool(
                "openwiki_verify",
                "校验 Wiki 内部相对链接死链、孤儿页面与 Mermaid 节点标签括号引号规范。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string", "description": "目标仓库绝对路径" }
                    },
                    "required": ["repo_path"]
                })
            ),
            readonly_tool(
                "openwiki_query",
                "使用 BM25 在代码库 Wiki 页面中检索相关架构、符号、环境变量与人工笔记（支持中英文）。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string", "description": "目标仓库绝对路径" },
                        "query": { "type": "string", "description": "检索关键词" },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 30, "default": 8 }
                    },
                    "required": ["repo_path", "query"]
                })
            ),
            readonly_tool(
                "openwiki_read_page",
                "读取指定 Wiki 页面全文（路径限制在 wiki_dir 内）。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string", "description": "目标仓库绝对路径" },
                        "page": { "type": "string", "description": "相对 wiki_dir 的页面路径，如 index.md 或 modules/src.md" }
                    },
                    "required": ["repo_path", "page"]
                })
            ),
            mutating_tool(
                "openwiki_update_notes",
                "仅更新指定 Wiki 页面的 `<!-- BEGIN:NOTES --> ... <!-- END:NOTES -->` 人工/Agent 叙述区，保留结构化自动索引。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string", "description": "目标仓库绝对路径" },
                        "page": { "type": "string", "description": "相对 wiki_dir 的页面路径" },
                        "notes": { "type": "string", "description": "要写入的 Markdown 笔记正文" }
                    },
                    "required": ["repo_path", "page", "notes"]
                }),
                false
            ),
            readonly_tool(
                "openwiki_export_agents_block",
                "生成可粘贴至仓库 AGENTS.md 的 Wiki 渐进式导航段落（只读，不修改现有 AGENTS.md）。",
                json!({
                    "type": "object",
                    "properties": {
                        "repo_path": { "type": "string", "description": "目标仓库绝对路径" }
                    },
                    "required": ["repo_path"]
                })
            )
        ]
    })
}

/// 分发 MCP 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &OpenWikiConfig) -> Value {
    let raw_repo = match req_str(args, "repo_path") {
        Ok(p) => p,
        Err(e) => return err_text(e),
    };
    let repo_path = match resolve_path(raw_repo, false) {
        Ok(p) => p,
        Err(e) => return err_text(e),
    };
    match name {
        "openwiki_sync" => {
            let force = opt_bool(args, "force", false);
            match sync_wiki(&repo_path, cfg, force) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "openwiki_status" => match wiki_status(&repo_path, cfg) {
            Ok(v) => ok_json(&v),
            Err(e) => err_text(e),
        },
        "openwiki_verify" => match verify_wiki(&repo_path, cfg) {
            Ok(v) => ok_json(&v),
            Err(e) => err_text(e),
        },
        "openwiki_query" => {
            let q = match req_str(args, "query") {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            let lim = opt_u64(args, "limit", 8) as usize;
            match query_wiki(&repo_path, cfg, q, lim) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "openwiki_read_page" => {
            let page = opt_str(args, "page")
                .unwrap_or("index.md")
                .replace('\\', "/");
            if page.starts_with('/') || page.contains("..") {
                return err_text("安全限制：页面路径不得包含 `..` 或绝对路径");
            }
            let wiki_dir = match resolve_wiki_dir(&repo_path, cfg) {
                Ok(d) => d,
                Err(e) => return err_text(e),
            };
            let target = wiki_dir.join(&page);
            match std::fs::read_to_string(&target) {
                Ok(c) => ok_text(c),
                Err(e) => err_text(format!("读取页面 `{page}` 失败: {e}")),
            }
        }
        "openwiki_update_notes" => {
            let page = match req_str(args, "page") {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            let notes = match req_str(args, "notes") {
                Ok(s) => s,
                Err(e) => return err_text(e),
            };
            match update_page_notes(&repo_path, cfg, page, notes) {
                Ok(v) => ok_json(&v),
                Err(e) => err_text(e),
            }
        }
        "openwiki_export_agents_block" => match export_agents_block(&repo_path, cfg) {
            Ok(md) => ok_text(md),
            Err(e) => err_text(e),
        },
        other => err_text(format!("未知工具: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn make_sample_repo() -> TempDir {
        let dir = TempDir::new().unwrap();
        std::fs::create_dir_all(dir.path().join("crates/core/src")).unwrap();
        std::fs::create_dir_all(dir.path().join("crates/app/src")).unwrap();
        std::fs::write(
            dir.path().join("crates/core/src/lib.rs"),
            "pub struct Engine {}\npub fn run_engine() { let _ = std::env::var(\"APP_SECRET_MODE\"); }\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("crates/app/src/main.rs"),
            "use core::Engine;\npub fn main() { let _ = Engine {}; }\n",
        )
        .unwrap();
        dir
    }

    #[test]
    fn sync_preserves_notes_tracks_staleness_and_verifies_links() {
        let repo = make_sample_repo();
        let cfg = OpenWikiConfig::default();

        let first = sync_wiki(repo.path(), &cfg, false).unwrap();
        assert_eq!(first["modules"], json!(2));
        assert!(first["cycles"].as_array().unwrap().is_empty());

        // 更新人工笔记
        update_page_notes(
            repo.path(),
            &cfg,
            "modules/crates-core.md",
            "这里记录核心不变量：引擎无状态可重入。",
        )
        .unwrap();

        // 未变更再同步应跳过模块页
        let status_clean = wiki_status(repo.path(), &cfg).unwrap();
        assert_eq!(status_clean["needs_sync"], json!(false));
        let second = sync_wiki(repo.path(), &cfg, false).unwrap();
        assert_eq!(second["skipped_unchanged"].as_array().unwrap().len(), 2);

        // 改动源码后应被探测为 stale，重新同步仍保留 NOTES
        std::fs::write(
            repo.path().join("crates/core/src/lib.rs"),
            "pub struct Engine {}\npub fn run_engine() {}\npub fn extra_api() {}\n",
        )
        .unwrap();
        let status_dirty = wiki_status(repo.path(), &cfg).unwrap();
        assert_eq!(status_dirty["needs_sync"], json!(true));
        sync_wiki(repo.path(), &cfg, false).unwrap();

        let core_md =
            std::fs::read_to_string(repo.path().join(".zhuye/wiki/modules/crates-core.md"))
                .unwrap();
        assert!(core_md.contains("引擎无状态可重入"));
        assert!(core_md.contains("extra_api"));

        let verify = verify_wiki(repo.path(), &cfg).unwrap();
        assert_eq!(verify["ok"], json!(true), "verify failed: {verify}");

        let hits = query_wiki(repo.path(), &cfg, "无状态 extra_api", 5).unwrap();
        assert!(hits["count"].as_u64().unwrap() >= 1);

        let block = export_agents_block(repo.path(), &cfg).unwrap();
        assert!(block.contains(".zhuye/wiki/index.md"));
        assert!(block.contains("crates/core"));
    }

    #[test]
    fn wiki_dir_rejects_escape() {
        let repo = make_sample_repo();
        let cfg = OpenWikiConfig {
            wiki_dir: "../outside".to_string(),
            ..OpenWikiConfig::default()
        };
        assert!(resolve_wiki_dir(repo.path(), &cfg).is_err());
    }
}
