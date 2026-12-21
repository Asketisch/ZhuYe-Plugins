//! `zhuye_frontend_design` —— 对标 frontend-design / ui-taste / web-design-guidelines 的界面设计插件。
//!
//! 做三件事：把设计意图存成可对照的「设计计划」，审计实现（可访问性、对比度、模板化信号、令牌失控），
//! 以及在设计时就能用的对比度与令牌工具。全部是确定性的静态分析，不调用模型。

pub mod a11y;
pub mod audit;
pub mod color;
pub mod config;
pub mod css;
pub mod markup;
pub mod plan;
pub mod rules;
pub mod tokens;

use std::path::Path;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{mutating_tool, readonly_tool, tool_json_result};

pub use crate::color::Rgba;
pub use crate::rules::rule_catalog;

use crate::config::DesignConfig;

/// 暴露的 MCP 工具定义。
pub fn tools_json() -> Value {
    let paths = json!({
        "type": "array",
        "items": { "type": "string" },
        "description": "要检查的文件或目录（相对工作区或绝对路径），目录会递归展开并跳过构建产物"
    });
    json!({
        "tools": [
            readonly_tool(
                "design_rules",
                "列出设计审计的全部规则（id、分组、严重级别与一句话说明），用于挑选 design_audit 的 groups。",
                json!({ "type": "object", "properties": {} })
            ),
            readonly_tool(
                "design_contrast",
                "按 WCAG 计算成对的文字色 / 背景色对比度，判定 AA / AAA（正文与大字号），不达标时给出最近的达标色。",
                json!({
                    "type": "object",
                    "properties": {
                        "pairs": {
                            "type": "array",
                            "items": { "type": "array", "items": { "type": "string" }, "minItems": 2, "maxItems": 2 },
                            "description": "[[文字色, 背景色], ...]，颜色写 CSS 字面量"
                        },
                        "large": { "type": "boolean", "default": false, "description": "文字是否为大字号（AA 门槛从 4.5 降到 3.0）" }
                    },
                    "required": ["pairs"]
                })
            ),
            readonly_tool(
                "design_tokens",
                "盘点样式里的设计令牌：颜色（合并同一颜色的不同写法）、间距、圆角、字号、字体，并标出失控信号。",
                json!({
                    "type": "object",
                    "properties": { "paths": paths },
                    "required": ["paths"]
                })
            ),
            readonly_tool(
                "design_audit",
                "审计界面代码：可访问性缺陷、文字对比度、模板化「AI 味」信号、令牌失控，并可对照一份设计计划。",
                json!({
                    "type": "object",
                    "properties": {
                        "paths": paths,
                        "groups": {
                            "type": "array",
                            "items": { "type": "string", "enum": ["a11y", "contrast", "tells", "tokens", "plan"] },
                            "description": "只跑这些规则分组，默认全部"
                        },
                        "plan": { "type": "string", "description": "对照哪份设计计划（默认取最近更新的一份）" },
                        "max_findings": { "type": "integer", "minimum": 1, "maximum": 500, "default": 100 }
                    },
                    "required": ["paths"]
                })
            ),
            mutating_tool(
                "design_plan",
                "保存 / 读取 / 列出 / 删除设计计划（调色板、字体、原则与自审）；design_audit 会拿它对照实现。",
                json!({
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["save", "get", "list", "delete"] },
                        "id": { "type": "string", "description": "计划 id（小写字母、数字、-、_）；save 时不给则自动编号" },
                        "brief": { "type": "string", "description": "一句话说明这是给什么产品 / 页面做的设计；新建时必填" },
                        "palette": { "type": "object", "additionalProperties": { "type": "string" }, "description": "角色 → 颜色，例如 { \"ink\": \"#1b1b1b\" }" },
                        "type": { "type": "object", "additionalProperties": { "type": "string" }, "description": "角色 → 字体，例如 { \"display\": \"Fraunces\", \"body\": \"Inter\" }" },
                        "principles": { "type": "array", "items": { "type": "string" }, "description": "这个设计坚持的几条原则" },
                        "self_review": {
                            "type": "object",
                            "properties": {
                                "generic_risk": { "type": "string", "description": "这套设计最可能在哪里落俗" },
                                "changes": { "type": "string", "description": "为此实际改了什么" }
                            },
                            "required": ["generic_risk", "changes"],
                            "description": "写齐两段才算「已自审」，计划状态才会变成 reviewed"
                        }
                    },
                    "required": ["action"]
                }),
                false
            )
        ]
    })
}

/// 分发 MCP 工具调用（以当前工作目录为工作区根）。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &DesignConfig) -> Value {
    dispatch_tool_at(
        name,
        args,
        cfg,
        &std::env::current_dir().unwrap_or_else(|_| ".".into()),
    )
}

/// 分发 MCP 工具调用（显式工作区根，便于测试）。
pub fn dispatch_tool_at(name: &str, args: &Value, cfg: &DesignConfig, workspace: &Path) -> Value {
    let res: Result<Value, String> = match name {
        "design_rules" => Ok(json!({ "groups": rules::GROUPS, "rules": rule_catalog() })),
        "design_contrast" => audit::contrast_tool(args),
        "design_tokens" => audit::tokens_tool(workspace, cfg, args),
        "design_audit" => audit::audit_tool(workspace, cfg, args),
        "design_plan" => plan::tool(workspace, args),
        other => Err(format!("未知工具: {other}")),
    };
    tool_json_result(res)
}
