//! `zhuye_qa_bench` —— 并发 HTTP 压测、JUnit/LCOV/Cargo Test 报告解析与回归对比 MCP 服务。

pub mod config;
pub mod http_bench;
pub mod parsers;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    mutating_tool, opt_str, opt_u64, readonly_tool, req_str, resolve_path, tool_json_result,
};

use crate::config::QaConfig;
use crate::http_bench::{HttpBenchRequest, run_http_benchmark};
use crate::parsers::{
    compare_qa_runs, parse_cargo_test_output, parse_junit_xml_file, parse_lcov_file,
};

/// 暴露全部 `qa_*` MCP 工具清单。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            mutating_tool(
                "qa_http_bench",
                "对指定 HTTP(S) 接口执行可控并发基准压测，输出 RPS、状态码分布与 p50/p90/p95/p99 延迟（默认拦截内网防 SSRF）。",
                json!({
                    "type": "object",
                    "properties": {
                        "url": { "type": "string" },
                        "method": { "type": "string", "default": "GET" },
                        "headers": { "type": "object" },
                        "body": { "type": "string" },
                        "total_requests": { "type": "integer", "minimum": 1, "maximum": 5000, "default": 50 },
                        "concurrency": { "type": "integer", "minimum": 1, "maximum": 128, "default": 8 }
                    },
                    "required": ["url"]
                }),
                false,
            ),
            readonly_tool(
                "qa_parse_junit",
                "解析 JUnit XML 测试报告，提取通过/失败/跳过计数、最慢测试用例 Top 15 与失败堆栈。",
                json!({
                    "type": "object",
                    "properties": {
                        "xml_path": { "type": "string" }
                    },
                    "required": ["xml_path"]
                }),
            ),
            readonly_tool(
                "qa_parse_lcov",
                "解析 LCOV (`lcov.info`) 覆盖率报告，汇总总体行/函数覆盖率与最低覆盖率热点文件。",
                json!({
                    "type": "object",
                    "properties": {
                        "lcov_path": { "type": "string" },
                        "top_lowest": { "type": "integer", "minimum": 1, "maximum": 200, "default": 25 }
                    },
                    "required": ["lcov_path"]
                }),
            ),
            readonly_tool(
                "qa_parse_cargo_test",
                "解析 `cargo test --message-format=json` 或标准文本日志，提取失败用例名与编译错误摘要。",
                json!({
                    "type": "object",
                    "properties": {
                        "log_path": { "type": "string", "description": "日志文件或原始文本二选一" },
                        "raw_text": { "type": "string" }
                    }
                }),
            ),
            readonly_tool(
                "qa_compare_runs",
                "对比基线与候选的 QA JSON 报告（压测 P95 延迟 / JUnit 失败数 / LCOV 覆盖率），给出回归判定。",
                json!({
                    "type": "object",
                    "properties": {
                        "baseline": { "type": "object" },
                        "candidate": { "type": "object" },
                        "latency_regress_pct": { "type": "number", "default": 15.0 }
                    },
                    "required": ["baseline", "candidate"]
                }),
            ),
        ]
    })
}

/// 异步分派 `qa_*` 工具调用。
pub async fn dispatch_tool(name: String, args: Value, cfg: QaConfig) -> Value {
    let res = match name.as_str() {
        "qa_http_bench" => handle_http_bench(&args, &cfg).await,
        "qa_parse_junit" => handle_parse_junit(&args),
        "qa_parse_lcov" => handle_parse_lcov(&args),
        "qa_parse_cargo_test" => handle_parse_cargo(&args),
        "qa_compare_runs" => handle_compare(&args),
        other => Err(format!("未知工具: {other}")),
    };
    tool_json_result(res)
}

async fn handle_http_bench(args: &Value, cfg: &QaConfig) -> Result<Value, String> {
    let url = req_str(args, "url")?.to_string();
    let method = opt_str(args, "method").unwrap_or("GET").to_string();
    let total_requests = opt_u64(args, "total_requests", 50) as usize;
    let concurrency = opt_u64(args, "concurrency", 8) as usize;
    let body = opt_str(args, "body").map(str::to_string);
    let mut headers = Vec::new();
    if let Some(obj) = args.get("headers").and_then(Value::as_object) {
        for (k, v) in obj {
            if let Some(vs) = v.as_str() {
                headers.push((k.clone(), vs.to_string()));
            }
        }
    }
    run_http_benchmark(
        HttpBenchRequest {
            url,
            method,
            headers,
            body,
            total_requests,
            concurrency,
        },
        cfg,
    )
    .await
}

fn handle_parse_junit(args: &Value) -> Result<Value, String> {
    let p = resolve_path(req_str(args, "xml_path")?, false)?;
    parse_junit_xml_file(&p)
}

fn handle_parse_lcov(args: &Value) -> Result<Value, String> {
    let p = resolve_path(req_str(args, "lcov_path")?, false)?;
    let top_lowest = opt_u64(args, "top_lowest", 25) as usize;
    parse_lcov_file(&p, top_lowest)
}

fn handle_parse_cargo(args: &Value) -> Result<Value, String> {
    if let Some(raw) = opt_str(args, "raw_text") {
        return parse_cargo_test_output(raw);
    }
    let path_str = req_str(args, "log_path")?;
    let p = resolve_path(path_str, false)?;
    let raw = std::fs::read_to_string(&p).map_err(|e| format!("读取测试日志失败: {e}"))?;
    parse_cargo_test_output(&raw)
}

fn handle_compare(args: &Value) -> Result<Value, String> {
    let base = args
        .get("baseline")
        .ok_or_else(|| "缺少 baseline 对象".to_string())?;
    let cand = args
        .get("candidate")
        .ok_or_else(|| "缺少 candidate 对象".to_string())?;
    let thresh = args
        .get("latency_regress_pct")
        .and_then(Value::as_f64)
        .unwrap_or(15.0);
    Ok(compare_qa_runs(base, cand, thresh))
}
