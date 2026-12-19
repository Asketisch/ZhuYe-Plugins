//! `infra-ops` 插件配置模型。

use serde::Deserialize;
use zhuye_plugin_mcp::load_plugin_config;

/// 运行期配置。
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct InfraConfig {
    /// 是否允许通过 `infra_docker_action` 执行容器/Compose 变更操作。
    pub allow_container_mutations: bool,
    /// 允许 `infra_k8s_inspect` 访问的 kubectl context 白名单（逗号分隔；空则允许当前上下文只读查询）。
    pub allowed_k8s_contexts: String,
    /// 容器/K8s 日志默认 tail 行数。
    pub default_log_tail: usize,
    /// 流式日志分析最大扫描文件体积（MiB）。
    pub max_log_scan_mb: usize,
}

impl Default for InfraConfig {
    fn default() -> Self {
        Self {
            allow_container_mutations: false,
            allowed_k8s_contexts: String::new(),
            default_log_tail: 200,
            max_log_scan_mb: 128,
        }
    }
}

impl InfraConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.default_log_tail = cfg.default_log_tail.clamp(10, 5000);
        cfg.max_log_scan_mb = cfg.max_log_scan_mb.clamp(1, 2048);
        cfg
    }

    pub fn allowed_contexts(&self) -> Vec<String> {
        self.allowed_k8s_contexts
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }
}
