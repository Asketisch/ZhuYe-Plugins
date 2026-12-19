//! `repo-insights` 插件配置模型。

use globset::{Glob, GlobSet, GlobSetBuilder};
use serde::Deserialize;
use zhuye_plugin_mcp::load_plugin_config;

/// 运行期配置。
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct RepoConfig {
    /// 单文件行数预算上限（超限会在技术债扫描中重点标记）。
    pub max_file_lines_budget: usize,
    /// 排除路径 glob（逗号分隔）。
    pub exclude_globs: String,
    /// Git 热点统计默认回溯天数。
    pub default_git_days: u64,
    /// 是否允许 `repo_codemod` 在 `dry_run = false` 时真正落盘修改文件。
    pub allow_codemod_apply: bool,
}

impl Default for RepoConfig {
    fn default() -> Self {
        Self {
            max_file_lines_budget: 500,
            exclude_globs: "target/**,node_modules/**,.git/**,dist/**,build/**,.venv/**"
                .to_string(),
            default_git_days: 30,
            allow_codemod_apply: false,
        }
    }
}

impl RepoConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.max_file_lines_budget = cfg.max_file_lines_budget.clamp(50, 10_000);
        cfg.default_git_days = cfg.default_git_days.clamp(1, 3650);
        cfg
    }

    pub fn build_exclude_set(&self) -> GlobSet {
        let mut builder = GlobSetBuilder::new();
        for pat in self.exclude_globs.split(',') {
            let trimmed = pat.trim();
            if !trimmed.is_empty()
                && let Ok(g) = Glob::new(trimmed)
            {
                builder.add(g);
            }
        }
        builder.build().unwrap_or_else(|_| GlobSet::empty())
    }
}
