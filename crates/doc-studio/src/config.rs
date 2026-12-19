//! `doc-studio` 插件配置模型。

use serde::Deserialize;
use zhuye_plugin_mcp::load_plugin_config;

/// 运行期合并后的 `doc-studio` 配置。
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct DocConfig {
    /// 生成文档时的默认字体名（用于 `.docx` / `.pptx`）。
    pub docx_font_family: String,
    /// 生成 `.pptx` / `.xlsx` 表头的默认十六进制强调色（6 位 hex，不含 `#`）。
    pub pptx_accent_hex: String,
    /// 写入输出文件时是否允许覆盖已存在文件。
    pub overwrite_existing: bool,
    /// 单次读取/生成允许的最大输入文件 MiB 上限。
    pub max_file_mb: usize,
}

impl Default for DocConfig {
    fn default() -> Self {
        Self {
            docx_font_family: "Calibri".to_string(),
            pptx_accent_hex: "2563EB".to_string(),
            overwrite_existing: true,
            max_file_mb: 64,
        }
    }
}

impl DocConfig {
    /// 从 `ZHUYE_PLUGIN_CONFIG_JSON` 加载并标准化配置。
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        cfg.max_file_mb = cfg.max_file_mb.clamp(1, 512);
        let hex = cfg.pptx_accent_hex.trim().trim_start_matches('#');
        if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            cfg.pptx_accent_hex = hex.to_ascii_uppercase();
        } else {
            cfg.pptx_accent_hex = "2563EB".to_string();
        }
        if cfg.docx_font_family.trim().is_empty() {
            cfg.docx_font_family = "Calibri".to_string();
        }
        cfg
    }
}
