//! 流式系统/应用日志分析器（透明支持 `.log` 与 `.gz` 归档，自动错误指纹聚类与异常等级统计）。

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use flate2::read::GzDecoder;
use regex::Regex;
use serde_json::{Value, json};

/// 分析单个日志文件（或 `.gz` 归档）。
pub fn analyze_log_file(
    path: &Path,
    regex_filter: Option<&str>,
    level_filter: Option<&str>,
    top_patterns: usize,
    max_lines: usize,
    max_mb: usize,
) -> Result<Value, String> {
    let meta =
        std::fs::metadata(path).map_err(|e| format!("无法读取日志文件 {}: {e}", path.display()))?;
    let cap = (max_mb as u64).saturating_mul(1024 * 1024);
    if meta.len() > cap {
        return Err(format!(
            "日志文件 {} ({} bytes) 超过上限 {max_mb} MiB",
            path.display(),
            meta.len()
        ));
    }

    let filter_re = regex_filter
        .map(Regex::new)
        .transpose()
        .map_err(|e| format!("无效正则 `{}`: {e}", regex_filter.unwrap_or("")))?;
    let want_lvl = level_filter.map(str::to_ascii_uppercase);

    let is_gz = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gz"));
    let file = File::open(path).map_err(|e| format!("打开日志文件失败: {e}"))?;
    let reader: Box<dyn BufRead> = if is_gz {
        Box::new(BufReader::new(GzDecoder::new(file)))
    } else {
        Box::new(BufReader::new(file))
    };

    let norm_uuid =
        Regex::new(r"[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}")
            .ok();
    let norm_hex = Regex::new(r"\b0x[0-9a-fA-F]+\b").ok();
    let norm_ip = Regex::new(r"\b\d{1,3}(?:\.\d{1,3}){3}(?::\d+)?\b").ok();
    let norm_ts = Regex::new(
        r"\b\d{4}[-/]\d{2}[-/]\d{2}[T\s]\d{2}:\d{2}:\d{2}(?:[.,]\d+)?(?:Z|[+-]\d{2}:?\d{2})?\b",
    )
    .ok();
    let norm_num = Regex::new(r"\b\d+\b").ok();

    let mut total_lines = 0usize;
    let mut matched_lines = 0usize;
    let mut err_count = 0usize;
    let mut warn_count = 0usize;
    let mut info_count = 0usize;
    let mut clusters: HashMap<String, (usize, String)> = HashMap::new();
    let mut recent_samples: Vec<String> = Vec::new();

    for line_res in reader.lines() {
        let Ok(line) = line_res else {
            break;
        };
        total_lines += 1;
        if total_lines > max_lines {
            break;
        }
        let upper = line.to_ascii_uppercase();
        let sev = if upper.contains("FATAL")
            || upper.contains("PANIC")
            || upper.contains("ERROR")
            || upper.contains("ERR ")
        {
            err_count += 1;
            "ERROR"
        } else if upper.contains("WARN") {
            warn_count += 1;
            "WARN"
        } else if upper.contains("INFO") {
            info_count += 1;
            "INFO"
        } else {
            "OTHER"
        };

        if let Some(wl) = &want_lvl
            && sev != wl
        {
            continue;
        }
        if let Some(re) = &filter_re
            && !re.is_match(&line)
        {
            continue;
        }
        matched_lines += 1;

        if sev == "ERROR" || sev == "WARN" || filter_re.is_some() {
            let mut sig = line.trim().to_string();
            if let Some(re) = &norm_ts {
                sig = re.replace_all(&sig, "<TS>").into_owned();
            }
            if let Some(re) = &norm_uuid {
                sig = re.replace_all(&sig, "<UUID>").into_owned();
            }
            if let Some(re) = &norm_ip {
                sig = re.replace_all(&sig, "<IP>").into_owned();
            }
            if let Some(re) = &norm_hex {
                sig = re.replace_all(&sig, "<HEX>").into_owned();
            }
            if let Some(re) = &norm_num {
                sig = re.replace_all(&sig, "<N>").into_owned();
            }
            let key: String = sig.chars().take(160).collect();
            let entry = clusters
                .entry(key)
                .or_insert_with(|| (0, line.chars().take(240).collect()));
            entry.0 += 1;

            if recent_samples.len() >= 15 {
                recent_samples.remove(0);
            }
            recent_samples.push(line.chars().take(240).collect());
        }
    }

    let mut ranked: Vec<(String, usize, String)> = clusters
        .into_iter()
        .map(|(pat, (cnt, ex))| (pat, cnt, ex))
        .collect();
    ranked.sort_by_key(|a| std::cmp::Reverse(a.1));
    ranked.truncate(top_patterns);

    Ok(json!({
        "path": path.display().to_string(),
        "gzip": is_gz,
        "scannedLines": total_lines.min(max_lines),
        "truncatedAtLineLimit": total_lines > max_lines,
        "matchedLines": matched_lines,
        "severityCounts": {
            "error": err_count,
            "warn": warn_count,
            "info": info_count,
        },
        "topPatterns": ranked.into_iter().map(|(pat, cnt, ex)| json!({
            "count": cnt,
            "signature": pat,
            "example": ex,
        })).collect::<Vec<_>>(),
        "recentSamples": recent_samples,
    }))
}
