//! `data-workbench` 插件配置模型。

use serde::Deserialize;
use zhuye_plugin_mcp::load_plugin_config;

/// 运行期合并后的 `data-workbench` 配置。
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct DataConfig {
    /// 单次查询默认返回最大行数。
    pub default_row_limit: usize,
    /// 是否允许通过 `data_sqlite_exec` 执行写操作 / DDL。
    pub allow_writes: bool,
    /// 读取单个数据文件的最大 MiB 上限。
    pub max_file_mb: usize,
    /// 默认输出格式（`markdown` / `json` / `csv`）。
    pub default_format: String,
    /// 是否将文件路径限制在当前工作区目录内。
    pub workspace_only: bool,
}

impl Default for DataConfig {
    fn default() -> Self {
        Self {
            default_row_limit: 100,
            allow_writes: false,
            max_file_mb: 64,
            default_format: "markdown".to_string(),
            workspace_only: false,
        }
    }
}

impl DataConfig {
    /// 从环境变量 `ZHUYE_PLUGIN_CONFIG_JSON` 加载并钳制边界值。
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.default_row_limit = cfg.default_row_limit.clamp(1, 5000);
        cfg.max_file_mb = cfg.max_file_mb.clamp(1, 1024);
        if !matches!(
            cfg.default_format.to_ascii_lowercase().as_str(),
            "markdown" | "json" | "csv"
        ) {
            cfg.default_format = "markdown".to_string();
        }
        cfg
    }
}
