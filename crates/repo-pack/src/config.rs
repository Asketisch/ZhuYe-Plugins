//! `repo-pack` 插件配置。

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::load_plugin_config;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RepoPackConfig {
    /// 默认忽略 Glob（逗号分隔）。
    pub exclude_globs: String,
    /// 单文件最大纳入字节数（KiB）。
    pub max_file_kb: u64,
    /// 是否自动对打包内容执行疑似密钥脱敏。
    pub mask_secrets: bool,
    /// 是否允许将打包结果落盘至 `output_path`。
    pub allow_write: bool,
}

impl Default for RepoPackConfig {
    fn default() -> Self {
        Self {
            exclude_globs: "target/**,node_modules/**,.git/**,dist/**,build/**,.venv/**,__pycache__/**,*.lock,*.min.js,*.min.css,.env,.env.*,*.pem,*.key".to_string(),
            max_file_kb: 256,
            mask_secrets: true,
            allow_write: true,
        }
    }
}

impl RepoPackConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.max_file_kb = cfg.max_file_kb.clamp(8, 4096);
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
