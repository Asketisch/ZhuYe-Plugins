//! `forge-ops` 插件配置模型。

use serde::Deserialize;
use zhuye_plugin_mcp::load_plugin_config;

/// 运行期配置。
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct ForgeConfig {
    /// GitHub PAT；留空时回退读取 `GITHUB_TOKEN` / `GH_TOKEN`。
    pub github_token: String,
    /// GitLab Private Token；留空时回退读取 `GITLAB_TOKEN`。
    pub gitlab_token: String,
    /// GitHub REST API 基地址（支持 GitHub Enterprise 或测试 Mock）。
    pub github_api_base: String,
    /// GitLab REST API v4 基地址（支持自建 GitLab 实例）。
    pub gitlab_api_base: String,
    /// 请求超时（毫秒）。
    pub timeout_ms: u64,
}

impl Default for ForgeConfig {
    fn default() -> Self {
        Self {
            github_token: String::new(),
            gitlab_token: String::new(),
            github_api_base: "https://api.github.com".to_string(),
            gitlab_api_base: "https://gitlab.com/api/v4".to_string(),
            timeout_ms: 20_000,
        }
    }
}

impl ForgeConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.timeout_ms = cfg.timeout_ms.clamp(1000, 120_000);
        if cfg.github_api_base.trim().is_empty() {
            cfg.github_api_base = "https://api.github.com".to_string();
        }
        if cfg.gitlab_api_base.trim().is_empty() {
            cfg.gitlab_api_base = "https://gitlab.com/api/v4".to_string();
        }
        cfg
    }

    pub fn effective_github_token(&self) -> Option<String> {
        let trimmed = self.github_token.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
        std::env::var("GITHUB_TOKEN")
            .ok()
            .or_else(|| std::env::var("GH_TOKEN").ok())
            .filter(|s| !s.trim().is_empty())
    }

    pub fn effective_gitlab_token(&self) -> Option<String> {
        let trimmed = self.gitlab_token.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
        std::env::var("GITLAB_TOKEN")
            .ok()
            .filter(|s| !s.trim().is_empty())
    }
}
