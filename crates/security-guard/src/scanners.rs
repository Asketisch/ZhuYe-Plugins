//! 高精度密钥泄露扫描（掩码回显）与多语言静态安全反模式（SAST-Lite）扫描。

use std::path::Path;

use regex::Regex;
use serde_json::{Value, json};
use walkdir::WalkDir;

use crate::config::SecurityConfig;

#[derive(Clone, Copy)]
enum SecretSeverity {
    Critical,
    High,
    Medium,
}

impl SecretSeverity {
    fn as_str(self) -> &'static str {
        match self {
            Self::Critical => "critical",
            Self::High => "high",
            Self::Medium => "medium",
        }
    }
}

struct SecretRule {
    id: &'static str,
    title: &'static str,
    severity: SecretSeverity,
    pattern: &'static str,
}

const SECRET_RULES: &[SecretRule] = &[
    SecretRule {
        id: "private-key-pem",
        title: "Private Key PEM Header",
        severity: SecretSeverity::Critical,
        pattern: r"-----BEGIN (?:RSA |EC |DSA |OPENSSH |PGP )?PRIVATE KEY-----",
    },
    SecretRule {
        id: "aws-access-key",
        title: "AWS Access Key ID",
        severity: SecretSeverity::Critical,
        pattern: r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b",
    },
    SecretRule {
        id: "github-token",
        title: "GitHub Personal/OAuth Token",
        severity: SecretSeverity::Critical,
        pattern: r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{30,}\b|\bgithub_pat_[A-Za-z0-9_]{30,}\b",
    },
    SecretRule {
        id: "gitlab-pat",
        title: "GitLab Personal Access Token",
        severity: SecretSeverity::Critical,
        pattern: r"\bglpat-[A-Za-z0-9_\-]{20,}\b",
    },
    SecretRule {
        id: "anthropic-key",
        title: "Anthropic API Key",
        severity: SecretSeverity::Critical,
        pattern: r"\bsk-ant-[A-Za-z0-9_\-]{20,}\b",
    },
    SecretRule {
        id: "openai-key",
        title: "OpenAI-style Secret Key",
        severity: SecretSeverity::High,
        pattern: r"\bsk-(?:proj-)?[A-Za-z0-9_\-]{24,}\b",
    },
    SecretRule {
        id: "google-api-key",
        title: "Google Cloud API Key",
        severity: SecretSeverity::High,
        pattern: r"\bAIza[0-9A-Za-z_\-]{35}\b",
    },
    SecretRule {
        id: "slack-token",
        title: "Slack Token",
        severity: SecretSeverity::High,
        pattern: r"\bxox[baprs]-[0-9]{8,}-[0-9A-Za-z\-]{10,}\b",
    },
    SecretRule {
        id: "stripe-live-key",
        title: "Stripe Live Secret Key",
        severity: SecretSeverity::Critical,
        pattern: r"\b[sr]k_live_[0-9A-Za-z]{20,}\b",
    },
    SecretRule {
        id: "db-uri-creds",
        title: "Database URI with Embedded Password",
        severity: SecretSeverity::High,
        pattern: r"(?i)\b(?:postgres|postgresql|mysql|mongodb(?:\+srv)?|redis|amqp)://[^:\s/]+:[^@\s]{4,}@[^\s/]+",
    },
    SecretRule {
        id: "jwt-token",
        title: "Hardcoded JWT Token",
        severity: SecretSeverity::Medium,
        pattern: r"\beyJ[A-Za-z0-9_\-]{10,}\.eyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\b",
    },
];

/// 对可能暴露的明文密钥做严格打码（严禁将原始密钥回显进上下文）。
pub fn mask_secret(raw: &str) -> String {
    let trimmed = raw.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 8 {
        return "***".to_string();
    }
    let head: String = chars.iter().take(4).collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}***{tail} (len={})", chars.len())
}

static COMPILED_SECRET_RULES: std::sync::LazyLock<Vec<(&'static SecretRule, Regex)>> =
    std::sync::LazyLock::new(|| {
        SECRET_RULES
            .iter()
            .filter_map(|r| Regex::new(r.pattern).ok().map(|re| (r, re)))
            .collect()
    });

static ASSIGN_RE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?:api_key|apikey|secret|token|password|passwd|private_key|auth_token)\s*[:=]\s*["']([A-Za-z0-9+/_=\-]{20,})["']"#,
    )
    .expect("assign regex valid")
});

/// 仅针对匹配到的密钥值本身判断是否为打码或占位符，避免同行其它占位词屏蔽真实密钥。
fn is_placeholder_value(val: &str) -> bool {
    val.contains("***")
        || (!val.is_empty() && val.chars().all(|c| c == '*'))
        || val.contains("EXAMPLE")
        || val.to_ascii_lowercase().contains("placeholder")
}

/// 扫描一段文本中的密钥命中（同时供 MCP 扫描与 PreToolUse Hook 复用）。
pub fn scan_text_for_secrets(
    text: &str,
    file_label: &str,
    entropy_threshold: f64,
    limit: usize,
) -> Vec<Value> {
    let mut findings = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        if findings.len() >= limit {
            break;
        }
        let line_no = idx + 1;
        let mut matched_line = false;
        for (rule, re) in COMPILED_SECRET_RULES.iter() {
            if let Some(m) = re
                .find_iter(line)
                .find(|m| !is_placeholder_value(m.as_str()))
            {
                findings.push(json!({
                    "rule": rule.id,
                    "title": rule.title,
                    "severity": rule.severity.as_str(),
                    "file": file_label,
                    "line": line_no,
                    "preview": mask_secret(m.as_str()),
                }));
                matched_line = true;
                break;
            }
        }
        if !matched_line {
            for caps in ASSIGN_RE.captures_iter(line) {
                let Some(secret_val) = caps.get(1) else {
                    continue;
                };
                let val = secret_val.as_str();
                if is_placeholder_value(val) {
                    continue;
                }
                if shannon_entropy(val) >= entropy_threshold {
                    findings.push(json!({
                        "rule": "high-entropy-assignment",
                        "title": "High-Entropy Credential Assignment",
                        "severity": "medium",
                        "file": file_label,
                        "line": line_no,
                        "preview": mask_secret(val),
                    }));
                    break;
                }
            }
        }
    }
    findings
}

fn shannon_entropy(s: &str) -> f64 {
    if s.is_empty() {
        return 0.0;
    }
    let mut counts = [0usize; 256];
    for &b in s.as_bytes() {
        counts[b as usize] += 1;
    }
    let len = s.len() as f64;
    let mut ent = 0.0f64;
    for &c in &counts {
        if c > 0 {
            let p = (c as f64) / len;
            ent -= p * p.log2();
        }
    }
    ent
}

/// 扫描文件或目录树中的密钥泄露。
pub fn scan_path_secrets(
    target: &Path,
    cfg: &SecurityConfig,
    limit: usize,
) -> Result<Value, String> {
    if !target.exists() {
        return Err(format!("路径不存在: {}", target.display()));
    }
    let ignores = cfg.ignore_dirs();
    let mut findings = Vec::new();
    let mut scanned_files = 0usize;

    let files = collect_scannable_files(target, &ignores);
    for path in files {
        if findings.len() >= limit {
            break;
        }
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.len() > 2 * 1024 * 1024 {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if bytes.contains(&0) {
            continue;
        }
        scanned_files += 1;
        let text = String::from_utf8_lossy(&bytes);
        let rel = path
            .strip_prefix(target)
            .unwrap_or(&path)
            .display()
            .to_string();
        let label = if rel.is_empty() {
            path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            )
        } else {
            rel
        };
        let mut hits =
            scan_text_for_secrets(&text, &label, cfg.entropy_threshold, limit - findings.len());
        findings.append(&mut hits);
    }

    Ok(json!({
        "target": target.display().to_string(),
        "scannedFiles": scanned_files,
        "findingCount": findings.len(),
        "findings": findings,
    }))
}

struct SastRule {
    id: &'static str,
    title: &'static str,
    severity: &'static str,
    exts: &'static [&'static str],
    pattern: &'static str,
    advice: &'static str,
}

const SAST_RULES: &[SastRule] = &[
    SastRule {
        id: "rust-unsafe-block",
        title: "Rust unsafe block / transmute",
        severity: "info",
        exts: &["rs"],
        pattern: r"\bunsafe\s*\{|\bstd::mem::transmute\b",
        advice: "核验是否存在 // SAFETY: 不变量说明并收窄作用域",
    },
    SastRule {
        id: "rust-shell-command",
        title: "Shell execution via sh -c / cmd /C",
        severity: "medium",
        exts: &["rs"],
        pattern: r#"Command::new\(\s*"(?:sh|bash|cmd)"\s*\)"#,
        advice: "尽量直接调用具体可执行文件并传参数数组，避免拼接 shell 字符串注入",
    },
    SastRule {
        id: "js-eval-or-xss",
        title: "Dangerous eval / innerHTML / dangerouslySetInnerHTML",
        severity: "high",
        exts: &["js", "jsx", "ts", "tsx", "mjs", "cjs"],
        pattern: r"\beval\s*\(|new\s+Function\s*\(|dangerouslySetInnerHTML|\.innerHTML\s*=",
        advice: "避免执行动态字符串或未转义 HTML 注入",
    },
    SastRule {
        id: "py-unsafe-deser-or-shell",
        title: "Python pickle / yaml.load / shell=True",
        severity: "high",
        exts: &["py"],
        pattern: r"\bpickle\.loads?\(|\byaml\.load\([^)]*\)|subprocess\.[a-zA-Z_]+\([^)]*shell\s*=\s*True",
        advice: "改用 yaml.safe_load、JSON/安全序列化，以及 shell=False 参数列表",
    },
    SastRule {
        id: "dockerfile-risk",
        title: "Dockerfile curl|sh / :latest / chmod 777",
        severity: "medium",
        exts: &["dockerfile"],
        pattern: r"(?i)curl\s+[^|]+\|\s*(?:ba)?sh|\bchmod\s+777\b|^FROM\s+[^\s:]+:latest\b",
        advice: "固定基础镜像版本标签并校验下载脚本 SHA-256",
    },
    SastRule {
        id: "gha-script-injection",
        title: "GitHub Actions untrusted event interpolation in run",
        severity: "high",
        exts: &["yml", "yaml"],
        pattern: r"\$\{\{\s*github\.event\.(?:issue|pull_request|comment|head_commit)\.(?:title|body|message)",
        advice: "先通过 step env: 变量中转，避免直接内插进 bash 脚本造成命令注入",
    },
];

/// 多语言轻量 SAST 静态安全扫描。
pub fn scan_path_sast(target: &Path, cfg: &SecurityConfig, limit: usize) -> Result<Value, String> {
    if !target.exists() {
        return Err(format!("路径不存在: {}", target.display()));
    }
    let ignores = cfg.ignore_dirs();
    let compiled: Vec<(&SastRule, Regex)> = SAST_RULES
        .iter()
        .filter_map(|r| Regex::new(r.pattern).ok().map(|re| (r, re)))
        .collect();

    let mut findings = Vec::new();
    let mut scanned_files = 0usize;

    for path in collect_scannable_files(target, &ignores) {
        if findings.len() >= limit {
            break;
        }
        let fname_lc = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let ext = if fname_lc == "dockerfile" || fname_lc.starts_with("dockerfile.") {
            "dockerfile".to_string()
        } else {
            path.extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
        };
        let applicable: Vec<_> = compiled
            .iter()
            .filter(|(r, _)| r.exts.contains(&ext.as_str()))
            .collect();
        if applicable.is_empty() {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        scanned_files += 1;
        let rel = path
            .strip_prefix(target)
            .unwrap_or(&path)
            .display()
            .to_string();

        for (idx, line) in text.lines().enumerate() {
            if findings.len() >= limit {
                break;
            }
            for (rule, re) in &applicable {
                if re.is_match(line) {
                    findings.push(json!({
                        "rule": rule.id,
                        "title": rule.title,
                        "severity": rule.severity,
                        "file": rel,
                        "line": idx + 1,
                        "advice": rule.advice,
                        "snippet": line.trim().chars().take(120).collect::<String>(),
                    }));
                }
            }
        }
    }

    Ok(json!({
        "target": target.display().to_string(),
        "scannedFiles": scanned_files,
        "findingCount": findings.len(),
        "findings": findings,
    }))
}

fn collect_scannable_files(target: &Path, ignores: &[String]) -> Vec<std::path::PathBuf> {
    if target.is_file() {
        return vec![target.to_path_buf()];
    }
    WalkDir::new(target)
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            !ignores.iter().any(|ig| ig == name.as_ref())
        })
        .flatten()
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
        .collect()
}
