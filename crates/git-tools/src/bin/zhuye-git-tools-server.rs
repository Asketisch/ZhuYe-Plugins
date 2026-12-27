//! `zhuye-git-tools-server` — git 工作流的 MCP stdio server(WP17,复用
//! `git` 的能力族;同范式:手写 JSON-RPC 2.0 over
//! stdio,stdout 只走协议,日志走 stderr)。
//!
//! 协议派发逻辑在 lib(可单测);本文件只做 stdio I/O。

use std::io::{self, Write};

use serde_json::{Value, json};
use zhuye_git::runner::local_runner;
use zhuye_git_tools::handle_request;
use zhuye_plugin_mcp::{LineRead, MAX_STDIO_LINE_BYTES, read_bounded_line};

fn main() {
    let runner = local_runner();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("tokio runtime");
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let mut stdout = io::stdout();
    loop {
        let line = match read_bounded_line(&mut reader, MAX_STDIO_LINE_BYTES) {
            Ok(LineRead::Line(l)) => l,
            Ok(LineRead::TooLong) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {"code": -32600, "message": "request line too large"},
                });
                if writeln!(stdout, "{err}").is_err() || stdout.flush().is_err() {
                    break;
                }
                continue;
            }
            Ok(LineRead::InvalidUtf8) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": {"code": -32700, "message": "invalid utf-8"},
                });
                if writeln!(stdout, "{err}").is_err() || stdout.flush().is_err() {
                    break;
                }
                continue;
            }
            Ok(LineRead::Eof) | Err(_) => break,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
            let err = json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": {"code": -32700, "message": "parse error"},
            });
            writeln!(stdout, "{err}").ok();
            stdout.flush().ok();
            continue;
        };
        let Some(id) = msg.get("id").cloned() else {
            continue;
        };
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let result = runtime.block_on(handle_request(method, &params, runner.as_ref()));
        let resp = json!({"jsonrpc": "2.0", "id": id, "result": result});
        writeln!(stdout, "{resp}").ok();
        stdout.flush().ok();
    }
}
