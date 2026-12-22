//! ZhuYe-Desktop Tier 1 WASM 插件：Prompt Snippets 模板库与一键预填 Composer。

wit_bindgen::generate!({
    path: "../../../wit/desktop",
    world: "zhuye:desktop/desktop-plugin@0.1.0",
});

use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Snippet {
    id: String,
    title: String,
    category: String,
    body: String,
    #[serde(default)]
    builtin: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct UsageState {
    filter: String,
    used_count: u64,
    last_id: Option<String>,
}

fn builtin_snippets() -> Vec<Snippet> {
    vec![
        Snippet {
            id: "code-review".into(),
            title: "严谨代码审查（Bug / 回归 / 边界）".into(),
            category: "review".into(),
            body: "请审查当前变更（重点检查逻辑缺陷、边界条件、并发/资源释放、安全绕过与测试覆盖）。仅报告高置信度问题，按严重度排序并附文件:行号与最小修复建议。".into(),
            builtin: true,
        },
        Snippet {
            id: "root-cause-debug".into(),
            title: "根因排查（禁止头痛医头）".into(),
            category: "debug".into(),
            body: "请定位该故障的根因：先复现现象并给出证据链，再对比至少 2 个假设，确认根因后再提出最小修复与防止回归的测试。".into(),
            builtin: true,
        },
        Snippet {
            id: "mutation-verify".into(),
            title: "反假绿变异验证".into(),
            category: "test".into(),
            body: "请对本次修复新增的测试执行反假绿验证：先临时破坏/回退关键改动确认新测试真实 FAIL（编译错或 skip 不算），再恢复代码跑绿并总结结果。".into(),
            builtin: true,
        },
        Snippet {
            id: "arch-plan".into(),
            title: "分步架构设计方案".into(),
            category: "plan".into(),
            body: "请先只做只读调研并给出详细方案：目标与现状、关键约束/风险、最小文件变更清单、备选方案取舍与自动化验证命令，待我确认后再修改代码。".into(),
            builtin: true,
        },
        Snippet {
            id: "pr-summary".into(),
            title: "PR 变更摘要与验收清单".into(),
            category: "review".into(),
            body: "请总结本分支相对 main 的改动：背景动机、关键实现变更、实际已跑验证命令与结果、明确未跑项及潜在风险点。".into(),
            builtin: true,
        },
        Snippet {
            id: "safe-refactor".into(),
            title: "零行为变更安全重构".into(),
            category: "plan".into(),
            body: "请仅做不改变外部行为的结构重构：拆分过长函数/模块、消除重复逻辑并保持公开签名稳定；先确认测试基线，再逐步修改并复跑受影响测试。".into(),
            builtin: true,
        },
    ]
}

fn load_custom_snippets() -> Vec<Snippet> {
    let raw_cfg = zhuye::desktop::host_context::get_config();
    let cfg_val: serde_json::Value = serde_json::from_str(&raw_cfg).unwrap_or(serde_json::Value::Null);
    let raw_list = cfg_val
        .get("custom_snippets")
        .and_then(|v| v.as_str())
        .unwrap_or("[]");
    serde_json::from_str::<Vec<Snippet>>(raw_list)
        .unwrap_or_default()
        .into_iter()
        .filter(|s| !s.id.trim().is_empty() && !s.title.trim().is_empty() && !s.body.trim().is_empty())
        .take(32)
        .map(|mut s| {
            s.builtin = false;
            if s.category.trim().is_empty() {
                s.category = "custom".into();
            }
            s
        })
        .collect()
}

fn all_snippets() -> Vec<Snippet> {
    let mut items = builtin_snippets();
    items.extend(load_custom_snippets());
    items
}

fn load_state() -> UsageState {
    zhuye::desktop::host_context::kv_get("usage_state")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| UsageState {
            filter: "all".into(),
            used_count: 0,
            last_id: None,
        })
}

fn save_state(state: &UsageState) -> Result<(), String> {
    let raw = serde_json::to_string(state).map_err(|e| e.to_string())?;
    zhuye::desktop::host_context::kv_set("usage_state", &raw)
}

fn update_status_chip(state: &UsageState) {
    let payload = json!({
        "text": format!("Snippets ({})", state.used_count),
        "icon": "file",
        "tooltip": "打开 Prompt Snippets 模板库",
        "tone": if state.used_count > 0 { "accent" } else { "default" },
        "command": "open-snippets"
    });
    let _ = zhuye::desktop::host_ui::set_status_item("snippets-chip", &payload.to_string());
}

fn prefill_snippet(id: &str) -> Result<String, String> {
    let items = all_snippets();
    let Some(snip) = items.into_iter().find(|s| s.id == id) else {
        return Err(format!("未找到模板: {id}"));
    };
    zhuye::desktop::host_capabilities::agent_prefill_composer(&snip.body)?;
    let mut state = load_state();
    state.used_count = state.used_count.saturating_add(1);
    state.last_id = Some(snip.id.clone());
    let _ = save_state(&state);
    update_status_chip(&state);
    let _ = zhuye::desktop::host_ui::show_toast("success", &format!("已预填模板：{}", snip.title));
    Ok(snip.id)
}

fn build_view_json() -> String {
    let state = load_state();
    let items = all_snippets();
    let active_filter = if state.filter.is_empty() { "all" } else { state.filter.as_str() };
    let filtered: Vec<&Snippet> = items
        .iter()
        .filter(|s| active_filter == "all" || s.category.eq_ignore_ascii_case(active_filter))
        .collect();

    let mut filter_buttons = Vec::new();
    for (cat, label) in [
        ("all", "全部"),
        ("review", "审查"),
        ("debug", "排查"),
        ("plan", "规划"),
        ("test", "验证"),
        ("custom", "自定义"),
    ] {
        filter_buttons.push(json!({
            "type": "button",
            "id": format!("flt-{cat}"),
            "label": label,
            "primary": active_filter == cat,
            "on_click": {
                "action": "emit",
                "action_id": "set_filter",
                "payload": { "category": cat }
            }
        }));
    }

    let mut cards = Vec::new();
    if filtered.is_empty() {
        cards.push(json!({
            "type": "empty",
            "id": "empty-list",
            "title": "该分类下暂无模板",
            "description": "可切换分类，或在插件设置 custom_snippets JSON 中新增个人模板。"
        }));
    } else {
        for snip in filtered {
            let preview: String = snip.body.chars().take(120).collect();
            let badge_tone = if snip.builtin { "muted" } else { "accent" };
            cards.push(json!({
                "type": "card",
                "id": format!("card-{}", snip.id),
                "title": snip.title,
                "children": [
                    {
                        "type": "row",
                        "id": format!("meta-{}", snip.id),
                        "gap": 6.0,
                        "align": "center",
                        "children": [
                            { "type": "badge", "id": format!("cat-{}", snip.id), "label": snip.category, "tone": badge_tone },
                            {
                                "type": "badge",
                                "id": format!("src-{}", snip.id),
                                "label": if snip.builtin { "内置" } else { "自定义" },
                                "tone": "default"
                            }
                        ]
                    },
                    { "type": "text", "id": format!("body-{}", snip.id), "text": preview, "tone": "muted" },
                    {
                        "type": "row",
                        "id": format!("act-{}", snip.id),
                        "gap": 8.0,
                        "children": [
                            {
                                "type": "button",
                                "id": format!("use-{}", snip.id),
                                "label": "预填到输入框",
                                "primary": true,
                                "on_click": {
                                    "action": "emit",
                                    "action_id": "prefill",
                                    "payload": { "id": snip.id }
                                }
                            },
                            {
                                "type": "button",
                                "id": format!("cpy-{}", snip.id),
                                "label": "复制正文",
                                "on_click": {
                                    "action": "copy_text",
                                    "text": snip.body
                                }
                            }
                        ]
                    }
                ]
            }));
        }
    }

    let mut children = vec![
        json!({ "type": "heading", "id": "title", "text": "Prompt Snippets", "level": 2 }),
        json!({
            "type": "text",
            "id": "subtitle",
            "text": format!("共 {} 条模板 · 累计使用 {} 次", items.len(), state.used_count),
            "tone": "muted"
        }),
        json!({
            "type": "row",
            "id": "filters",
            "gap": 6.0,
            "wrap": true,
            "children": filter_buttons
        }),
        json!({ "type": "divider", "id": "div-1" }),
    ];
    children.extend(cards);

    json!({
        "type": "scroll",
        "id": "root-scroll",
        "child": {
            "type": "column",
            "id": "root",
            "gap": 10.0,
            "padding": 6.0,
            "align": "stretch",
            "children": children
        }
    })
    .to_string()
}

struct PromptSnippets;

impl exports::zhuye::desktop::lifecycle::Guest for PromptSnippets {
    fn on_activate(_reason_json: String) -> Result<(), String> {
        let state = load_state();
        update_status_chip(&state);
        zhuye::desktop::host_context::log("info", "prompt-snippets activated");
        Ok(())
    }

    fn on_event(_event_json: String) -> Result<(), String> {
        Ok(())
    }

    fn on_deactivate() -> Result<(), String> {
        Ok(())
    }
}

impl exports::zhuye::desktop::views::Guest for PromptSnippets {
    fn render_view(_view_id: String, _ctx_json: String) -> Result<String, String> {
        Ok(build_view_json())
    }

    fn on_action(_view_id: String, action_id: String, payload_json: String) -> Result<String, String> {
        let payload: serde_json::Value = serde_json::from_str(&payload_json).unwrap_or(serde_json::Value::Null);
        match action_id.as_str() {
            "set_filter" => {
                let cat = payload
                    .get("category")
                    .and_then(|v| v.as_str())
                    .unwrap_or("all");
                let mut state = load_state();
                state.filter = cat.to_string();
                save_state(&state)?;
            }
            "prefill" => {
                let id = payload
                    .get("id")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "缺少模板 id".to_string())?;
                prefill_snippet(id)?;
            }
            _ => {}
        }
        Ok(build_view_json())
    }
}

impl exports::zhuye::desktop::commands::Guest for PromptSnippets {
    fn invoke(command_id: String, _args_json: String) -> Result<String, String> {
        match command_id.as_str() {
            "open-snippets" => {
                zhuye::desktop::host_ui::open_view("snippets-dock")?;
            }
            "prefill-review" => {
                prefill_snippet("code-review")?;
            }
            "prefill-debug" => {
                prefill_snippet("root-cause-debug")?;
            }
            "prefill-tests" => {
                prefill_snippet("mutation-verify")?;
            }
            other => return Err(format!("未知命令: {other}")),
        }
        Ok("{}".into())
    }
}

impl exports::zhuye::desktop::providers::Guest for PromptSnippets {
    fn mention(_prefix: String, _query_json: String) -> Result<String, String> {
        Ok("[]".into())
    }

    fn render_fence(_lang: String, _content: String, _meta_json: String) -> Result<String, String> {
        Err("unhandled".into())
    }

    fn render_tool_card(_tool_name: String, _payload_json: String) -> Result<String, String> {
        Err("unhandled".into())
    }

    fn render_custom_card(_kind: String, _payload_json: String) -> Result<String, String> {
        Err("unhandled".into())
    }
}

export!(PromptSnippets);
