//! ZhuYe-Desktop Tier 1 WASM 插件：Focus Companion 专注计时器与状态栏芯片。

wit_bindgen::generate!({
    path: "../../../wit/desktop",
    world: "zhuye:desktop/desktop-plugin@0.1.0",
});

use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FocusState {
    phase: String, // "idle" | "focus" | "break"
    duration_mins: u32,
    elapsed_secs: u64,
    started_at_ms: Option<i64>,
    last_tick_ms: Option<i64>,
    completed_sessions: u32,
    completed_breaks: u32,
    total_focus_mins: u64,
    streak: u32,
}

impl Default for FocusState {
    fn default() -> Self {
        Self {
            phase: "idle".into(),
            duration_mins: 25,
            elapsed_secs: 0,
            started_at_ms: None,
            last_tick_ms: None,
            completed_sessions: 0,
            completed_breaks: 0,
            total_focus_mins: 0,
            streak: 0,
        }
    }
}

fn load_state() -> FocusState {
    zhuye::desktop::host_context::kv_get("state_json")
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_state(state: &FocusState) -> Result<(), String> {
    let raw = serde_json::to_string(state).map_err(|e| e.to_string())?;
    zhuye::desktop::host_context::kv_set("state_json", &raw)
}

fn format_mm_ss(total_secs: u64) -> String {
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

fn remaining_secs(state: &FocusState) -> u64 {
    let target = (state.duration_mins as u64).saturating_mul(60);
    target.saturating_sub(state.elapsed_secs)
}

fn sync_status_chip(state: &FocusState) {
    let (text, tone) = match state.phase.as_str() {
        "focus" => (format!("Focus {}", format_mm_ss(remaining_secs(state))), "accent"),
        "break" => (format!("Break {}", format_mm_ss(remaining_secs(state))), "success"),
        _ => (format!("Focus ({})", state.completed_sessions), "default"),
    };
    let payload = json!({
        "text": text,
        "icon": "clock",
        "tooltip": "打开 Focus Timer 面板",
        "tone": tone,
        "command": "open-focus"
    });
    let _ = zhuye::desktop::host_ui::set_status_item("focus-chip", &payload.to_string());
}

fn start_phase(phase: &str, mins: u32) -> Result<(), String> {
    let mut state = load_state();
    state.phase = phase.to_string();
    state.duration_mins = mins.clamp(1, 180);
    state.elapsed_secs = 0;
    state.started_at_ms = None;
    save_state(&state)?;
    sync_status_chip(&state);
    let label = if phase == "focus" { "专注" } else { "休息" };
    let _ = zhuye::desktop::host_ui::show_toast("accent", &format!("已开始 {mins} 分钟{label}"));
    Ok(())
}

fn complete_active() -> Result<(), String> {
    let mut state = load_state();
    if state.phase == "focus" {
        state.completed_sessions = state.completed_sessions.saturating_add(1);
        state.total_focus_mins = state.total_focus_mins.saturating_add(state.duration_mins as u64);
        state.streak = state.streak.saturating_add(1);
        let msg = format!("已完成 {} 分钟专注（累计 {} 次）", state.duration_mins, state.completed_sessions);
        let _ = zhuye::desktop::host_capabilities::notify(
            &json!({ "id": "focus-done", "title": "专注完成", "body": msg }).to_string(),
        );
    } else if state.phase == "break" {
        state.completed_breaks = state.completed_breaks.saturating_add(1);
        let _ = zhuye::desktop::host_capabilities::notify(
            &json!({ "id": "break-done", "title": "休息结束", "body": "可以开始下一轮专注了。" }).to_string(),
        );
    }
    state.phase = "idle".into();
    state.elapsed_secs = 0;
    state.started_at_ms = None;
    save_state(&state)?;
    sync_status_chip(&state);
    Ok(())
}

fn reset_timer() -> Result<(), String> {
    let mut state = load_state();
    state.phase = "idle".into();
    state.elapsed_secs = 0;
    state.started_at_ms = None;
    save_state(&state)?;
    sync_status_chip(&state);
    Ok(())
}

fn handle_tick(at_ms: i64) {
    let mut state = load_state();
    if state.phase == "idle" {
        state.last_tick_ms = Some(at_ms);
        let _ = save_state(&state);
        return;
    }
    if let Some(started) = state.started_at_ms {
        let delta_ms = at_ms.saturating_sub(started).max(0) as u64;
        state.elapsed_secs = delta_ms / 1000;
    } else {
        state.started_at_ms = Some(at_ms);
    }
    state.last_tick_ms = Some(at_ms);
    let target = (state.duration_mins as u64).saturating_mul(60);
    if state.elapsed_secs >= target {
        let _ = save_state(&state);
        let _ = complete_active();
    } else {
        let _ = save_state(&state);
        sync_status_chip(&state);
    }
}

fn build_view_json() -> String {
    let state = load_state();
    let target_secs = (state.duration_mins as u64).saturating_mul(60).max(1);
    let rem = remaining_secs(&state);
    let progress = (state.elapsed_secs as f32 / target_secs as f32).clamp(0.0, 1.0);
    let (badge_label, badge_tone) = match state.phase.as_str() {
        "focus" => ("专注进行中", "accent"),
        "break" => ("休息中", "success"),
        _ => ("待机", "muted"),
    };

    json!({
        "type": "scroll",
        "id": "focus-scroll",
        "child": {
            "type": "column",
            "id": "focus-root",
            "gap": 10.0,
            "padding": 6.0,
            "align": "stretch",
            "children": [
                {
                    "type": "row",
                    "id": "header",
                    "gap": 8.0,
                    "align": "center",
                    "children": [
                        { "type": "heading", "id": "title", "text": "Focus Timer", "level": 2 },
                        { "type": "badge", "id": "phase-badge", "label": badge_label, "tone": badge_tone }
                    ]
                },
                {
                    "type": "card",
                    "id": "timer-card",
                    "title": if state.phase == "idle" { "准备开始下一轮" } else { "当前倒计时" },
                    "children": [
                        {
                            "type": "heading",
                            "id": "clock-readout",
                            "text": format_mm_ss(rem),
                            "level": 1
                        },
                        {
                            "type": "progress",
                            "id": "timer-progress",
                            "value": progress,
                            "label": format!("目标 {} 分钟", state.duration_mins)
                        },
                        {
                            "type": "row",
                            "id": "presets",
                            "gap": 6.0,
                            "wrap": true,
                            "children": [
                                {
                                    "type": "button",
                                    "id": "btn-25",
                                    "label": "专注 25m",
                                    "primary": true,
                                    "on_click": { "action": "emit", "action_id": "start", "payload": { "phase": "focus", "mins": 25 } }
                                },
                                {
                                    "type": "button",
                                    "id": "btn-50",
                                    "label": "深度 50m",
                                    "on_click": { "action": "emit", "action_id": "start", "payload": { "phase": "focus", "mins": 50 } }
                                },
                                {
                                    "type": "button",
                                    "id": "btn-5",
                                    "label": "短休 5m",
                                    "on_click": { "action": "emit", "action_id": "start", "payload": { "phase": "break", "mins": 5 } }
                                },
                                {
                                    "type": "button",
                                    "id": "btn-15",
                                    "label": "长休 15m",
                                    "on_click": { "action": "emit", "action_id": "start", "payload": { "phase": "break", "mins": 15 } }
                                }
                            ]
                        },
                        {
                            "type": "row",
                            "id": "controls",
                            "gap": 8.0,
                            "children": [
                                {
                                    "type": "button",
                                    "id": "btn-done",
                                    "label": "标记完成",
                                    "disabled": state.phase == "idle",
                                    "on_click": { "action": "emit", "action_id": "complete", "payload": {} }
                                },
                                {
                                    "type": "button",
                                    "id": "btn-reset",
                                    "label": "重置",
                                    "danger": true,
                                    "disabled": state.phase == "idle",
                                    "on_click": { "action": "emit", "action_id": "reset", "payload": {} }
                                }
                            ]
                        }
                    ]
                },
                {
                    "type": "card",
                    "id": "stats-card",
                    "title": "会话统计",
                    "children": [
                        {
                            "type": "key_value_list",
                            "id": "stats-kv",
                            "items": [
                                { "key": "完成专注", "value": format!("{} 轮", state.completed_sessions) },
                                { "key": "累计专注时长", "value": format!("{} 分钟", state.total_focus_mins) },
                                { "key": "完成休息", "value": format!("{} 次", state.completed_breaks) },
                                { "key": "连续专注 Streak", "value": format!("{}", state.streak) }
                            ]
                        },
                        {
                            "type": "chart",
                            "id": "stats-chart",
                            "kind": "bar",
                            "title": "累计分布",
                            "series": [
                                {
                                    "name": "次数",
                                    "points": [
                                        { "label": "专注", "value": state.completed_sessions as f64 },
                                        { "label": "休息", "value": state.completed_breaks as f64 }
                                    ]
                                }
                            ]
                        }
                    ]
                }
            ]
        }
    })
    .to_string()
}

struct FocusCompanion;

impl exports::zhuye::desktop::lifecycle::Guest for FocusCompanion {
    fn on_activate(_reason_json: String) -> Result<(), String> {
        let state = load_state();
        sync_status_chip(&state);
        zhuye::desktop::host_context::log("info", "focus-companion activated");
        Ok(())
    }

    fn on_event(event_json: String) -> Result<(), String> {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&event_json) {
            if v.get("topic").and_then(|s| s.as_str()) == Some("timer_tick") {
                if let Some(at_ms) = v.get("at_ms").and_then(|n| n.as_i64()) {
                    handle_tick(at_ms);
                }
            }
        }
        Ok(())
    }

    fn on_deactivate() -> Result<(), String> {
        Ok(())
    }
}

impl exports::zhuye::desktop::views::Guest for FocusCompanion {
    fn render_view(_view_id: String, _ctx_json: String) -> Result<String, String> {
        Ok(build_view_json())
    }

    fn on_action(_view_id: String, action_id: String, payload_json: String) -> Result<String, String> {
        let payload: serde_json::Value = serde_json::from_str(&payload_json).unwrap_or(serde_json::Value::Null);
        match action_id.as_str() {
            "start" => {
                let phase = payload.get("phase").and_then(|v| v.as_str()).unwrap_or("focus");
                let mins = payload.get("mins").and_then(|v| v.as_u64()).unwrap_or(25) as u32;
                start_phase(phase, mins)?;
            }
            "complete" => complete_active()?,
            "reset" => reset_timer()?,
            _ => {}
        }
        Ok(build_view_json())
    }
}

impl exports::zhuye::desktop::commands::Guest for FocusCompanion {
    fn invoke(command_id: String, _args_json: String) -> Result<String, String> {
        match command_id.as_str() {
            "open-focus" => zhuye::desktop::host_ui::open_view("focus-dock")?,
            "start-focus-25" => start_phase("focus", 25)?,
            "start-break-5" => start_phase("break", 5)?,
            "complete-session" => complete_active()?,
            "reset-timer" => reset_timer()?,
            other => return Err(format!("未知命令: {other}")),
        }
        Ok("{}".into())
    }
}

impl exports::zhuye::desktop::providers::Guest for FocusCompanion {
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

export!(FocusCompanion);
