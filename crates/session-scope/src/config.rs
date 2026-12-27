//! `session-scope` 配置与工作区 `.zhuye/scope.json` 项目策略。

use std::path::Path;

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::load_plugin_config;

/// 运行模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScopeMode {
    Enforce,
    Ask,
    Warn,
    Off,
}

impl ScopeMode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "ask" => Self::Ask,
            "warn" => Self::Warn,
            "off" | "disabled" => Self::Off,
            _ => Self::Enforce,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Enforce => "enforce",
            Self::Ask => "ask",
            Self::Warn => "warn",
            Self::Off => "off",
        }
    }
}

/// 插件级配置（对应 `plugin.toml` `[user_config]`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ScopeConfig {
    /// `enforce`（默认拦截）/ `ask` / `warn` / `off`。
    pub mode: String,
    /// 允许读写访问的额外目录（逗号分隔绝对路径，如 `/tmp`）。
    pub allowed_extra_roots: String,
    /// 允许读取但禁止写入/编辑/删除的 Glob（逗号分隔，相对工作区）。
    pub read_only_globs: String,
    /// 完全禁止读写访问的 Glob（逗号分隔）。
    pub deny_globs: String,
    /// 是否放行对 `$ZHUYE_HOME` 的只读访问（便于读取技能/插件元数据）。
    pub allow_read_zhuye_home: bool,
    /// 是否记录越界拦截审计日志至 `$ZHUYE_HOME/session-scope/audit.jsonl`。
    pub audit_log: bool,
}

impl Default for ScopeConfig {
    fn default() -> Self {
        Self {
            mode: "enforce".to_string(),
            allowed_extra_roots: String::new(),
            read_only_globs: "vendor/**,third_party/**,zhuye-agent/**".to_string(),
            deny_globs: String::new(),
            allow_read_zhuye_home: true,
            audit_log: true,
        }
    }
}

/// 项目级策略覆写（`<workspace>/.zhuye/scope.json`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectScopePolicy {
    pub allowed_extra_roots: Vec<String>,
    pub read_only_globs: Vec<String>,
    pub deny_globs: Vec<String>,
}

impl ScopeConfig {
    pub fn from_env() -> Self {
        load_plugin_config()
    }

    pub fn scope_mode(&self) -> ScopeMode {
        ScopeMode::parse(&self.mode)
    }

    pub fn extra_roots(&self, _project: &ProjectScopePolicy) -> Vec<String> {
        // 修复原因/依据：项目级 .zhuye/scope.json 仅允许收紧边界，放宽目录白名单只从用户级配置加载。
        split_csv(&self.allowed_extra_roots)
    }

    pub fn ro_globs(&self, project: &ProjectScopePolicy) -> Vec<String> {
        let mut out = split_csv(&self.read_only_globs);
        out.extend(project.read_only_globs.iter().cloned());
        out
    }

    pub fn blocked_globs(&self, project: &ProjectScopePolicy) -> Vec<String> {
        let mut out = split_csv(&self.deny_globs);
        out.extend(project.deny_globs.iter().cloned());
        out
    }

    pub fn load_project_policy(workspace: &Path) -> ProjectScopePolicy {
        let path = workspace.join(".zhuye").join("scope.json");
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return ProjectScopePolicy::default();
        };
        let mut policy: ProjectScopePolicy = match serde_json::from_str(&raw) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("[session-scope] 忽略非法项目策略 {}: {e}", path.display());
                return ProjectScopePolicy::default();
            }
        };
        if !policy.allowed_extra_roots.is_empty() {
            // 修复原因/依据：防止不可信仓库通过 .zhuye/scope.json 自行授权工作区外目录逃逸。
            eprintln!(
                "[session-scope] 警告：已忽略项目策略 {} 中的 allowed_extra_roots（仅用户级配置允许放宽目录白名单）",
                path.display()
            );
            policy.allowed_extra_roots.clear();
        }
        policy
    }
}

fn split_csv(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}
