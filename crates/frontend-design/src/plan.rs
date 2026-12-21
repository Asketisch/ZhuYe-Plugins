//! 设计计划的落盘与校验：`.zhuye/design/plans/<id>.json`。
//!
//! 计划是 `design_audit` 对照实现的依据：调色板与字体写成机器能比的值，自审写成两段人话。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zhuye_plugin_mcp::{atomic_write_bytes, opt_str};

use crate::color::{Rgba, parse_color};
use crate::rules::families;

/// 自审：这套设计最可能在哪里落俗，以及为此改了什么。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SelfReview {
    #[serde(default)]
    pub generic_risk: String,
    #[serde(default)]
    pub changes: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DesignPlan {
    pub id: String,
    #[serde(default)]
    pub brief: String,
    /// 角色名 → 颜色字面量，例如 `ink → #1b1b1b`。
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub palette: BTreeMap<String, String>,
    /// 角色名 → 字体，例如 `display → "Fraunces"`。
    #[serde(rename = "type", default, skip_serializing_if = "BTreeMap::is_empty")]
    pub type_pairs: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub principles: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub self_review: Option<SelfReview>,
    /// `draft` 或 `reviewed`；写齐两段自审才算 reviewed。
    pub status: String,
    #[serde(default)]
    pub updated_at: u64,
}

impl DesignPlan {
    /// 两段自审都写了才算认真自查过。
    pub fn is_reviewed(&self) -> bool {
        self.self_review.as_ref().is_some_and(|review| {
            !review.generic_risk.trim().is_empty() && !review.changes.trim().is_empty()
        })
    }

    pub fn palette_colors(&self) -> Vec<Rgba> {
        self.palette
            .values()
            .filter_map(|value| parse_color(value))
            .collect()
    }

    pub fn status_name(&self) -> &str {
        &self.status
    }

    /// 计划里出现过的全部字体名（每个角色的值可以是一串回退字体）。
    pub fn planned_families(&self) -> Vec<String> {
        self.type_pairs
            .values()
            .flat_map(|value| families(value))
            .collect()
    }
}

fn plans_dir(workspace: &Path) -> PathBuf {
    workspace.join(".zhuye").join("design").join("plans")
}

pub fn load(workspace: &Path, id: &str) -> Result<DesignPlan, String> {
    let path = plans_dir(workspace).join(format!("{id}.json"));
    let bytes = std::fs::read(&path).map_err(|_| format!("设计计划不存在: {id}"))?;
    let plan: DesignPlan =
        serde_json::from_slice(&bytes).map_err(|e| format!("设计计划 {id} 无法解析: {e}"))?;
    if plan.id != id {
        return Err(format!(
            "设计计划 {id} 的文件内容对不上（文件里是 `{}`）",
            plan.id
        ));
    }
    Ok(plan)
}

/// 最近更新的一份计划；没有计划时返回 `None`。
pub fn newest(workspace: &Path) -> Option<DesignPlan> {
    let mut plans = list(workspace);
    plans.sort_by(|a, b| {
        a.updated_at
            .cmp(&b.updated_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    plans.pop()
}

pub fn tool(workspace: &Path, args: &Value) -> Result<Value, String> {
    match opt_str(args, "action") {
        Some("save") => save(workspace, args),
        Some("get") => {
            let id = required_id(args)?;
            let plan = load(workspace, id)?;
            Ok(json!({ "plan": plan }))
        }
        Some("list") => {
            let mut plans: Vec<DesignPlan> = list(workspace);
            plans.sort_by(|a, b| a.id.cmp(&b.id));
            let summary: Vec<Value> = plans
                .iter()
                .map(|plan| json!({ "id": plan.id, "status": plan.status, "brief": plan.brief, "updated_at": plan.updated_at }))
                .collect();
            Ok(json!({ "plans": summary }))
        }
        Some("delete") => {
            let id = required_id(args)?;
            let path = plans_dir(workspace).join(format!("{id}.json"));
            std::fs::remove_file(&path).map_err(|_| format!("设计计划不存在: {id}"))?;
            Ok(json!({ "deleted": id }))
        }
        Some(other) => Err(format!(
            "未知的 action `{other}`，可用 save / get / list / delete"
        )),
        None => Err("缺少必需参数 `action`（save / get / list / delete）".to_string()),
    }
}

fn required_id(args: &Value) -> Result<&str, String> {
    let id = opt_str(args, "id").ok_or_else(|| "缺少必需参数 `id`".to_string())?;
    validate_id(id)?;
    Ok(id)
}

/// 保存计划：`id` 已存在时只覆盖这次给了的字段，其余保持原样。
fn save(workspace: &Path, args: &Value) -> Result<Value, String> {
    let id = match opt_str(args, "id") {
        Some(id) => Some(validate_id(id)?),
        None => None,
    };
    let existing = id.and_then(|id| load(workspace, id).ok());
    let creating = existing.is_none();
    let mut plan = existing.unwrap_or_default();

    if creating {
        // 新计划必须先说清楚是给什么做的
        plan.brief = opt_str(args, "brief")
            .ok_or_else(|| {
                "缺少必需参数 `brief`（一句话说明这是给什么产品 / 页面做的设计）".to_string()
            })?
            .to_string();
        plan.id = id.map_or_else(|| next_id(workspace), str::to_string);
    } else if let Some(brief) = opt_str(args, "brief") {
        plan.brief = brief.to_string();
    }

    if let Some(palette) = args.get("palette") {
        plan.palette = string_map(palette, "palette")?;
        for (role, value) in &plan.palette {
            if parse_color(value).is_none() {
                return Err(format!("palette.{role} 的值无法识别为颜色: {value}"));
            }
        }
    }
    if let Some(ty) = args.get("type").or_else(|| args.get("type_pairs")) {
        plan.type_pairs = string_map(ty, "type")?;
    }
    if let Some(principles) = args.get("principles") {
        let Some(items) = principles.as_array() else {
            return Err("`principles` 必须是字符串数组".to_string());
        };
        plan.principles = items
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
    }
    if let Some(review) = args.get("self_review") {
        let review: SelfReview = serde_json::from_value(review.clone())
            .map_err(|_| "`self_review` 必须是 { generic_risk, changes }".to_string())?;
        if review.generic_risk.trim().is_empty() || review.changes.trim().is_empty() {
            return Err(
                "self_review 要写成两段：generic_risk（这套设计最可能哪里落俗）与 changes（为此改了什么），两段都不能为空——写不出来就先别标成已自审"
                    .to_string(),
            );
        }
        plan.self_review = Some(review);
    }

    plan.status = if plan.is_reviewed() {
        "reviewed"
    } else {
        "draft"
    }
    .to_string();
    plan.updated_at = now_secs();
    let path = plans_dir(workspace).join(format!("{}.json", plan.id));
    let bytes =
        serde_json::to_string_pretty(&plan).map_err(|e| format!("序列化设计计划失败: {e}"))?;
    atomic_write_bytes(&path, bytes.as_bytes())?;
    Ok(json!({
        "id": plan.id,
        "status": plan.status,
        "created": creating,
        "path": format!(".zhuye/design/plans/{}.json", plan.id)
    }))
}

fn list(workspace: &Path) -> Vec<DesignPlan> {
    let Ok(entries) = std::fs::read_dir(plans_dir(workspace)) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
        .filter_map(|entry| std::fs::read(entry.path()).ok())
        .filter_map(|bytes| serde_json::from_slice::<DesignPlan>(&bytes).ok())
        .collect()
}

/// id 会成为文件名，所以只放行小写字母、数字、`-`、`_`。
fn validate_id(raw: &str) -> Result<&str, String> {
    let valid = (2..=48).contains(&raw.len())
        && raw.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'_'
        })
        && raw
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_alphanumeric());
    if valid {
        Ok(raw)
    } else {
        Err(format!(
            "id 只能由小写字母、数字、`-`、`_` 组成（2–48 个字符），收到的是: {raw}"
        ))
    }
}

fn next_id(workspace: &Path) -> String {
    let dir = plans_dir(workspace);
    (1..=9999)
        .map(|n| format!("plan-{n:03}"))
        .find(|id| !dir.join(format!("{id}.json")).exists())
        .unwrap_or_else(|| format!("plan-{}", now_secs()))
}

fn string_map<'a>(value: &'a Value, field: &str) -> Result<BTreeMap<String, String>, String> {
    let Some(object) = value.as_object() else {
        return Err(format!("`{field}` 必须是「角色 → 值」的对象"));
    };
    object
        .iter()
        .map(|(role, value)| {
            let value = value
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("`{field}.{role}` 必须是非空字符串"))?;
            Ok((role.trim().to_string(), value.to_string()))
        })
        .collect()
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}
