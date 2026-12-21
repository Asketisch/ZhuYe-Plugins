//! 证据核验：报告里的每条 claim 都必须带可复核的证据，否则列为未证实。
//!
//! 接受两种证据——命令 + 退出码，或存在的文件 + 行号。核验不执行任何命令，只检查证据是否齐全、文件是否真实存在。

use serde::Serialize;
use serde_json::Value;

use crate::store::{Claim, Report};
use std::path::{Path, PathBuf};

/// 读取证据文件做行号校验的上限；超过则只确认文件存在。
const MAX_EVIDENCE_FILE: u64 = 4 * 1024 * 1024;

/// 一条 claim 的核验结果。
#[derive(Debug, Clone, Serialize)]
pub struct ClaimCheck {
    pub index: usize,
    pub claim: String,
    /// `command` / `file` 表示凭哪种证据通过。
    #[serde(rename = "type")]
    pub kind: Option<&'static str>,
    pub exit_code: Option<i64>,
    /// 未证实原因；通过时为 `None`。
    pub reason: Option<String>,
}

impl ClaimCheck {
    fn passed(index: usize, claim: &Claim, kind: &'static str) -> Self {
        Self {
            index,
            claim: claim.claim.chars().take(300).collect(),
            kind: Some(kind),
            exit_code: claim.exit_code,
            reason: None,
        }
    }

    fn failed(index: usize, claim: &Claim, reason: String) -> Self {
        Self {
            index,
            claim: claim.claim.chars().take(300).collect(),
            kind: None,
            exit_code: claim.exit_code,
            reason: Some(reason),
        }
    }

    fn failure_value(&self) -> Value {
        serde_json::json!({ "index": self.index, "claim": self.claim, "reason": self.reason })
    }
}

/// 相对路径以工作区根解析。
fn resolve_evidence_path(workspace: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        workspace.join(p)
    }
}

/// 证据文件存在且行号落在文件范围内时通过；无法读取的大文件 / 二进制只确认存在。
fn check_file_line(workspace: &Path, claim: &Claim) -> Result<&'static str, String> {
    let path = resolve_evidence_path(workspace, &claim.file);
    let meta = std::fs::metadata(&path).map_err(|_| format!("证据文件不存在：{}", claim.file))?;
    if !meta.is_file() {
        return Err(format!("证据路径不是文件：{}", claim.file));
    }
    if meta.len() > MAX_EVIDENCE_FILE {
        return Ok("file");
    }
    let bytes =
        std::fs::read(&path).map_err(|e| format!("无法读取证据文件 {}：{e}", claim.file))?;
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return Ok("file");
    };
    let total = text.lines().count() as u64;
    if claim.line > total {
        return Err(format!(
            "行号超出文件范围：{} 只有 {total} 行，claim 写的是第 {} 行",
            claim.file, claim.line
        ));
    }
    Ok("file")
}

/// 核验单条 claim。
pub fn check_claim(index: usize, claim: &Claim, workspace: &Path) -> ClaimCheck {
    if claim.claim.is_empty() {
        return ClaimCheck::failed(index, claim, "claim 文本为空".into());
    }
    if !claim.command.is_empty() && claim.exit_code.is_some() {
        // 非零退出码同样是证据：claim 说「命令会失败」时它正是所需证明
        return ClaimCheck::passed(index, claim, "command");
    }
    if !claim.file.is_empty() && claim.line > 0 {
        return match check_file_line(workspace, claim) {
            Ok(kind) => ClaimCheck::passed(index, claim, kind),
            Err(reason) => ClaimCheck::failed(index, claim, reason),
        };
    }
    if !claim.file.is_empty() {
        return ClaimCheck::failed(
            index,
            claim,
            format!(
                "证据缺行号：`file` 必须与 `line`（≥ 1）成对出现，收到 line={}",
                claim.line
            ),
        );
    }
    if !claim.command.is_empty() {
        return ClaimCheck::failed(
            index,
            claim,
            "证据缺退出码：`command` 必须与 `exit_code` 成对出现".into(),
        );
    }
    ClaimCheck::failed(
        index,
        claim,
        "缺少证据：需要 `command` + `exit_code`，或 `file` + `line`".into(),
    )
}

/// 核验一份报告的全部 claim。
pub fn verify_report(report: &Report, workspace: &Path) -> Vec<ClaimCheck> {
    report
        .claims
        .iter()
        .enumerate()
        .map(|(i, c)| check_claim(i, c, workspace))
        .collect()
}

impl ClaimCheck {
    /// 未证实项的紧凑 JSON（通过项只计数）。
    pub fn unverified_value(checks: &[ClaimCheck]) -> Vec<Value> {
        checks
            .iter()
            .filter(|c| c.reason.is_some())
            .map(ClaimCheck::failure_value)
            .collect()
    }
}
