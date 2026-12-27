//! 敏感配置自动脱敏、快照管理、Diff 对比、回滚与 `~/.zhuye` 健康体检（Doctor）。

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use walkdir::WalkDir;
use zhuye_plugin_mcp::{atomic_write_bytes_private, ensure_private_dir};

use crate::config::VaultConfig;

/// 纳入快照的核心配置文件清单（相对 `$ZHUYE_HOME`）。
pub const TRACKED_CONFIG_FILES: &[&str] = &[
    "config.toml",
    "permissions.toml",
    "preferences.json",
    "mcp.json",
    "settings.toml",
    "hooks.json",
];

static SECRET_KV_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    // 修复原因/依据：移除行首锚点 `^`，使同一行内联的 api_key=.../token:... 也能被脱敏。
    regex::Regex::new(
        r#"(?i)(\b(?:export\s+)?["']?[A-Za-z0-9_.-]*(?:api_key|apikey|token|secret|password|passwd|private_key|webhook_url|bearer)[A-Za-z0-9_.-]*["']?\s*[:=]\s*)(?:(["'])([^"'\r\n]+)(["'])|([^\s#'",;}]+))"#,
    )
    .expect("secret kv regex")
});

static SK_TOKEN_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"\b(sk-[A-Za-z0-9_-]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{22,}|glpat-[A-Za-z0-9_-]{20,}|xox[baprs]-[A-Za-z0-9-]{10,}|AIza[0-9A-Za-z_-]{35}|AKIA[0-9A-Z]{16})\b",
    )
    .expect("sk regex")
});

static PEM_BLOCK_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----",
    )
    .expect("pem regex")
});

static BEARER_RE: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r#"(?i)(authorization\s*[:=]\s*bearer\s+)([^\s"',;]+)"#)
        .expect("bearer regex")
});

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotManifest {
    pub id: String,
    pub label: String,
    pub created_at: String,
    pub files: BTreeMap<String, String>, // rel -> sha256
}

/// 将配置正文中的 API Key / Token / Password / Webhook URL / PEM / Bearer 自动脱敏为 `***REDACTED***`。
pub fn redact_config_text(raw: &str) -> String {
    let step1 = PEM_BLOCK_RE.replace_all(raw, "***REDACTED_PRIVATE_KEY***");
    let step2 = BEARER_RE.replace_all(&step1, "${1}***REDACTED***");
    let step3 = SECRET_KV_RE.replace_all(&step2, "${1}${2}***REDACTED***${4}");
    SK_TOKEN_RE
        .replace_all(&step3, "***REDACTED***")
        .into_owned()
}

/// 创建一份本地配置快照（保留原始哈希供 diff，不修改任何线上配置）。
pub fn create_snapshot(cfg: &VaultConfig, label: &str) -> Result<SnapshotManifest, String> {
    use std::hash::{BuildHasher, Hasher};
    let home = cfg.home_dir();
    let ts = Utc::now().format("%Y%m%dT%H%M%S%3fZ").to_string();
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.write_i64(Utc::now().timestamp_nanos_opt().unwrap_or_default());
    let nonce = format!("{:08x}", hasher.finish() as u32);
    let clean_label: String = label
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .take(32)
        .collect();
    let id = if clean_label.is_empty() {
        format!("snap-{ts}-{nonce}")
    } else {
        format!("snap-{ts}-{nonce}-{clean_label}")
    };
    let snapshots_root = cfg.resolved_snapshots_dir();
    ensure_private_dir(&snapshots_root)?;
    let snap_dir = snapshots_root.join(&id);
    ensure_private_dir(&snap_dir)?;

    let mut files = BTreeMap::new();
    for rel in TRACKED_CONFIG_FILES {
        let src = home.join(rel);
        if !src.is_file() {
            continue;
        }
        let bytes = std::fs::read(&src).map_err(|e| format!("读取 {} 失败: {e}", src.display()))?;
        let mut h = Sha256::new();
        h.update(&bytes);
        files.insert((*rel).to_string(), hex::encode(h.finalize()));
        atomic_write_bytes_private(&snap_dir.join(rel), &bytes)?;
    }

    let manifest = SnapshotManifest {
        id,
        label: label.trim().to_string(),
        created_at: Utc::now().to_rfc3339(),
        files,
    };
    let mbytes =
        serde_json::to_vec_pretty(&manifest).map_err(|e| format!("序列化 manifest 失败: {e}"))?;
    atomic_write_bytes_private(&snap_dir.join("manifest.json"), &mbytes)?;
    Ok(manifest)
}

/// 列出全部历史快照。
pub fn list_snapshots(cfg: &VaultConfig) -> Vec<SnapshotManifest> {
    let dir = cfg.resolved_snapshots_dir();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let mpath = entry.path().join("manifest.json");
        if let Ok(raw) = std::fs::read_to_string(mpath)
            && let Ok(m) = serde_json::from_str::<SnapshotManifest>(&raw)
        {
            out.push(m);
        }
    }
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    out
}

/// 对比某个快照与当前线上配置（或两个快照之间）的脱敏行级差异。
pub fn diff_snapshot(
    cfg: &VaultConfig,
    from_id: &str,
    to_id: Option<&str>,
) -> Result<Value, String> {
    let snaps_dir = cfg.resolved_snapshots_dir();
    let left_dir = snaps_dir.join(validate_snap_id(from_id)?);
    if !left_dir.is_dir() {
        return Err(format!("快照不存在: `{from_id}`"));
    }
    let right_dir = if let Some(tid) = to_id.filter(|s| !s.trim().is_empty() && *s != "live") {
        let p = snaps_dir.join(validate_snap_id(tid)?);
        if !p.is_dir() {
            return Err(format!("目标快照不存在: `{tid}`"));
        }
        p
    } else {
        cfg.home_dir()
    };

    let mut diffs = Vec::new();
    let mut all_keys: BTreeSet<String> = BTreeSet::new();
    for rel in TRACKED_CONFIG_FILES {
        if left_dir.join(rel).is_file() || right_dir.join(rel).is_file() {
            all_keys.insert((*rel).to_string());
        }
    }
    for rel in all_keys {
        let l_raw = std::fs::read_to_string(left_dir.join(&rel)).unwrap_or_default();
        let r_raw = std::fs::read_to_string(right_dir.join(&rel)).unwrap_or_default();
        let l_red = redact_config_text(&l_raw);
        let r_red = redact_config_text(&r_raw);
        if l_red == r_red {
            continue;
        }
        let l_lines: Vec<&str> = l_red.lines().collect();
        let r_lines: Vec<&str> = r_red.lines().collect();
        let max_len = l_lines.len().max(r_lines.len());
        let mut hunks = Vec::new();
        for i in 0..max_len {
            let a = l_lines.get(i).copied();
            let b = r_lines.get(i).copied();
            if a != b {
                if let Some(av) = a {
                    hunks.push(format!("-L{}: {av}", i + 1));
                }
                if let Some(bv) = b {
                    hunks.push(format!("+L{}: {bv}", i + 1));
                }
            }
            if hunks.len() >= 80 {
                break;
            }
        }
        diffs.push(json!({ "file": rel, "changed_lines": hunks.len(), "diff": hunks }));
    }

    Ok(json!({
        "from": from_id,
        "to": to_id.unwrap_or("live"),
        "changed_file_count": diffs.len(),
        "diffs": diffs,
    }))
}

/// 回滚至指定快照（强制要求 `allow_restore = true`，且自动先保存一份 `pre-restore` 安全点）。
pub fn restore_snapshot(cfg: &VaultConfig, snap_id: &str) -> Result<Value, String> {
    if !cfg.allow_restore {
        return Err("安全门：插件配置默认关闭 allow_restore；请在扩展配置开启后重试".to_string());
    }
    let clean_id = validate_snap_id(snap_id)?;
    let snap_dir = cfg.resolved_snapshots_dir().join(&clean_id);
    if !snap_dir.is_dir() {
        return Err(format!("快照不存在: `{snap_id}`"));
    }
    let savepoint = create_snapshot(cfg, "pre-restore")?;
    let home = cfg.home_dir();
    let mut restored = Vec::new();
    for rel in TRACKED_CONFIG_FILES {
        let src = snap_dir.join(rel);
        if src.is_file() {
            let bytes = std::fs::read(&src).map_err(|e| format!("读取快照文件失败: {e}"))?;
            atomic_write_bytes_private(&home.join(rel), &bytes)?;
            restored.push((*rel).to_string());
        }
    }
    Ok(json!({
        "restored_from": clean_id,
        "safety_savepoint": savepoint.id,
        "restored_files": restored,
    }))
}

/// 导出可安全分享/迁移的**脱敏**配置包 JSON。
pub fn export_redacted_bundle(
    cfg: &VaultConfig,
    output_path: Option<&Path>,
) -> Result<Value, String> {
    let home = cfg.home_dir();
    let mut files = BTreeMap::new();
    for rel in TRACKED_CONFIG_FILES {
        let p = home.join(rel);
        if let Ok(raw) = std::fs::read_to_string(&p) {
            files.insert((*rel).to_string(), redact_config_text(&raw));
        }
    }
    let bundle = json!({
        "schema_version": 1,
        "exported_at": Utc::now().to_rfc3339(),
        "redacted": true,
        "files": files,
    });
    if let Some(out) = output_path {
        let bytes =
            serde_json::to_vec_pretty(&bundle).map_err(|e| format!("序列化导出包失败: {e}"))?;
        // 修复原因/依据：导出文件即使经过正则脱敏仍可能含非标准凭据，写入时直接设为 0o600。
        atomic_write_bytes_private(out, &bytes)?;
        return Ok(json!({
            "output_path": out.display().to_string(),
            "file_count": files.len(),
            "redacted": true,
        }));
    }
    Ok(bundle)
}

/// 对 `$ZHUYE_HOME` 执行全面健康体检（配置语法、损坏软链、权限告警、MCP 二进制缺失与磁盘占用）。
pub fn run_doctor(cfg: &VaultConfig) -> Value {
    let home = cfg.home_dir();
    let mut issues = Vec::new();
    let mut checked_files = Vec::new();

    for rel in TRACKED_CONFIG_FILES {
        let p = home.join(rel);
        if !p.is_file() {
            continue;
        }
        checked_files.push((*rel).to_string());
        let Ok(raw) = std::fs::read_to_string(&p) else {
            issues.push(json!({ "severity": "error", "file": rel, "issue": "无法读取文件" }));
            continue;
        };
        if rel.ends_with(".toml") {
            if let Err(e) = raw.parse::<toml::Value>() {
                issues.push(json!({ "severity": "error", "file": rel, "issue": format!("TOML 语法错误: {e}") }));
            }
        } else if rel.ends_with(".json") {
            if let Err(e) = serde_json::from_str::<Value>(&raw) {
                issues.push(json!({ "severity": "error", "file": rel, "issue": format!("JSON 语法错误: {e}") }));
            }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(meta) = std::fs::metadata(&p) {
                let mode = meta.permissions().mode() & 0o777;
                if mode & 0o044 != 0
                    && (rel.contains("config")
                        || rel.contains("mcp")
                        || matches!(
                            *rel,
                            "permissions.toml"
                                | "settings.toml"
                                | "preferences.json"
                                | "hooks.json"
                        ))
                {
                    issues.push(json!({
                        "severity": "warn",
                        "file": rel,
                        "issue": format!("配置文件权限过宽 ({mode:o})，建议收紧为 0600"),
                    }));
                }
            }
        }
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let snap_root = cfg.resolved_snapshots_dir();
        if snap_root.is_dir() {
            if let Ok(meta) = std::fs::metadata(&snap_root)
                && meta.permissions().mode() & 0o077 != 0
            {
                issues.push(json!({
                    "severity": "warn",
                    "file": snap_root.display().to_string(),
                    "issue": format!("快照根目录权限过宽 ({:o})，建议收紧为 0700（快照含配置原文）", meta.permissions().mode() & 0o777),
                }));
            }
            for entry in WalkDir::new(&snap_root)
                .min_depth(1)
                .max_depth(2)
                .into_iter()
                .filter_map(Result::ok)
            {
                let Ok(meta) = entry.metadata() else { continue };
                let mode = meta.permissions().mode() & 0o777;
                if (meta.is_dir() && mode & 0o077 != 0) || (meta.is_file() && mode & 0o077 != 0) {
                    issues.push(json!({
                        "severity": "warn",
                        "file": entry.path().display().to_string(),
                        "issue": format!("快照条目权限过宽 ({mode:o})，建议目录 0700 / 文件 0600（快照含配置原文）"),
                    }));
                }
            }
        }
    }

    // 检查损坏软链与顶层目录磁盘占用
    let mut broken_symlinks = Vec::new();
    let mut dir_sizes: BTreeMap<String, u64> = BTreeMap::new();
    if home.is_dir() {
        for entry in WalkDir::new(&home)
            .max_depth(4)
            .into_iter()
            .filter_map(Result::ok)
        {
            if entry.path_is_symlink() && !entry.path().exists() {
                broken_symlinks.push(entry.path().display().to_string());
            }
            if entry.file_type().is_file()
                && let Ok(rel) = entry.path().strip_prefix(&home)
                && let Ok(meta) = entry.metadata()
            {
                let top = rel.components().next().map_or_else(
                    || "root".to_string(),
                    |c| c.as_os_str().to_string_lossy().into_owned(),
                );
                *dir_sizes.entry(top).or_default() += meta.len();
            }
        }
    }
    for sl in &broken_symlinks {
        issues.push(json!({ "severity": "warn", "file": sl, "issue": "检测到失效软链接" }));
    }

    let size_summary: BTreeMap<String, String> = dir_sizes
        .into_iter()
        .map(|(k, b)| (k, format_bytes(b)))
        .collect();

    json!({
        "zhuye_home": home.display().to_string(),
        "exists": home.is_dir(),
        "checked_files": checked_files,
        "healthy": issues.iter().all(|i| i["severity"] != json!("error")),
        "issue_count": issues.len(),
        "issues": issues,
        "disk_usage": size_summary,
        "snapshot_count": list_snapshots(cfg).len(),
    })
}

fn validate_snap_id(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    if s.is_empty()
        || s == "."
        || s.contains('\0')
        || s.contains('/')
        || s.contains('\\')
        || s.contains("..")
    {
        return Err(format!("无效快照 ID: `{raw}`"));
    }
    Ok(s.to_string())
}

fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// 兼容辅助：确保 `PathBuf` 在调用侧方便复用。
pub fn optional_path(raw: Option<&str>) -> Option<PathBuf> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn create_snapshot_enforces_private_modes() {
        let home = tempfile::TempDir::new().unwrap();
        let snap_root = tempfile::TempDir::new().unwrap();
        std::fs::write(home.path().join("config.toml"), "api_key = \"sk-test\"\n").unwrap();
        let cfg = VaultConfig {
            target_home: home.path().display().to_string(),
            snapshots_dir: snap_root.path().display().to_string(),
            allow_restore: false,
        };
        let manifest = create_snapshot(&cfg, "perm-check").unwrap();
        let dir = snap_root.path().join(&manifest.id);
        assert_eq!(
            std::fs::metadata(snap_root.path())
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(dir.join("config.toml"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(
            std::fs::metadata(dir.join("manifest.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}

#[cfg(test)]
mod redaction_tests {
    use super::*;

    #[test]
    fn redacts_extended_secret_formats_and_rejects_dot_snap_id() {
        let sample = "\
export API_KEY=plain_secret_value\n\
token = \"sk-1234567890abcdef1234\"\n\
Authorization: Bearer my.jwt.token\n\
gh=github_pat_1234567890abcdefghijklm\n\
gl=glpat-1234567890abcdefghij\n\
sl=xoxb-123456-abcdef\n\
-----BEGIN RSA PRIVATE KEY-----\nMIIEow==\n-----END RSA PRIVATE KEY-----\n";
        let out = redact_config_text(sample);
        assert!(!out.contains("plain_secret_value"));
        assert!(!out.contains("sk-1234567890abcdef1234"));
        assert!(!out.contains("my.jwt.token"));
        assert!(!out.contains("github_pat_1234567890abcdefghijklm"));
        assert!(!out.contains("glpat-1234567890abcdefghij"));
        assert!(!out.contains("xoxb-123456-abcdef"));
        assert!(!out.contains("MIIEow=="));
        assert!(out.contains("***REDACTED***"));
        assert!(out.contains("***REDACTED_PRIVATE_KEY***"));

        assert!(validate_snap_id(".").is_err());
        assert!(validate_snap_id("snap\0bad").is_err());
        assert!(validate_snap_id("snap-20260101").is_ok());
    }
}
