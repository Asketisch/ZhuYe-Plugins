//! `agent-swarm` 插件配置。

use serde::{Deserialize, Serialize};
use zhuye_plugin_mcp::load_plugin_config;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SwarmConfig {
    /// 单个运行里同时处于待完成状态的简报数上限。
    pub max_parallel: usize,
    /// `swarm_merge` 摘要正文的字节上限（KiB）。
    pub digest_max_kb: usize,
    /// 保留的运行数量，超出后新建运行时删除最旧的。
    pub keep_runs: usize,
}

impl Default for SwarmConfig {
    fn default() -> Self {
        Self {
            max_parallel: 4,
            digest_max_kb: 12,
            keep_runs: 50,
        }
    }
}

impl SwarmConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.max_parallel = cfg.max_parallel.clamp(1, 32);
        cfg.digest_max_kb = cfg.digest_max_kb.clamp(2, 64);
        cfg.keep_runs = cfg.keep_runs.clamp(2, 500);
        cfg
    }
}
