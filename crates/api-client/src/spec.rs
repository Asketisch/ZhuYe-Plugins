//! OpenAPI 3.x / Swagger 2.0 规格解析与 JSON 结构化差异比较工具。

use std::collections::BTreeSet;

use serde_json::{Value, json};

/// 按点路径（如 `data.items.0.id`）或 JSON Pointer（`/data/items/0/id`）提取 JSON 值。
pub fn extract_json_path<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Some(root);
    }
    if trimmed.starts_with('/') {
        return root.pointer(trimmed);
    }
    let mut cur = root;
    for seg in trimmed.split('.') {
        if seg.is_empty() {
            continue;
        }
        cur = match cur {
            Value::Object(map) => map.get(seg)?,
            Value::Array(arr) => {
                let idx: usize = seg.parse().ok()?;
                arr.get(idx)?
            }
            _ => return None,
        };
    }
    Some(cur)
}

/// 递归比较两个 JSON 值的结构与取值差异。
pub fn diff_json_values(left: &Value, right: &Value, prefix: &str, out: &mut Vec<Value>) {
    if out.len() >= 200 || left == right {
        return;
    }
    match (left, right) {
        (Value::Object(lm), Value::Object(rm)) => {
            let keys: BTreeSet<&String> = lm.keys().chain(rm.keys()).collect();
            for k in keys {
                if out.len() >= 200 {
                    break;
                }
                let p = if prefix.is_empty() {
                    k.clone()
                } else {
                    format!("{prefix}.{k}")
                };
                match (lm.get(k), rm.get(k)) {
                    (Some(lv), None) => {
                        out.push(json!({ "path": p, "kind": "removed", "left": lv }))
                    }
                    (None, Some(rv)) => {
                        out.push(json!({ "path": p, "kind": "added", "right": rv }))
                    }
                    (Some(lv), Some(rv)) => diff_json_values(lv, rv, &p, out),
                    (None, None) => {}
                }
            }
        }
        (Value::Array(la), Value::Array(ra)) => {
            let max_len = la.len().max(ra.len()).min(100);
            for i in 0..max_len {
                if out.len() >= 200 {
                    break;
                }
                let p = format!("{prefix}[{i}]");
                match (la.get(i), ra.get(i)) {
                    (Some(lv), None) => {
                        out.push(json!({ "path": p, "kind": "removed", "left": lv }))
                    }
                    (None, Some(rv)) => {
                        out.push(json!({ "path": p, "kind": "added", "right": rv }))
                    }
                    (Some(lv), Some(rv)) => diff_json_values(lv, rv, &p, out),
                    (None, None) => {}
                }
            }
            if la.len() != ra.len() {
                out.push(json!({
                    "path": format!("{prefix}.length"),
                    "kind": "changed",
                    "left": la.len(),
                    "right": ra.len()
                }));
            }
        }
        _ => out.push(json!({
            "path": if prefix.is_empty() { "<root>" } else { prefix },
            "kind": "changed",
            "left": left,
            "right": right
        })),
    }
}

/// 探索 OpenAPI 3.x / Swagger 2.0 文档并解析 `$ref` 引用。
pub fn inspect_openapi_spec(
    doc: &Value,
    path_filter: Option<&str>,
    method_filter: Option<&str>,
    tag_filter: Option<&str>,
    operation_id: Option<&str>,
    limit: usize,
) -> Result<Value, String> {
    let title = doc
        .pointer("/info/title")
        .and_then(Value::as_str)
        .unwrap_or("(untitled)");
    let version = doc
        .pointer("/info/version")
        .and_then(Value::as_str)
        .unwrap_or("");
    let servers: Vec<String> = doc
        .get("servers")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|s| s.get("url").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let paths = doc
        .get("paths")
        .and_then(Value::as_object)
        .ok_or_else(|| "OpenAPI 文档缺少 `paths` 对象".to_string())?;

    let method_want = method_filter.map(str::to_ascii_lowercase);
    let path_want = path_filter.map(str::to_ascii_lowercase);
    let tag_want = tag_filter.map(str::to_ascii_lowercase);

    let mut ops = Vec::new();
    let http_methods = ["get", "post", "put", "patch", "delete", "head", "options"];

    for (path, path_item) in paths {
        if let Some(pf) = &path_want
            && !path.to_ascii_lowercase().contains(pf)
        {
            continue;
        }
        let Some(item_obj) = path_item.as_object() else {
            continue;
        };
        let path_params = item_obj.get("parameters").and_then(Value::as_array);
        for m in http_methods {
            if let Some(mw) = &method_want
                && m != mw
            {
                continue;
            }
            let Some(op_obj) = item_obj.get(m).and_then(Value::as_object) else {
                continue;
            };
            let op_id = op_obj
                .get("operationId")
                .and_then(Value::as_str)
                .unwrap_or("");
            if let Some(want_id) = operation_id
                && op_id != want_id
            {
                continue;
            }
            let tags: Vec<String> = op_obj
                .get("tags")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            if let Some(tw) = &tag_want
                && !tags.iter().any(|t| t.to_ascii_lowercase() == *tw)
            {
                continue;
            }

            let detail = operation_id.is_some();
            let summary = op_obj
                .get("summary")
                .and_then(Value::as_str)
                .or_else(|| op_obj.get("description").and_then(Value::as_str))
                .unwrap_or("");
            if detail {
                let mut merged_params = Vec::new();
                for p in path_params.into_iter().flatten() {
                    merged_params.push(resolve_refs(doc, p, 0));
                }
                if let Some(op_params) = op_obj.get("parameters").and_then(Value::as_array) {
                    for p in op_params {
                        merged_params.push(resolve_refs(doc, p, 0));
                    }
                }
                let req_body = op_obj.get("requestBody").map(|rb| resolve_refs(doc, rb, 0));
                let responses = op_obj.get("responses").map(|rs| resolve_refs(doc, rs, 0));
                ops.push(json!({
                    "method": m.to_ascii_uppercase(),
                    "path": path,
                    "operationId": op_id,
                    "tags": tags,
                    "summary": summary,
                    "parameters": merged_params,
                    "requestBody": req_body,
                    "responses": responses,
                }));
            } else {
                ops.push(json!({
                    "method": m.to_ascii_uppercase(),
                    "path": path,
                    "operationId": op_id,
                    "tags": tags,
                    "summary": summary,
                }));
            }
            if ops.len() >= limit {
                break;
            }
        }
        if ops.len() >= limit {
            break;
        }
    }

    Ok(json!({
        "title": title,
        "version": version,
        "servers": servers,
        "matchedOperations": ops.len(),
        "operations": ops,
    }))
}

fn resolve_refs(doc: &Value, node: &Value, depth: usize) -> Value {
    if depth >= 6 {
        return node.clone();
    }
    match node {
        Value::Object(map) => {
            if let Some(ref_str) = map.get("$ref").and_then(Value::as_str)
                && let Some(ptr) = ref_str.strip_prefix('#')
                && let Some(target) = doc.pointer(ptr)
            {
                return resolve_refs(doc, target, depth + 1);
            }
            let out = map
                .iter()
                .map(|(k, v)| (k.clone(), resolve_refs(doc, v, depth + 1)))
                .collect();
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(
            arr.iter()
                .map(|v| resolve_refs(doc, v, depth + 1))
                .collect(),
        ),
        other => other.clone(),
    }
}
