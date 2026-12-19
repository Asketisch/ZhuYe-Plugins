//! `diagram-studio` 配置与主题调色板定义。

use serde::Deserialize;
use zhuye_plugin_mcp::load_plugin_config;

/// 运行期配置。
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct DiagramConfig {
    /// 默认 SVG 主题（`zhuye-dark` / `zhuye-light` / `minimal-print`）。
    pub default_theme: String,
    /// Mermaid 校验是否启用严格模式（拦截常见渲染器不支持的语法与未加引号特殊字符）。
    pub strict_mermaid: bool,
}

impl Default for DiagramConfig {
    fn default() -> Self {
        Self {
            default_theme: "zhuye-dark".to_string(),
            strict_mermaid: true,
        }
    }
}

impl DiagramConfig {
    pub fn from_env() -> Self {
        let mut cfg: Self = load_plugin_config();
        if !matches!(
            cfg.default_theme.as_str(),
            "zhuye-dark" | "zhuye-light" | "minimal-print"
        ) {
            cfg.default_theme = "zhuye-dark".to_string();
        }
        cfg
    }
}

/// SVG 主题色彩令牌。
#[derive(Debug, Clone, Copy)]
pub struct SvgPalette {
    pub bg: &'static str,
    pub surface: &'static str,
    pub surface_2: &'static str,
    pub fg: &'static str,
    pub fg_muted: &'static str,
    pub grid: &'static str,
    pub border: &'static str,
    pub series: [&'static str; 6],
}

pub fn palette_for(name: &str) -> SvgPalette {
    match name {
        "zhuye-light" => SvgPalette {
            bg: "#FAF9F5",
            surface: "#FFFFFF",
            surface_2: "#F3F1EA",
            fg: "#1F2328",
            fg_muted: "#57606A",
            grid: "#E5E2D9",
            border: "#D0CCC0",
            series: [
                "#2563EB", "#059669", "#D97706", "#DC2626", "#7C3AED", "#0891B2",
            ],
        },
        "minimal-print" => SvgPalette {
            bg: "#FFFFFF",
            surface: "#FFFFFF",
            surface_2: "#F8FAFC",
            fg: "#0F172A",
            fg_muted: "#475569",
            grid: "#E2E8F0",
            border: "#CBD5E1",
            series: [
                "#1E40AF", "#047857", "#B45309", "#B91C1C", "#6D28D9", "#0E7490",
            ],
        },
        _ => SvgPalette {
            bg: "#161618",
            surface: "#1E1E22",
            surface_2: "#26262C",
            fg: "#F4F4F5",
            fg_muted: "#A1A1AA",
            grid: "#2E2E36",
            border: "#3F3F46",
            series: [
                "#60A5FA", "#34D399", "#FBBF24", "#F87171", "#A78BFA", "#22D3EE",
            ],
        },
    }
}

pub fn xml_esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}
