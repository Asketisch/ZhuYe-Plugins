//! Lockfile 依赖清点（Cargo.lock / package-lock.json / requirements.txt / go.mod）与 OSV CVE 批量查询。

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::config::SecurityConfig;

#[derive(Debug, Clone)]
pub struct DepRecord {
    pub ecosystem: String,
    pub name: String,
    pub version: String,
    pub source: String,
}

/// 解析仓库目录下的 lockfile / 依赖清单并可选联网查询 OSV.dev 漏洞库。
pub async fn audit_dependencies(
    target_dir: &Path,
    cfg: &SecurityConfig,
    online_osv: bool,
) -> Result<Value, String> {
    if !target_dir.exists() {
        return Err(format!("目录不存在: {}", target_dir.display()));
    }
    let mut deps = Vec::new();
    let mut parsed_files = Vec::new();

    let cargo_lock = target_dir.join("Cargo.lock");
    if cargo_lock.is_file() {
        parsed_files.push("Cargo.lock");
        deps.extend(parse_cargo_lock(&cargo_lock)?);
    }
    let pkg_lock = target_dir.join("package-lock.json");
    if pkg_lock.is_file() {
        parsed_files.push("package-lock.json");
        deps.extend(parse_package_lock(&pkg_lock)?);
    }
    let req_txt = target_dir.join("requirements.txt");
    if req_txt.is_file() {
        parsed_files.push("requirements.txt");
        deps.extend(parse_requirements_txt(&req_txt)?);
    }
    let go_mod = target_dir.join("go.mod");
    if go_mod.is_file() {
        parsed_files.push("go.mod");
        deps.extend(parse_go_mod(&go_mod)?);
    }

    if parsed_files.is_empty() {
        return Err(format!(
            "在 {} 下未找到受支持的依赖文件（Cargo.lock / package-lock.json / requirements.txt / go.mod）",
            target_dir.display()
        ));
    }

    // 统计重复版本与潜在风险来源（非 HTTPS git/http 依赖）。
    let mut by_pkg: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    let mut supply_chain_notes = Vec::new();
    for d in &deps {
        by_pkg
            .entry((d.ecosystem.clone(), d.name.clone()))
            .or_default()
            .insert(d.version.clone());
        if d.source.starts_with("http://") {
            supply_chain_notes.push(json!({
                "kind": "insecure-http-source",
                "package": d.name,
                "version": d.version,
                "source": d.source,
            }));
        }
    }
    let duplicates: Vec<Value> = by_pkg
        .iter()
        .filter(|(_, vers)| vers.len() > 1)
        .take(50)
        .map(|((eco, name), vers)| {
            json!({
                "ecosystem": eco,
                "name": name,
                "versions": vers.iter().collect::<Vec<_>>(),
            })
        })
        .collect();

    let osv_result = if online_osv && cfg.enable_online_osv {
        query_osv_batch(&deps, cfg).await
    } else {
        json!({ "enabled": false, "vulnerabilities": [] })
    };

    Ok(json!({
        "directory": target_dir.display().to_string(),
        "manifests": parsed_files,
        "totalDependencies": deps.len(),
        "uniquePackages": by_pkg.len(),
        "duplicateVersionCount": duplicates.len(),
        "duplicateVersions": duplicates,
        "supplyChainNotes": supply_chain_notes,
        "osv": osv_result,
    }))
}

fn parse_cargo_lock(path: &Path) -> Result<Vec<DepRecord>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let val: toml::Value =
        toml::from_str(&text).map_err(|e| format!("解析 Cargo.lock 失败: {e}"))?;
    let mut out = Vec::new();
    for pkg in val
        .get("package")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
    {
        let Some(name) = pkg.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(version) = pkg.get("version").and_then(|v| v.as_str()) else {
            continue;
        };
        let source = pkg
            .get("source")
            .and_then(|v| v.as_str())
            .unwrap_or("workspace/local");
        if source == "workspace/local" {
            continue;
        }
        out.push(DepRecord {
            ecosystem: "crates.io".to_string(),
            name: name.to_string(),
            version: version.to_string(),
            source: source.to_string(),
        });
    }
    Ok(out)
}

fn parse_package_lock(path: &Path) -> Result<Vec<DepRecord>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let val: Value =
        serde_json::from_str(&text).map_err(|e| format!("解析 package-lock.json 失败: {e}"))?;
    let mut out = Vec::new();
    if let Some(pkgs) = val.get("packages").and_then(Value::as_object) {
        for (k, v) in pkgs {
            if k.is_empty() {
                continue;
            }
            let name = k.rsplit("node_modules/").next().unwrap_or(k);
            let Some(ver) = v.get("version").and_then(Value::as_str) else {
                continue;
            };
            let source = v.get("resolved").and_then(Value::as_str).unwrap_or("npm");
            out.push(DepRecord {
                ecosystem: "npm".to_string(),
                name: name.to_string(),
                version: ver.to_string(),
                source: source.to_string(),
            });
        }
    }
    Ok(out)
}

fn parse_requirements_txt(path: &Path) -> Result<Vec<DepRecord>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        if trimmed.is_empty() || trimmed.starts_with('-') {
            continue;
        }
        if let Some((name, ver)) = trimmed.split_once("==") {
            out.push(DepRecord {
                ecosystem: "PyPI".to_string(),
                name: name.trim().to_string(),
                version: ver.trim().to_string(),
                source: "PyPI".to_string(),
            });
        }
    }
    Ok(out)
}

fn parse_go_mod(path: &Path) -> Result<Vec<DepRecord>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut in_require = false;
    for raw in text.lines() {
        let line = raw.split("//").next().unwrap_or("").trim();
        if line == "require (" {
            in_require = true;
            continue;
        }
        if line == ")" {
            in_require = false;
            continue;
        }
        let body = line.strip_prefix("require ").unwrap_or(line);
        if (in_require || line.starts_with("require "))
            && let Some((pkg, ver)) = body.split_once(char::is_whitespace)
        {
            out.push(DepRecord {
                ecosystem: "Go".to_string(),
                name: pkg.trim().to_string(),
                version: ver.trim().to_string(),
                source: "Go".to_string(),
            });
        }
    }
    Ok(out)
}

async fn query_osv_batch(deps: &[DepRecord], cfg: &SecurityConfig) -> Value {
    let (osv_url, pinned_addrs) = match cfg.validate_osv_url().await {
        Ok(res) => res,
        Err(err) => {
            return json!({ "enabled": true, "blocked": true, "error": err, "vulnerabilities": [] });
        }
    };
    let mut builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none());
    if !pinned_addrs.is_empty()
        && let Some(domain) = osv_url.host_str()
    {
        builder = builder.resolve_to_addrs(domain, &pinned_addrs);
    }
    let client = match builder.build() {
        Ok(c) => c,
        Err(e) => return json!({ "enabled": true, "error": e.to_string(), "vulnerabilities": [] }),
    };

    let sample: Vec<&DepRecord> = deps.iter().take(250).collect();
    let queries: Vec<Value> = sample
        .iter()
        .map(|d| {
            json!({
                "package": { "name": d.name, "ecosystem": d.ecosystem },
                "version": d.version,
            })
        })
        .collect();

    let resp = match client
        .post(osv_url)
        .json(&json!({ "queries": queries }))
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return json!({
                "enabled": true,
                "offlineOrSkipped": true,
                "error": format!("连接 OSV 服务失败（已优雅降级）: {e}"),
                "vulnerabilities": []
            });
        }
    };

    if resp.status().is_redirection() {
        return json!({
            "enabled": true,
            "blocked": true,
            "error": format!("安全限制：OSV 服务返回重定向 HTTP {}，已拒绝跟随", resp.status()),
            "vulnerabilities": []
        });
    }

    if !resp.status().is_success() {
        return json!({
            "enabled": true,
            "error": format!("OSV HTTP {}", resp.status()),
            "vulnerabilities": []
        });
    }

    let mut buf = Vec::new();
    let mut resp = resp;
    while let Ok(Some(chunk)) = resp.chunk().await {
        if let Err(e) = zhuye_plugin_mcp::append_body_chunk_bounded(
            &mut buf,
            &chunk,
            zhuye_plugin_mcp::DEFAULT_MAX_HTTP_BODY_BYTES,
            true,
        ) {
            return json!({ "enabled": true, "error": e, "vulnerabilities": [] });
        }
    }
    let Ok(body) = serde_json::from_slice::<Value>(&buf) else {
        return json!({ "enabled": true, "error": "OSV 响应非有效 JSON", "vulnerabilities": [] });
    };

    let mut vulns = Vec::new();
    for (idx, item) in body
        .get("results")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
    {
        let Some(dep) = sample.get(idx) else {
            continue;
        };
        let ids: Vec<String> = item
            .get("vulns")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| v.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
        if !ids.is_empty() {
            vulns.push(json!({
                "package": dep.name,
                "version": dep.version,
                "ecosystem": dep.ecosystem,
                "ids": ids,
            }));
        }
    }

    json!({
        "enabled": true,
        "queriedCount": sample.len(),
        "vulnerablePackageCount": vulns.len(),
        "vulnerabilities": vulns,
    })
}
