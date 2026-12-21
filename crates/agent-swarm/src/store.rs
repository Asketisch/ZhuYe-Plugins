//! 运行状态存取：`.zhuye/swarm/runs/<run_id>/`，运行记录与报告都是 JSON。
//!
//! 磁盘上的记录按不可信输入处理：损坏即报错而不 panic；目录里混入的无关内容直接跳过。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zhuye_plugin_mcp::atomic_write_bytes;

pub const PATTERN_REVIEW: &str = "review";
pub const PATTERN_FANOUT: &str = "fanout";
pub const PATTERN_PIPELINE: &str = "pipeline";
pub const PATTERNS: [&str; 3] = [PATTERN_REVIEW, PATTERN_FANOUT, PATTERN_PIPELINE];

pub const STATUS_OPEN: &str = "open";
pub const STATUS_MERGED: &str = "merged";

pub const BRIEF_PENDING: &str = "pending";
pub const BRIEF_SUBMITTED: &str = "submitted";

pub const REPORT_STATUSES: [&str; 3] = ["done", "partial", "blocked"];
pub const SEVERITIES: [&str; 5] = ["critical", "high", "medium", "low", "info"];

/// 一份报告最多允许的发现数。
pub const MAX_FINDINGS: usize = 1000;
pub const MAX_CLAIMS: usize = 500;
/// 报告 JSON 的字节上限。
pub const MAX_REPORT_BYTES: usize = 512 * 1024;
pub const MAX_RUN_ID: usize = 48;

/// 当前 UTC 时间（纳秒精度，保证同一秒内的多次写入仍可排序）。
pub fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)
}

/// 运行 id 只允许小写字母、数字与连字符：天然排除了路径穿越与大写 / 空格歧义。
pub fn validate_run_id(run_id: &str) -> Result<(), String> {
    let bytes = run_id.as_bytes();
    let head_ok = bytes
        .first()
        .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    let shape = (2..=MAX_RUN_ID).contains(&bytes.len())
        && head_ok
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-');
    if shape {
        Ok(())
    } else {
        Err(format!(
            "`run_id` 无效：只允许小写字母、数字与连字符，长度 2..={MAX_RUN_ID}，且以字母或数字开头，收到 `{run_id}`"
        ))
    }
}

/// 一次协作运行。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Run {
    pub id: String,
    pub title: String,
    pub pattern: String,
    /// `open` → `merged`
    pub status: String,
    pub max_parallel: usize,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub briefs: Vec<Brief>,
    #[serde(default)]
    pub reports: Vec<ReportMeta>,
    #[serde(default)]
    pub merge: Option<Value>,
    #[serde(default)]
    pub verification: Option<Value>,
}

/// 交给子代理的一份简报。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Brief {
    pub id: String,
    pub role: String,
    pub title: String,
    pub stage: u32,
    pub instructions: String,
    pub context: String,
    pub files: Vec<String>,
    pub prompt: String,
    pub report_path: String,
    pub created_at: String,
    /// `pending` → `submitted`
    pub status: String,
}

/// 运行记录里的报告索引项。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportMeta {
    pub id: String,
    pub brief_id: Option<String>,
    pub role: String,
    pub title: String,
    pub status: String,
    pub findings: usize,
    pub claims: usize,
    pub submitted_at: String,
}

/// 一条发现（已归一：缺省字段补齐、严重度合法）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Finding {
    pub severity: String,
    pub title: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub line: u64,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub evidence: String,
}

/// 一条待核验的结论声明。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claim {
    pub claim: String,
    #[serde(default)]
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub line: u64,
}

/// 一份已通过表头校验的报告。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub status: String,
    pub title: String,
    pub findings: Vec<Finding>,
    #[serde(default)]
    pub claims: Vec<Claim>,
    #[serde(default)]
    pub summary: String,
    /// 各严重度的发现数（归档时写入，便于不读全文也能汇总）。
    #[serde(default)]
    pub severity: BTreeMap<String, usize>,
}

fn str_field(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

/// 校验并归一报告 JSON：`status`、`findings[]` 及其 `title` / `severity` 必须合法。
pub fn validate_report(v: &Value) -> Result<Report, String> {
    if !v.is_object() {
        return Err("报告必须是 JSON 对象".into());
    }
    let status = match v.get("status").and_then(Value::as_str).map(str::trim) {
        Some(s) if REPORT_STATUSES.contains(&s) => s.to_string(),
        Some(s) => {
            return Err(format!(
                "`status` 仅支持 {}，收到 `{s}`",
                REPORT_STATUSES.join(" / ")
            ));
        }
        None => {
            return Err(format!(
                "报告缺少 `status`（{}）",
                REPORT_STATUSES.join(" / ")
            ));
        }
    };
    let raw_findings = match v.get("findings") {
        Some(Value::Array(a)) => a,
        Some(_) => return Err("`findings` 必须是数组".into()),
        None => return Err("报告缺少 `findings` 数组（没有发现就给空数组）".into()),
    };
    if raw_findings.len() > MAX_FINDINGS {
        return Err(format!("`findings` 超过 {MAX_FINDINGS} 条"));
    }
    let mut findings = Vec::with_capacity(raw_findings.len());
    for (i, f) in raw_findings.iter().enumerate() {
        if !f.is_object() {
            return Err(format!("findings[{i}] 必须是对象"));
        }
        let title = str_field(f, "title");
        if title.is_empty() {
            return Err(format!("findings[{i}] 缺少 `title`"));
        }
        let severity = match f.get("severity").and_then(Value::as_str).map(str::trim) {
            None | Some("") => "info".to_string(),
            Some(s) if SEVERITIES.contains(&s) => s.to_string(),
            Some(s) => {
                return Err(format!(
                    "findings[{i}] 的 `severity` 不支持 `{s}`（{}）",
                    SEVERITIES.join(" / ")
                ));
            }
        };
        findings.push(Finding {
            severity,
            title: title.chars().take(500).collect(),
            path: str_field(f, "path").chars().take(1024).collect(),
            line: f.get("line").and_then(Value::as_u64).unwrap_or(0),
            description: str_field(f, "description"),
            evidence: str_field(f, "evidence"),
        });
    }
    let claims: Vec<Claim> = v
        .get("claims")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .take(MAX_CLAIMS)
        .map(|c| Claim {
            claim: str_field(c, "claim"),
            command: str_field(c, "command"),
            exit_code: c.get("exit_code").and_then(Value::as_i64),
            file: str_field(c, "file"),
            line: c.get("line").and_then(Value::as_u64).unwrap_or(0),
        })
        .collect();
    Ok(Report {
        status,
        title: str_field(v, "title").chars().take(300).collect(),
        severity: severity_counts_of(&findings),
        findings,
        claims,
        summary: str_field(v, "summary"),
    })
}

fn severity_counts_of(findings: &[Finding]) -> BTreeMap<String, usize> {
    let mut severity = BTreeMap::new();
    for f in findings {
        *severity.entry(f.severity.clone()).or_insert(0) += 1;
    }
    severity
}

/// 运行目录的存取入口。
pub struct Store {
    /// `.zhuye/swarm/runs`
    pub root: PathBuf,
}

impl Store {
    /// 以工作区为根；构造时不创建任何目录。
    pub fn open(workspace: &Path) -> Self {
        Self {
            root: workspace.join(".zhuye").join("swarm").join("runs"),
        }
    }

    /// 校验 id 后给出运行目录。
    pub fn run_dir(&self, run_id: &str) -> Result<PathBuf, String> {
        validate_run_id(run_id).map(|_| self.root.join(run_id))
    }

    fn run_file(&self, run_id: &str) -> Result<PathBuf, String> {
        self.run_dir(run_id).map(|d| d.join("run.json"))
    }

    fn report_file(&self, run_id: &str, report_id: &str) -> Result<PathBuf, String> {
        // 报告 id 由本库生成（b-001 / r-001）；外部传入的 id 同样只接受字母数字与连字符
        let safe = !report_id.is_empty()
            && report_id.len() <= 64
            && report_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !safe {
            return Err(format!("`report_id` 无效：`{report_id}`"));
        }
        Ok(self
            .run_dir(run_id)?
            .join("reports")
            .join(format!("{report_id}.json")))
    }

    pub fn exists(&self, run_id: &str) -> bool {
        self.run_file(run_id).is_ok_and(|f| f.is_file())
    }

    /// 读取运行记录；缺失与损坏分别报错。
    pub fn load(&self, run_id: &str) -> Result<Run, String> {
        let file = self.run_file(run_id)?;
        let bytes = std::fs::read(&file).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                format!("运行 `{run_id}` 不存在：先用 swarm_run_create 创建")
            } else {
                format!("无法读取运行 `{run_id}`: {e}")
            }
        })?;
        serde_json::from_slice::<Run>(&bytes).map_err(|e| {
            format!(
                "运行 `{run_id}` 的记录损坏（{e}）；用同一个 run_id 重新调用 swarm_run_create 可重建"
            )
        })
    }

    /// 原子写回运行记录。
    pub fn save(&self, run: &Run) -> Result<(), String> {
        let dir = self.run_dir(&run.id)?;
        let bytes = serde_json::to_vec_pretty(run).map_err(|e| e.to_string())?;
        atomic_write_bytes(&dir.join("run.json"), &bytes)
            .map_err(|e| format!("无法写入运行 `{}`: {e}", run.id))
    }

    /// 全部可读的运行，按最近更新倒序；损坏的记录与无关目录直接跳过。
    pub fn list(&self) -> Vec<Run> {
        let Ok(entries) = std::fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut runs: Vec<Run> = entries
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| self.load(&e.file_name().to_string_lossy()).ok())
            .collect();
        runs.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.id.cmp(&b.id)));
        runs
    }

    /// 只保留最近创建的 `keep` 个运行，其余整个目录删除并返回被删 id。
    pub fn prune(&self, keep: usize) -> Result<Vec<String>, String> {
        let mut runs = self.list();
        runs.sort_by(|a, b| a.created_at.cmp(&b.created_at).then(a.id.cmp(&b.id)));
        let excess = runs.len().saturating_sub(keep);
        let mut pruned = Vec::new();
        for run in runs.into_iter().take(excess) {
            let dir = self.run_dir(&run.id)?;
            match std::fs::remove_dir_all(&dir) {
                Ok(()) => pruned.push(run.id),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("清理旧运行 `{}` 失败: {e}", run.id)),
            }
        }
        Ok(pruned)
    }

    /// 归档报告并返回文件路径。
    pub fn save_report(
        &self,
        run_id: &str,
        report_id: &str,
        report: &Report,
    ) -> Result<PathBuf, String> {
        let file = self.report_file(run_id, report_id)?;
        let bytes = serde_json::to_vec_pretty(report).map_err(|e| e.to_string())?;
        atomic_write_bytes(&file, &bytes)
            .map_err(|e| format!("无法写入报告 `{report_id}`: {e}"))?;
        Ok(file)
    }

    pub fn load_report(&self, run_id: &str, report_id: &str) -> Result<Report, String> {
        let file = self.report_file(run_id, report_id)?;
        let bytes = std::fs::read(&file).map_err(|e| format!("无法读取报告 `{report_id}`: {e}"))?;
        serde_json::from_slice::<Report>(&bytes)
            .map_err(|e| format!("报告 `{report_id}` 不是合法 JSON: {e}"))
    }
}

/// 临时报告（没有对应简报）的下一个序号 id。
pub fn next_adhoc_id(reports: &[ReportMeta]) -> String {
    let n = reports.iter().filter(|r| r.id.starts_with("r-")).count() + 1;
    format!("r-{n:03}")
}

/// 构造报告索引项；空标题回落为角色名。
pub fn report_meta(
    id: &str,
    brief_id: Option<&str>,
    role: &str,
    report: &Report,
    at: &str,
) -> ReportMeta {
    ReportMeta {
        id: id.to_string(),
        brief_id: brief_id.map(str::to_string),
        role: role.to_string(),
        title: if report.title.is_empty() {
            role.to_string()
        } else {
            report.title.clone()
        },
        status: report.status.clone(),
        findings: report.findings.len(),
        claims: report.claims.len(),
        submitted_at: at.to_string(),
    }
}

/// 多份报告的发现严重度合计。
pub fn severity_counts(reports: &[Report]) -> Value {
    let mut total: BTreeMap<String, usize> = BTreeMap::new();
    for r in reports {
        for (k, n) in &r.severity {
            *total.entry(k.clone()).or_insert(0) += n;
        }
    }
    json!(total)
}
