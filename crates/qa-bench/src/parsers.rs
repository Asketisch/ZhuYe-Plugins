//! 测试与覆盖率报告解析器：JUnit XML、LCOV 覆盖率、Cargo/libtest 输出解析与回归对比。

use std::path::Path;

use quick_xml::XmlVersion;
use quick_xml::events::Event;
use quick_xml::reader::Reader;
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JunitFailureItem {
    pub suite: String,
    pub classname: String,
    pub name: String,
    pub kind: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SlowTestItem {
    pub name: String,
    pub time_secs: f64,
}

pub fn parse_junit_xml_file(path: &Path) -> Result<Value, String> {
    if !path.is_file() {
        return Err(format!("JUnit XML 文件不存在: {}", path.display()));
    }
    let xml = std::fs::read_to_string(path).map_err(|e| format!("读取 JUnit XML 失败: {e}"))?;
    parse_junit_xml_str(&xml)
}

pub fn parse_junit_xml_str(xml: &str) -> Result<Value, String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut current_suite = String::new();
    let mut cur_case: Option<(String, String, f64)> = None;
    let mut cur_fail: Option<(String, String)> = None;
    let mut buf = Vec::new();

    let mut total_cases = 0_usize;
    let mut skipped_cases = 0_usize;
    let mut total_time = 0.0_f64;
    let mut failures: Vec<JunitFailureItem> = Vec::new();
    let mut slow_cases: Vec<SlowTestItem> = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_string();
                match tag.as_str() {
                    "testsuite" => {
                        current_suite = attr_str(&e, "name").unwrap_or_default();
                    }
                    "testcase" => {
                        total_cases += 1;
                        let name = attr_str(&e, "name").unwrap_or_default();
                        let class = attr_str(&e, "classname").unwrap_or_default();
                        let secs = attr_str(&e, "time")
                            .and_then(|s| s.parse::<f64>().ok())
                            .unwrap_or(0.0);
                        total_time += secs;
                        slow_cases.push(SlowTestItem {
                            name: format!("{class}::{name}")
                                .trim_start_matches(':')
                                .to_string(),
                            time_secs: secs,
                        });
                        cur_case = Some((class, name, secs));
                    }
                    "failure" | "error" => {
                        let msg = attr_str(&e, "message").unwrap_or_default();
                        cur_fail = Some((tag, msg));
                    }
                    "skipped" => {
                        skipped_cases += 1;
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_string();
                match tag.as_str() {
                    "testcase" => {
                        total_cases += 1;
                        let name = attr_str(&e, "name").unwrap_or_default();
                        let class = attr_str(&e, "classname").unwrap_or_default();
                        let secs = attr_str(&e, "time")
                            .and_then(|s| s.parse::<f64>().ok())
                            .unwrap_or(0.0);
                        total_time += secs;
                        slow_cases.push(SlowTestItem {
                            name: format!("{class}::{name}")
                                .trim_start_matches(':')
                                .to_string(),
                            time_secs: secs,
                        });
                    }
                    "failure" | "error" => {
                        if let Some((cls, nm, _)) = &cur_case {
                            failures.push(JunitFailureItem {
                                suite: current_suite.clone(),
                                classname: cls.clone(),
                                name: nm.clone(),
                                kind: tag,
                                message: attr_str(&e, "message").unwrap_or_default(),
                            });
                        }
                    }
                    "skipped" => {
                        skipped_cases += 1;
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(t)) => {
                if let Some((_, msg)) = &mut cur_fail
                    && let Ok(txt) = t.xml_content(XmlVersion::Implicit1_0)
                {
                    let trimmed = txt.trim();
                    if !trimmed.is_empty() {
                        if !msg.is_empty() {
                            msg.push('\n');
                        }
                        msg.push_str(trimmed);
                    }
                }
            }
            Ok(Event::End(e)) => {
                let tag = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if (tag == "failure" || tag == "error")
                    && let (Some((cls, nm, _)), Some((kind, msg))) = (&cur_case, cur_fail.take())
                {
                    failures.push(JunitFailureItem {
                        suite: current_suite.clone(),
                        classname: cls.clone(),
                        name: nm.clone(),
                        kind,
                        message: msg.chars().take(600).collect(),
                    });
                } else if tag == "testcase" {
                    cur_case = None;
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("解析 JUnit XML 失败: {e}")),
            _ => {}
        }
        buf.clear();
    }

    slow_cases.sort_by(|a, b| b.time_secs.total_cmp(&a.time_secs));
    slow_cases.truncate(15);

    let failed = failures.len();
    let passed = total_cases.saturating_sub(failed + skipped_cases);

    Ok(json!({
        "totalCases": total_cases,
        "passedCases": passed,
        "failedCases": failed,
        "skippedCases": skipped_cases,
        "totalTimeSecs": (total_time * 1000.0).round() / 1000.0,
        "slowestCases": slow_cases,
        "failures": failures,
    }))
}

fn attr_str(e: &quick_xml::events::BytesStart<'_>, key: &str) -> Option<String> {
    e.attributes()
        .flatten()
        .find(|a| a.key.as_ref() == key.as_bytes())
        .and_then(|a| a.normalized_value(XmlVersion::Implicit1_0).ok())
        .map(|s| s.to_string())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LcovFileReport {
    pub file: String,
    pub lines_found: u64,
    pub lines_hit: u64,
    pub line_coverage_pct: f64,
    pub funcs_found: u64,
    pub funcs_hit: u64,
}

pub fn parse_lcov_file(path: &Path, top_lowest: usize) -> Result<Value, String> {
    if !path.is_file() {
        return Err(format!("LCOV 文件不存在: {}", path.display()));
    }
    let raw = std::fs::read_to_string(path).map_err(|e| format!("读取 LCOV 失败: {e}"))?;
    parse_lcov_str(&raw, top_lowest)
}

pub fn parse_lcov_str(raw: &str, top_lowest: usize) -> Result<Value, String> {
    let mut cur_sf = String::new();
    let mut cur_lf = 0_u64;
    let mut cur_lh = 0_u64;
    let mut cur_fnf = 0_u64;
    let mut cur_fnh = 0_u64;

    let mut total_lf = 0_u64;
    let mut total_lh = 0_u64;
    let mut total_fnf = 0_u64;
    let mut total_fnh = 0_u64;
    let mut files: Vec<LcovFileReport> = Vec::new();

    for line in raw.lines() {
        let t = line.trim();
        if let Some(sf) = t.strip_prefix("SF:") {
            cur_sf = sf.to_string();
            cur_lf = 0;
            cur_lh = 0;
            cur_fnf = 0;
            cur_fnh = 0;
        } else if let Some(val) = t.strip_prefix("LF:") {
            cur_lf = val.parse().unwrap_or(0);
        } else if let Some(val) = t.strip_prefix("LH:") {
            cur_lh = val.parse().unwrap_or(0);
        } else if let Some(val) = t.strip_prefix("FNF:") {
            cur_fnf = val.parse().unwrap_or(0);
        } else if let Some(val) = t.strip_prefix("FNH:") {
            cur_fnh = val.parse().unwrap_or(0);
        } else if t == "end_of_record" && !cur_sf.is_empty() {
            total_lf += cur_lf;
            total_lh += cur_lh;
            total_fnf += cur_fnf;
            total_fnh += cur_fnh;
            files.push(LcovFileReport {
                file: cur_sf.clone(),
                lines_found: cur_lf,
                lines_hit: cur_lh,
                line_coverage_pct: pct(cur_lh, cur_lf),
                funcs_found: cur_fnf,
                funcs_hit: cur_fnh,
            });
            cur_sf.clear();
        }
    }

    files.sort_by(|a, b| a.line_coverage_pct.total_cmp(&b.line_coverage_pct));
    let total_files = files.len();
    files.truncate(top_lowest.clamp(1, 200));

    Ok(json!({
        "fileCount": total_files,
        "totalLinesFound": total_lf,
        "totalLinesHit": total_lh,
        "overallLineCoveragePct": pct(total_lh, total_lf),
        "totalFunctionsFound": total_fnf,
        "totalFunctionsHit": total_fnh,
        "overallFunctionCoveragePct": pct(total_fnh, total_fnf),
        "lowestCoverageFiles": files,
    }))
}

fn pct(hit: u64, found: u64) -> f64 {
    if found == 0 {
        return 100.0;
    }
    ((hit as f64 / found as f64) * 10_000.0).round() / 100.0
}

pub fn parse_cargo_test_output(raw: &str) -> Result<Value, String> {
    let mut passed_names = Vec::new();
    let mut failed_names = Vec::new();
    let mut ignored_names = Vec::new();
    let mut compiler_errors = Vec::new();

    let text_re = Regex::new(r"^test\s+(\S+)\s+\.\.\.\s+(ok|FAILED|ignored)")
        .map_err(|e| format!("编译正则失败: {e}"))?;

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('{')
            && let Ok(v) = serde_json::from_str::<Value>(trimmed)
        {
            if v["type"] == "test"
                && let (Some(ev), Some(name)) = (v["event"].as_str(), v["name"].as_str())
            {
                match ev {
                    "ok" => passed_names.push(name.to_string()),
                    "failed" => failed_names.push(name.to_string()),
                    "ignored" => ignored_names.push(name.to_string()),
                    _ => {}
                }
                continue;
            }
            if v["reason"] == "compiler-message"
                && v["message"]["level"].as_str() == Some("error")
                && let Some(rendered) = v["message"]["rendered"].as_str()
            {
                compiler_errors.push(rendered.chars().take(400).collect::<String>());
                continue;
            }
        }
        if let Some(cap) = text_re.captures(trimmed) {
            match &cap[2] {
                "ok" => passed_names.push(cap[1].to_string()),
                "FAILED" => failed_names.push(cap[1].to_string()),
                "ignored" => ignored_names.push(cap[1].to_string()),
                _ => {}
            }
        }
    }

    Ok(json!({
        "passedCount": passed_names.len(),
        "failedCount": failed_names.len(),
        "ignoredCount": ignored_names.len(),
        "compilerErrorCount": compiler_errors.len(),
        "failedTests": failed_names,
        "ignoredTests": ignored_names,
        "compilerErrors": compiler_errors,
    }))
}

pub fn compare_qa_runs(baseline: &Value, candidate: &Value, latency_regress_pct: f64) -> Value {
    let mut alerts = Vec::new();
    let mut summary = json!({});

    if let (Some(b_fail), Some(c_fail)) = (
        baseline
            .get("failedCases")
            .or_else(|| baseline.get("failedCount"))
            .and_then(Value::as_u64),
        candidate
            .get("failedCases")
            .or_else(|| candidate.get("failedCount"))
            .and_then(Value::as_u64),
    ) {
        let delta = c_fail as i64 - b_fail as i64;
        if delta > 0 {
            alerts.push(format!("失败用例数从 {b_fail} 增至 {c_fail}（+{delta}）"));
        }
        summary["failedDelta"] = json!(delta);
    }

    if let (Some(b_cov), Some(c_cov)) = (
        baseline
            .get("overallLineCoveragePct")
            .and_then(Value::as_f64),
        candidate
            .get("overallLineCoveragePct")
            .and_then(Value::as_f64),
    ) {
        let delta = ((c_cov - b_cov) * 100.0).round() / 100.0;
        if delta < -0.5 {
            alerts.push(format!("整体行覆盖率从 {b_cov}% 跌至 {c_cov}%（{delta}%）"));
        }
        summary["coverageDeltaPct"] = json!(delta);
    }

    if let (Some(b_p95), Some(c_p95)) = (
        baseline.pointer("/latencyMs/p95").and_then(Value::as_f64),
        candidate.pointer("/latencyMs/p95").and_then(Value::as_f64),
    ) && b_p95 > 0.0
    {
        let change_pct = ((c_p95 - b_p95) / b_p95 * 1000.0).round() / 10.0;
        if change_pct > latency_regress_pct {
            alerts.push(format!(
                "P95 延迟从 {b_p95}ms 恶化至 {c_p95}ms（+{change_pct}%）"
            ));
        }
        summary["p95LatencyChangePct"] = json!(change_pct);
    }

    json!({
        "regressed": !alerts.is_empty(),
        "alerts": alerts,
        "summary": summary,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_junit_lcov_and_cargo_outputs_and_compares() {
        let junit = r#"
<testsuites>
  <testsuite name="unit">
    <testcase classname="auth" name="ok_login" time="0.12"/>
    <testcase classname="auth" name="bad_token" time="0.45">
      <failure message="expected 401">assertion failed at line 88</failure>
    </testcase>
  </testsuite>
</testsuites>"#;
        let jr = parse_junit_xml_str(junit).expect("junit");
        assert_eq!(jr["totalCases"].as_u64(), Some(2));
        assert_eq!(jr["failedCases"].as_u64(), Some(1));

        let lcov = "SF:src/lib.rs\nLF:100\nLH:80\nFNF:10\nFNH:8\nend_of_record\n";
        let lr = parse_lcov_str(lcov, 10).expect("lcov");
        assert_eq!(lr["overallLineCoveragePct"].as_f64(), Some(80.0));

        let cargo_raw = "test a ... ok\ntest b ... FAILED\n";
        let cr = parse_cargo_test_output(cargo_raw).expect("cargo");
        assert_eq!(cr["passedCount"].as_u64(), Some(1));
        assert_eq!(cr["failedCount"].as_u64(), Some(1));

        let cmp = compare_qa_runs(
            &json!({"latencyMs": {"p95": 100.0}, "failedCases": 0}),
            &json!({"latencyMs": {"p95": 135.0}, "failedCases": 1}),
            15.0,
        );
        assert_eq!(cmp["regressed"].as_bool(), Some(true));
    }
}
