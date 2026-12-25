//! 跨平台系统健康检查、本地 TCP 端口与监听进程映射、Docker 与 K8s 安全诊断。

use std::io::Read;
use std::net::{SocketAddr, TcpStream};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::config::InfraConfig;

const CMD_TIMEOUT_SECS: u64 = 15;
const MAX_CMD_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

fn drain_pipe_bounded(pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut pipe = pipe;
        let mut kept = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    if kept.len() < MAX_CMD_OUTPUT_BYTES {
                        let take = n.min(MAX_CMD_OUTPUT_BYTES - kept.len());
                        kept.extend_from_slice(&chunk[..take]);
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        kept
    })
}

fn run_cmd_bounded(prog: &str, args: &[&str]) -> Result<String, String> {
    let mut cmd = Command::new(prog);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("无法执行 `{prog}`: {e}"))?;
    let idle = || std::thread::spawn(Vec::new);
    let t_out = child.stdout.take().map_or_else(idle, drain_pipe_bounded);
    let t_err = child.stderr.take().map_or_else(idle, drain_pipe_bounded);
    let deadline = Instant::now() + Duration::from_secs(CMD_TIMEOUT_SECS);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                // 修复原因/依据：超时后不得 join 排空线程，避免继承了管道的孙进程阻塞返回。
                drop((t_out, t_err));
                return Err(format!(
                    "`{prog} {}` 超过 {CMD_TIMEOUT_SECS} 秒未结束，已终止",
                    args.join(" ")
                ));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                drop((t_out, t_err));
                return Err(format!("等待 `{prog}` 失败: {e}"));
            }
        }
    };
    let out_bytes = t_out.join().unwrap_or_default();
    let err_bytes = t_err.join().unwrap_or_default();
    let stdout = String::from_utf8_lossy(&out_bytes).into_owned();
    let stderr = String::from_utf8_lossy(&err_bytes).into_owned();
    if status.success() {
        Ok(stdout)
    } else {
        Err(format!(
            "`{prog} {}` 退出 {status}: {}",
            args.join(" "),
            stderr.trim()
        ))
    }
}

/// 校验 Docker / K8s 标识符参数，禁止空串、`-` 开头及控制/空白/注入字符。
fn validate_cli_ident<'a>(raw: &'a str, label: &str) -> Result<&'a str, String> {
    if raw.is_empty() {
        return Err(format!("{label} 不能为空"));
    }
    if raw.starts_with('-') {
        return Err(format!("安全限制：{label} `{raw}` 不得以 `-` 开头"));
    }
    if !raw.chars().all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | ':' | '/' | '@' | '+' | '-' | '=')
    }) {
        return Err(format!("安全限制：{label} `{raw}` 包含非法字符"));
    }
    Ok(raw)
}

fn tool_version(prog: &str, flag: &str) -> Option<String> {
    run_cmd_bounded(prog, &[flag])
        .ok()
        .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
}

/// 采集跨平台系统概览与本地常用开发运维工具链探测。
pub fn system_health_snapshot() -> Value {
    let cpu_cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);

    let os_detail = if cfg!(target_os = "macos") {
        run_cmd_bounded("sw_vers", &[])
            .unwrap_or_default()
            .lines()
            .collect::<Vec<_>>()
            .join(" | ")
    } else if cfg!(target_os = "linux") {
        std::fs::read_to_string("/proc/loadavg")
            .ok()
            .map(|s| format!("loadavg: {}", s.trim()))
            .unwrap_or_default()
    } else {
        std::env::consts::OS.to_string()
    };

    let disk_summary = if cfg!(windows) {
        run_cmd_bounded("wmic", &["logicaldisk", "get", "caption,freespace,size"]).ok()
    } else {
        run_cmd_bounded("df", &["-h", "."]).ok()
    };

    let memory_summary = if cfg!(target_os = "macos") {
        run_cmd_bounded("vm_stat", &[])
            .ok()
            .map(|s| s.lines().take(8).collect::<Vec<_>>().join("\n"))
    } else if cfg!(target_os = "linux") {
        std::fs::read_to_string("/proc/meminfo")
            .ok()
            .map(|s| s.lines().take(5).collect::<Vec<_>>().join("\n"))
    } else {
        None
    };

    json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "cpuCores": cpu_cores,
        "osDetail": os_detail,
        "memorySummary": memory_summary,
        "diskSummary": disk_summary,
        "toolchains": {
            "git": tool_version("git", "--version"),
            "cargo": tool_version("cargo", "--version"),
            "rustc": tool_version("rustc", "--version"),
            "docker": tool_version("docker", "--version"),
            "kubectl": tool_version("kubectl", "version"),
            "node": tool_version("node", "--version"),
            "python3": tool_version("python3", "--version"),
            "gh": tool_version("gh", "--version"),
        }
    })
}

const MAX_PROBE_PORTS: usize = 64;

/// 探测指定 TCP 端口连通性与耗时，或枚举当前本机正在监听的 TCP 端口及对应进程（单次上限 64 个端口）。
pub fn probe_ports(host: Option<&str>, ports: &[u16], list_listening: bool) -> Value {
    let mut tcp_checks = Vec::new();
    let target_host = host.unwrap_or("127.0.0.1");
    let capped_ports = &ports[..ports.len().min(MAX_PROBE_PORTS)];
    for &port in capped_ports {
        let addr_str = format!("{target_host}:{port}");
        let start = Instant::now();
        let status = match addr_str.parse::<SocketAddr>() {
            Ok(sa) => TcpStream::connect_timeout(&sa, Duration::from_millis(1200)),
            Err(_) => {
                use std::net::ToSocketAddrs;
                match addr_str.to_socket_addrs().ok().and_then(|mut it| it.next()) {
                    Some(sa) => TcpStream::connect_timeout(&sa, Duration::from_millis(1200)),
                    None => Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "无法解析主机地址",
                    )),
                }
            }
        };
        let elapsed_ms = start.elapsed().as_millis() as u64;
        tcp_checks.push(json!({
            "host": target_host,
            "port": port,
            "open": status.is_ok(),
            "latencyMs": elapsed_ms,
            "error": status.err().map(|e| e.to_string()),
        }));
    }

    let listening = if list_listening {
        if cfg!(target_os = "macos") {
            run_cmd_bounded("lsof", &["-nP", "-iTCP", "-sTCP:LISTEN"])
                .or_else(|e| Ok::<String, String>(format!("unavailable: {e}")))
                .unwrap_or_default()
        } else if cfg!(target_os = "linux") {
            run_cmd_bounded("ss", &["-tulpn"])
                .or_else(|_| run_cmd_bounded("lsof", &["-nP", "-iTCP", "-sTCP:LISTEN"]))
                .unwrap_or_default()
        } else {
            run_cmd_bounded("netstat", &["-ano"])
                .unwrap_or_default()
                .lines()
                .filter(|l| l.contains("LISTENING"))
                .take(100)
                .collect::<Vec<_>>()
                .join("\n")
        }
    } else {
        String::new()
    };

    json!({
        "tcpChecks": tcp_checks,
        "listeningSockets": listening.lines().take(120).collect::<Vec<_>>(),
    })
}

/// 只读查看 Docker 容器、Compose 服务或容器日志。
pub fn inspect_docker(action: &str, target: Option<&str>, tail: usize) -> Result<Value, String> {
    match action {
        "ps" => {
            let out = run_cmd_bounded(
                "docker",
                &[
                    "ps",
                    "-a",
                    "--format",
                    "{{.ID}}\t{{.Names}}\t{{.Image}}\t{{.Status}}\t{{.Ports}}",
                ],
            )?;
            let rows: Vec<Value> = out
                .lines()
                .filter_map(|l| {
                    let parts: Vec<&str> = l.split('\t').collect();
                    (parts.len() >= 4).then(|| {
                        json!({
                            "id": parts[0],
                            "name": parts[1],
                            "image": parts[2],
                            "status": parts[3],
                            "ports": parts.get(4).copied().unwrap_or(""),
                        })
                    })
                })
                .collect();
            Ok(json!({ "containers": rows }))
        }
        "compose_ps" => {
            let out = run_cmd_bounded("docker", &["compose", "ps", "--format", "json"])?;
            Ok(json!({ "compose": out }))
        }
        "logs" => {
            let c = validate_cli_ident(
                target.ok_or_else(|| "logs 操作需要 target（容器名或 ID）".to_string())?,
                "Docker 容器 target",
            )?;
            let tail_str = tail.to_string();
            let out = run_cmd_bounded("docker", &["logs", "--tail", &tail_str, "--", c])?;
            Ok(json!({ "container": c, "tail": tail, "logs": out }))
        }
        "inspect" => {
            let c = validate_cli_ident(
                target.ok_or_else(|| "inspect 操作需要 target".to_string())?,
                "Docker 容器 target",
            )?;
            let out = run_cmd_bounded("docker", &["inspect", "--", c])?;
            let mut val: Value = match serde_json::from_str(&out) {
                Ok(v) => v,
                Err(_) => Value::String(out),
            };
            // 遮蔽容器 Env 环境变量的值，仅保留键名防止秘钥进上下文。
            if let Some(arr) = val.as_array_mut() {
                for item in arr {
                    if let Some(env_arr) = item
                        .pointer_mut("/Config/Env")
                        .and_then(Value::as_array_mut)
                    {
                        for e in env_arr {
                            if let Some(s) = e.as_str()
                                && let Some((k, _)) = s.split_once('=')
                            {
                                *e = Value::String(format!("{k}=***"));
                            }
                        }
                    }
                }
            }
            Ok(val)
        }
        other => Err(format!(
            "未知 Docker 只读 action `{other}`（支持 ps / compose_ps / logs / inspect）"
        )),
    }
}

/// 受门控的 Docker 容器启停动作。
pub fn run_docker_action(
    action: &str,
    target: Option<&str>,
    cfg: &InfraConfig,
) -> Result<Value, String> {
    if !cfg.allow_container_mutations {
        return Err(
            "infra_docker_action 当前被禁止（allow_container_mutations = false）。请在插件配置中开启后使用。"
                .to_string(),
        );
    }
    let out = match action {
        "start" | "stop" | "restart" => {
            let c = validate_cli_ident(
                target.ok_or_else(|| format!("{action} 需要指定容器 target"))?,
                "Docker 容器 target",
            )?;
            run_cmd_bounded("docker", &[action, "--", c])?
        }
        "compose_up" => run_cmd_bounded("docker", &["compose", "up", "-d"])?,
        "compose_down" => run_cmd_bounded("docker", &["compose", "down"])?,
        other => {
            return Err(format!(
                "不支持的 Docker 动作 `{other}`（支持 start / stop / restart / compose_up / compose_down）"
            ));
        }
    };
    Ok(json!({ "action": action, "output": out.trim() }))
}

/// 只读探测 Kubernetes 状态（支持 allowed_k8s_contexts 上下文安全围栏）。
pub fn inspect_k8s(
    action: &str,
    namespace: Option<&str>,
    target: Option<&str>,
    context: Option<&str>,
    cfg: &InfraConfig,
) -> Result<Value, String> {
    let context = context
        .map(|c| validate_cli_ident(c, "K8s context"))
        .transpose()?;
    let namespace = namespace
        .map(|n| validate_cli_ident(n, "K8s namespace"))
        .transpose()?;

    let allowed = cfg.allowed_contexts();
    if !allowed.is_empty() {
        let effective_ctx = match context {
            Some(c) => c.to_string(),
            None => run_cmd_bounded("kubectl", &["config", "current-context"])
                .unwrap_or_default()
                .trim()
                .to_string(),
        };
        if !allowed.iter().any(|a| a == &effective_ctx) {
            return Err(format!(
                "安全围栏拒绝访问未列入白名单的 K8s 上下文 `{effective_ctx}`（allowed_k8s_contexts={allowed:?}）"
            ));
        }
    }

    let mut args: Vec<String> = Vec::new();
    if let Some(ctx) = context {
        args.push("--context".into());
        args.push(ctx.into());
    }
    if let Some(ns) = namespace {
        args.push("-n".into());
        args.push(ns.into());
    }
    match action {
        "contexts" => args = vec!["config".into(), "get-contexts".into()],
        "pods" => args.extend(["get".into(), "pods".into(), "-o".into(), "wide".into()]),
        "events" => args.extend([
            "get".into(),
            "events".into(),
            "--sort-by=.lastTimestamp".into(),
        ]),
        "logs" => {
            let pod = validate_cli_ident(
                target.ok_or_else(|| "logs 需要 target (pod 名)".to_string())?,
                "K8s pod target",
            )?;
            args.extend([
                "logs".into(),
                "--tail".into(),
                cfg.default_log_tail.to_string(),
                "--".into(),
                pod.into(),
            ]);
        }
        "describe" => {
            let res = validate_cli_ident(
                target.ok_or_else(|| "describe 需要 target (如 pod/xxx)".to_string())?,
                "K8s describe target",
            )?;
            args.extend(["describe".into(), "--".into(), res.into()]);
        }
        other => {
            return Err(format!(
                "不支持的 K8s 查询 `{other}`（支持 contexts / pods / events / logs / describe）"
            ));
        }
    }
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let out = run_cmd_bounded("kubectl", &arg_refs)?;
    Ok(json!({ "action": action, "output": out }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_ident_validation_blocks_flags_and_control_chars() {
        assert_eq!(
            validate_cli_ident("web-1_prod.2", "c").unwrap(),
            "web-1_prod.2"
        );
        assert_eq!(validate_cli_ident("pod/my-pod", "p").unwrap(), "pod/my-pod");
        assert!(validate_cli_ident("-f", "c").is_err());
        assert!(validate_cli_ident("--all-namespaces", "ns").is_err());
        assert!(validate_cli_ident("foo\0bar", "c").is_err());
        assert!(validate_cli_ident("foo bar", "c").is_err());
        assert!(validate_cli_ident("", "c").is_err());
    }
}
