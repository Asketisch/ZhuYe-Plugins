//! `edit-lens` 插件配置。

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::load_plugin_config;

/// 默认忽略的生成物 / 依赖目录。
pub const DEFAULT_IGNORE: &str = "**/node_modules/**,**/.git/**,**/dist/**,**/build/**,**/target/**,**/.venv/**,**/vendor/**,**/*.min.js,**/*.min.css,**/*.map";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LensConfig {
    /// `inject` 注入新诊断；`off` 关闭。
    pub mode: String,
    /// 所有外部工具共享的时间预算（秒）。
    pub timeout_secs: u64,
    /// 是否运行类型检查（`tsc --noEmit` / `cargo check -q`），默认关。
    pub typecheck: bool,
    /// 写入后是否允许格式化器自动写回，默认关。
    pub auto_fix: bool,
    /// 钩子注入的最大诊断条数。
    pub max_diagnostics: usize,
    /// 逗号分隔的忽略 glob（相对工作区）。
    pub ignore_globs: String,
    /// 逗号分隔的外部工具白名单；留空表示全部已探测到的工具。
    pub tools: String,
}

impl Default for LensConfig {
    fn default() -> Self {
        Self {
            mode: "inject".into(),
            timeout_secs: 6,
            typecheck: false,
            auto_fix: false,
            max_diagnostics: 8,
            ignore_globs: DEFAULT_IGNORE.into(),
            tools: String::new(),
        }
    }
}

impl LensConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        if cfg.mode != "off" {
            cfg.mode = "inject".into();
        }
        cfg.timeout_secs = cfg.timeout_secs.clamp(1, 60);
        cfg.max_diagnostics = cfg.max_diagnostics.clamp(1, 50);
        cfg
    }

    /// 解析 `tools` 白名单（小写、去空白）。
    pub fn tool_allowlist(&self) -> Vec<String> {
        self.tools
            .split(',')
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect()
    }
}
