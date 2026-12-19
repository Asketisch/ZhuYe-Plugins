//! `openwiki` 插件配置。

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::load_plugin_config;

/// 插件配置（对应 `plugin.toml` `[user_config]`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenWikiConfig {
    /// 生成 Wiki 的相对目录（默认 `.zhuye/wiki`）。
    pub wiki_dir: String,
    /// 逗号分隔的排除目录/路径 Glob。
    pub exclude_globs: String,
    /// 单次扫描最大源文件数量。
    pub max_files: usize,
    /// 是否在总览/架构页中生成 Mermaid 模块依赖图。
    pub include_mermaid: bool,
    /// 是否允许向 `wiki_dir` 写入/更新生成页面与 NOTES 区块（绝不改动源代码）。
    pub allow_write: bool,
}

impl Default for OpenWikiConfig {
    fn default() -> Self {
        Self {
            wiki_dir: ".zhuye/wiki".to_string(),
            exclude_globs: "target/**,node_modules/**,.git/**,dist/**,build/**,.venv/**,__pycache__/**,.zhuye/wiki/**,openwiki/**".to_string(),
            max_files: 1500,
            include_mermaid: true,
            allow_write: true,
        }
    }
}

impl OpenWikiConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        if cfg.wiki_dir.trim().is_empty() {
            cfg.wiki_dir = ".zhuye/wiki".to_string();
        }
        cfg.max_files = cfg.max_files.clamp(50, 10_000);
        cfg
    }

    pub fn exclude_patterns(&self) -> Vec<String> {
        self.exclude_globs
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    }
}
