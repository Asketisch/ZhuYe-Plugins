//! `zhuye_infra_ops` —— 系统健康、端口进程映射、流式日志聚类分析与 Docker/K8s 诊断 MCP 服务。

pub mod config;
pub mod log_analyzer;
pub mod probes;

use serde_json::{Value, json};
use zhuye_plugin_mcp::{
    mutating_tool, opt_bool, opt_str, opt_u64, readonly_tool, req_str, resolve_path,
    tool_json_result,
};

use crate::config::InfraConfig;
use crate::log_analyzer::analyze_log_file;
use crate::probes::{
    inspect_docker, inspect_k8s, probe_ports, run_docker_action, system_health_snapshot,
};

/// 暴露全部 `infra_*` MCP 工具清单。
pub fn tools_json() -> Value {
    json!({
        "tools": [
            readonly_tool(
                "infra_system_health",
                "采集跨平台系统健康概览（OS、CPU 核数、内存、磁盘、负载与 git/cargo/docker/kubectl/node/python/gh 工具链状态）。",
                json!({ "type": "object", "properties": {} }),
            ),
            readonly_tool(
                "infra_port_probe",
                "探测指定 TCP 端口连通性与延迟，并列出本机所有监听端口及占用进程/PID（lsof / ss / netstat）。",
                json!({
                    "type": "object",
                    "properties": {
                        "host": { "type": "string", "default": "127.0.0.1" },
                        "ports": { "type": "array", "items": { "type": "integer", "minimum": 1, "maximum": 65535 } },
                        "list_listening": { "type": "boolean", "default": true }
                    }
                }),
            ),
            readonly_tool(
                "infra_log_analyze",
                "流式分析超大日志或 .gz 归档文件：统计 ERROR/WARN/INFO 分布、按正则/级别筛选，并将报错自动聚合成规范化高频错误指纹 Top 榜。",
                json!({
                    "type": "object",
                    "properties": {
                        "file_path": { "type": "string" },
                        "regex": { "type": "string", "description": "可选正则过滤" },
                        "level": { "type": "string", "enum": ["ERROR", "WARN", "INFO"] },
                        "top_patterns": { "type": "integer", "minimum": 1, "maximum": 100, "default": 15 },
                        "max_lines": { "type": "integer", "minimum": 100, "maximum": 2000000, "default": 500000 }
                    },
                    "required": ["file_path"]
                }),
            ),
            readonly_tool(
                "infra_docker_inspect",
                "只读检查本地 Docker 容器列表（ps）、Compose 状态（compose_ps）、容器日志（logs）与 Env 脱敏详情（inspect）。",
                json!({
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["ps", "compose_ps", "logs", "inspect"] },
                        "target": { "type": "string" },
                        "tail": { "type": "integer", "minimum": 1, "maximum": 5000 }
                    },
                    "required": ["action"]
                }),
            ),
            mutating_tool(
                "infra_docker_action",
                "执行 Docker 容器或 Compose 启停（start / stop / restart / compose_up / compose_down）；受 allow_container_mutations 门控。",
                json!({
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["start", "stop", "restart", "compose_up", "compose_down"] },
                        "target": { "type": "string" }
                    },
                    "required": ["action"]
                }),
                true,
            ),
            readonly_tool(
                "infra_k8s_inspect",
                "只读诊断 Kubernetes（contexts / pods / events / logs / describe），受 allowed_k8s_contexts 白名单保护。",
                json!({
                    "type": "object",
                    "properties": {
                        "action": { "type": "string", "enum": ["contexts", "pods", "events", "logs", "describe"] },
                        "namespace": { "type": "string" },
                        "target": { "type": "string" },
                        "context": { "type": "string" }
                    },
                    "required": ["action"]
                }),
            ),
        ]
    })
}

/// 分派 `infra_*` 工具调用。
pub fn dispatch_tool(name: &str, args: &Value, cfg: &InfraConfig) -> Value {
    match name {
        "infra_system_health" => zhuye_plugin_mcp::ok_json(&system_health_snapshot()),
        "infra_port_probe" => {
            let host = opt_str(args, "host");
            let ports: Vec<u16> = args
                .get("ports")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_u64)
                        .filter(|&p| (1..=65535).contains(&p))
                        .map(|p| p as u16)
                        .collect()
                })
                .unwrap_or_default();
            let list_listening = opt_bool(args, "list_listening", true);
            zhuye_plugin_mcp::ok_json(&probe_ports(host, &ports, list_listening))
        }
        "infra_log_analyze" => tool_json_result(handle_log_analyze(args, cfg)),
        "infra_docker_inspect" => {
            let res = req_str(args, "action").and_then(|act| {
                let tail =
                    opt_u64(args, "tail", cfg.default_log_tail as u64).clamp(1, 5000) as usize;
                inspect_docker(act, opt_str(args, "target"), tail)
            });
            tool_json_result(res)
        }
        "infra_docker_action" => {
            let res = req_str(args, "action")
                .and_then(|act| run_docker_action(act, opt_str(args, "target"), cfg));
            tool_json_result(res)
        }
        "infra_k8s_inspect" => {
            let res = req_str(args, "action").and_then(|act| {
                inspect_k8s(
                    act,
                    opt_str(args, "namespace"),
                    opt_str(args, "target"),
                    opt_str(args, "context"),
                    cfg,
                )
            });
            tool_json_result(res)
        }
        other => zhuye_plugin_mcp::err_text(format!("unknown tool: {other}")),
    }
}

fn handle_log_analyze(args: &Value, cfg: &InfraConfig) -> Result<Value, String> {
    let path = resolve_path(req_str(args, "file_path")?, false)?;
    let top = opt_u64(args, "top_patterns", 15).clamp(1, 100) as usize;
    let max_lines = opt_u64(args, "max_lines", 500_000).clamp(100, 2_000_000) as usize;
    analyze_log_file(
        &path,
        opt_str(args, "regex"),
        opt_str(args, "level"),
        top,
        max_lines,
        cfg.max_log_scan_mb,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::Write;
    use std::net::TcpListener;
    use tempfile::TempDir;

    #[test]
    fn log_analyzer_clusters_errors_and_reads_gzip() {
        let dir = TempDir::new().unwrap();
        let gz_path = dir.path().join("app.log.gz");
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        writeln!(
            enc,
            "2026-12-18T10:00:00Z ERROR failed req 550e8400-e29b-41d4-a716-446655440000 from 10.0.0.1:8080\n\
             2026-12-18T10:00:01Z ERROR failed req 123e4567-e89b-12d3-a456-426614174000 from 10.0.0.2:9090\n\
             2026-12-18T10:00:02Z INFO health ok"
        )
        .unwrap();
        std::fs::write(&gz_path, enc.finish().unwrap()).unwrap();

        let cfg = InfraConfig::default();
        let res = dispatch_tool(
            "infra_log_analyze",
            &json!({ "file_path": gz_path.to_str().unwrap() }),
            &cfg,
        );
        assert_eq!(res["isError"], json!(false));
        let v: Value = serde_json::from_str(res["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(v["gzip"], json!(true));
        assert_eq!(v["severityCounts"]["error"], json!(2));
        assert_eq!(v["topPatterns"][0]["count"], json!(2));
    }

    #[test]
    fn port_probe_and_docker_mutation_gate_work() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let cfg = InfraConfig::default();
        let probed = dispatch_tool(
            "infra_port_probe",
            &json!({ "host": "127.0.0.1", "ports": [port], "list_listening": false }),
            &cfg,
        );
        assert_eq!(probed["isError"], json!(false));
        let v: Value =
            serde_json::from_str(probed["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(v["tcpChecks"][0]["open"], json!(true));

        let blocked = dispatch_tool(
            "infra_docker_action",
            &json!({ "action": "restart", "target": "web" }),
            &cfg,
        );
        assert_eq!(blocked["isError"], json!(true));
    }
}
