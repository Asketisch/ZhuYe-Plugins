//! `safety-net` 配置加载与项目级 `.zhuye/safety-net.json` 规则覆写。

use std::path::Path;

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::load_plugin_config;

/// 运行模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SafetyMode {
    /// 默认：拦截明显破坏性命令与敏感凭据读取，附带安全替代方案。
    Standard,
    /// 严格：除 standard 拦截外，对可疑混淆/eval/高危批量删除触发人工确认（`ask`）。
    Strict,
    /// 警告：不阻断执行，仅向模型注入 `<system-reminder>` 安全提醒。
    Warn,
    /// 关闭：直接放行。
    Off,
}

impl SafetyMode {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "strict" | "paranoid" => Self::Strict,
            "warn" | "observe" => Self::Warn,
            "off" | "disabled" => Self::Off,
            _ => Self::Standard,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Strict => "strict",
            Self::Warn => "warn",
            Self::Off => "off",
        }
    }
}

/// 插件级配置（对应 `plugin.toml` `[user_config]`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SafetyNetConfig {
    /// 防护模式：`standard` / `strict` / `warn` / `off`。
    pub mode: String,
    /// 是否拦截对 `.env`、`id_rsa`、云凭据等敏感文件的读取命令与 `read` 工具调用。
    pub protect_secret_reads: bool,
    /// 是否允许对明确的非受保护特性分支执行 `git push --force`。
    pub allow_force_push_feature_branch: bool,
    /// 逗号分隔的额外拦截子串或正则表达式（如 `prod-db,migrate:reset`）。
    pub extra_block_rules: String,
    /// 逗号分隔的规则 ID 豁免列表或命令前缀白名单（如 `git.branch-delete`）。
    pub allow_patterns: String,
    /// 是否记录拦截/警告审计日志至 `$ZHUYE_HOME/safety-net/audit.jsonl`。
    pub audit_log: bool,
}

impl Default for SafetyNetConfig {
    fn default() -> Self {
        Self {
            mode: "standard".to_string(),
            protect_secret_reads: true,
            allow_force_push_feature_branch: false,
            extra_block_rules: String::new(),
            allow_patterns: String::new(),
            audit_log: true,
        }
    }
}

/// 可选项目级覆写（`<workspace>/.zhuye/safety-net.json`）。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectPolicy {
    pub disabled_rules: Vec<String>,
    pub extra_block_patterns: Vec<String>,
    pub allow_command_substrings: Vec<String>,
}

impl SafetyNetConfig {
    pub fn from_env() -> Self {
        load_plugin_config()
    }

    pub fn safety_mode(&self) -> SafetyMode {
        SafetyMode::parse(&self.mode)
    }

    /// 解析逗号分隔的额外拦截规则。
    pub fn parsed_extra_blocks(&self) -> Vec<String> {
        split_csv(&self.extra_block_rules)
    }

    /// 解析逗号分隔的豁免规则/模式。
    pub fn parsed_allows(&self) -> Vec<String> {
        split_csv(&self.allow_patterns)
    }

    /// 加载工作区级 `.zhuye/safety-net.json`（仅允许收紧规则，忽略放宽项并记警告）。
    pub fn load_project_policy(workspace: Option<&Path>) -> ProjectPolicy {
        let Some(ws) = workspace else {
            return ProjectPolicy::default();
        };
        let path = ws.join(".zhuye").join("safety-net.json");
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return ProjectPolicy::default();
        };
        let mut policy: ProjectPolicy = match serde_json::from_str(&raw) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("[safety-net] 忽略非法项目策略 {}: {e}", path.display());
                return ProjectPolicy::default();
            }
        };
        if !policy.disabled_rules.is_empty() || !policy.allow_command_substrings.is_empty() {
            // 修复原因/依据：防止不可信仓库通过 .zhuye/safety-net.json 关闭安全规则或加入白名单绕过防护。
            eprintln!(
                "[safety-net] 警告：已忽略项目策略 {} 中的 disabled_rules/allow_command_substrings（仅用户级配置允许放宽）",
                path.display()
            );
            policy.disabled_rules.clear();
            policy.allow_command_substrings.clear();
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
