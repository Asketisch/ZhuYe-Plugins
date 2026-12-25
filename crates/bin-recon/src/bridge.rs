//! 外部工具桥接：探测本机已有的反汇编器，并在显式开启后以固定 argv（不经 shell）调用。
//!
//! 目标地址 / 符号名只允许受限字符集，argv 固定拼接、不经 shell；进程带超时，超时即终止；
//! 输出按行数与字节上限截断，任何位置都不 panic。

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{Value, json};

use crate::config::ReconConfig;

/// 桥接的工具种类（决定 argv 模板）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    Radare2,
    Rizin,
    Objdump,
    Gdb,
}

/// 一个可桥接的外部工具。
#[derive(Debug, Clone)]
pub struct Provider {
    pub name: String,
    pub exe: String,
    pub kind: ToolKind,
}

const VERSION_TIMEOUT: u64 = 3;
static TARGET_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.$:@][A-Za-z0-9_.$:@+\-]{0,127}$").unwrap());

/// 默认工具注册表（按优先级）。
pub fn registry() -> Vec<Provider> {
    let exe = |name: &str| {
        if cfg!(windows) {
            format!("{name}.exe")
        } else {
            name.to_string()
        }
    };
    vec![
        Provider {
            name: "radare2".into(),
            exe: exe("r2"),
            kind: ToolKind::Radare2,
        },
        Provider {
            name: "rizin".into(),
            exe: exe("rizin"),
            kind: ToolKind::Rizin,
        },
        Provider {
            name: "llvm-objdump".into(),
            exe: exe("llvm-objdump"),
            kind: ToolKind::Objdump,
        },
        Provider {
            name: "objdump".into(),
            exe: exe("objdump"),
            kind: ToolKind::Objdump,
        },
        Provider {
            name: "gdb".into(),
            exe: exe("gdb"),
            kind: ToolKind::Gdb,
        },
    ]
}

/// 校验反汇编目标（符号名或地址），拒绝可能被当作选项或命令分隔符的输入。
pub fn validate_target(target: &str) -> Result<(), String> {
    if TARGET_RE.is_match(target) {
        Ok(())
    } else {
        Err(format!(
            "反汇编目标 `{target}` 无效：只允许字母、数字与 `_ . $ : @ + -`，且不能以 `-` 开头"
        ))
    }
}

/// 定位可执行文件：带目录的分隔符时按路径判断，否则在 `extra_dirs` 与 PATH 里查找。
fn resolve(exe: &str, extra_dirs: &[PathBuf]) -> Option<PathBuf> {
    let p = Path::new(exe);
    if p.components().count() > 1 {
        return p.is_file().then(|| p.to_path_buf());
    }
    let name = if cfg!(windows) && !exe.to_ascii_lowercase().ends_with(".exe") {
        format!("{exe}.exe")
    } else {
        exe.to_string()
    };
    let mut dirs: Vec<PathBuf> = extra_dirs.to_vec();
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.into_iter()
        .map(|d| d.join(&name))
        .find(|c| c.is_file())
}

/// 解析地址形式的反汇编目标（`0x` 前缀十六进制或纯十进制）。
fn parse_address(target: &str) -> Option<u64> {
    let t = target
        .strip_prefix("0x")
        .or_else(|| target.strip_prefix("0X"))
        .map(|h| (h, 16))
        .unwrap_or((target, 10));
    u64::from_str_radix(t.0, t.1).ok()
}

/// 按工具种类生成固定 argv；地址目标同时给出反汇编区间。
fn argv(kind: ToolKind, path: &Path, target: &str, count: u64, max_bytes: u64) -> Vec<String> {
    let path = path.display().to_string();
    let addr = parse_address(target);
    match kind {
        ToolKind::Objdump => match addr {
            Some(start) => {
                let stop = start.saturating_add(max_bytes.max(1));
                vec![
                    "-d".into(),
                    format!("--start-address=0x{start:x}"),
                    format!("--stop-address=0x{stop:x}"),
                    path,
                ]
            }
            None => vec!["-d".into(), format!("--disassemble={target}"), path],
        },
        ToolKind::Radare2 | ToolKind::Rizin => vec![
            "-q".into(),
            "-e".into(),
            "scr.color=0".into(),
            "-c".into(),
            format!("pd {} @ {target}", count.max(1)),
            path,
        ],
        ToolKind::Gdb => {
            let range = match addr {
                Some(start) => format!(
                    "0x{start:x}, 0x{:x}",
                    start.saturating_add(max_bytes.max(1))
                ),
                None => target.to_string(),
            };
            vec![
                "-batch".into(),
                "-nx".into(),
                "-ex".into(),
                format!("disassemble {range}"),
                path,
            ]
        }
    }
}

struct RunOut {
    ok: bool,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

/// 运行子进程直到退出或超时；stdout / stderr 由线程并发读出，避免管道阻塞。
fn run(mut cmd: Command, timeout_secs: u64) -> Result<RunOut, String> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("无法启动外部工具: {e}"))?;
    const MAX_DRAIN_BYTES: usize = 1024 * 1024;
    fn drain(mut pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => {
                        // 持续排空至 EOF 避免子进程阻塞在管道写端，但限制内存保留量。
                        if buf.len() < MAX_DRAIN_BYTES {
                            let take = n.min(MAX_DRAIN_BYTES - buf.len());
                            buf.extend_from_slice(&chunk[..take]);
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }
            buf
        })
    }
    let idle = || std::thread::spawn(Vec::new);
    let t_out = child.stdout.take().map_or_else(idle, drain);
    let t_err = child.stderr.take().map_or_else(idle, drain);
    let deadline = Instant::now() + Duration::from_secs(timeout_secs.max(1));
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                // 不等待排空线程：被终止的工具可能留下仍持有管道的孙进程，等到管道关闭就不是超时了。
                // 线程在管道全部关闭后自行结束，不影响后续调用。
                drop((t_out, t_err));
                return Err(format!(
                    "外部工具超过 {timeout_secs} 秒未结束，已终止（超时）"
                ));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                drop((t_out, t_err));
                return Err(format!("等待外部工具失败: {e}"));
            }
        }
    };
    let (stdout, stderr) = (
        t_out.join().unwrap_or_default(),
        t_err.join().unwrap_or_default(),
    );
    Ok(RunOut {
        ok: status.success(),
        stdout,
        stderr,
    })
}

/// 取 `--version` 输出的首个非空行作为版本号。
fn probe_version(exe: &Path) -> Option<String> {
    let mut cmd = Command::new(exe);
    cmd.arg("--version");
    let out = run(cmd, VERSION_TIMEOUT).ok()?;
    let pick = |b: &[u8]| {
        String::from_utf8_lossy(b)
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(str::to_string)
    };
    pick(&out.stdout).or_else(|| pick(&out.stderr))
}

/// 探测工具是否可用；`extra_dirs` 追加到 PATH 之外再查找。
pub fn providers_with(
    registry: &[Provider],
    extra_dirs: &[PathBuf],
    cfg: &ReconConfig,
) -> Result<Vec<Value>, String> {
    Ok(registry
        .iter()
        .map(|p| {
            let found = resolve(&p.exe, extra_dirs);
            json!({
                "name": p.name,
                "kind": format!("{:?}", p.kind),
                "exe": found.as_ref().map(|p| p.display().to_string()),
                "found": found.is_some(),
                "enabled": cfg.allow_external_tools,
                "version": found.as_ref().and_then(|exe| probe_version(exe)),
            })
        })
        .collect())
}

/// 形如反汇编指令的行：`1000:  push rbp` / `0x1000 1 push` / `0x1000 <+0>: push`。
static INSN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*(?:0x)?[0-9a-fA-F]{2,}\s*(?:<[^>]*>)?:\s*\S").unwrap());
/// 最多保留的开头说明行（objdump 的文件头、节标题等）。
const MAX_HEADER_LINES: usize = 20;
/// 反汇编输出的总字节上限（`max_bytes` 只决定地址窗口，不限制输出体积）。
const MAX_OUTPUT_BYTES: usize = 16 * 1024;

/// 输出截断：保留开头的说明行（最多 20 行）与随后最多 `count` 行指令，且总字节数不超过 16 KiB。
fn trim_output(text: &str, count: u64) -> String {
    let mut lines: Vec<&str> = Vec::new();
    let mut header = 0usize;
    let mut insns = 0u64;
    for line in text.lines() {
        let is_insn = INSN_RE.is_match(line);
        if is_insn {
            insns += 1;
            if insns > count.min(500) {
                break;
            }
        } else if insns == 0 {
            header += 1;
            if header > MAX_HEADER_LINES {
                break;
            }
        }
        lines.push(line);
    }
    let mut out = String::new();
    for line in lines {
        if out.len() + line.len() + 1 > MAX_OUTPUT_BYTES {
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.trim_end_matches('\n').to_string()
}

/// 调用首个可用工具反汇编；超时杀进程，输出按指令行数截断。`max_bytes` 是地址窗口大小。
#[allow(clippy::too_many_arguments)]
pub fn disasm_with(
    registry: &[Provider],
    extra_dirs: &[PathBuf],
    extra_env: &[(String, String)],
    cfg: &ReconConfig,
    path: &Path,
    target: &str,
    count: u64,
    max_bytes: u64,
) -> Result<String, String> {
    if !cfg.allow_external_tools {
        return Err(
            "外部工具桥接未开启：在插件配置里把 allow_external_tools 设为 true 后才能调用 radare2 / objdump 等工具"
                .into(),
        );
    }
    validate_target(target)?;
    // 阻断以 `-` 开头的文件路径被 objdump/r2/gdb 等工具当作命令行选项解析。
    if path.as_os_str().to_string_lossy().starts_with('-') {
        return Err(format!(
            "无效的目标文件路径（不能以 `-` 开头）：{}",
            path.display()
        ));
    }
    let mut tried: Vec<String> = Vec::new();
    for p in registry {
        let Some(exe) = resolve(&p.exe, extra_dirs) else {
            continue;
        };
        let mut cmd = Command::new(&exe);
        cmd.args(argv(p.kind, path, target, count, max_bytes));
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        let label = p.name.clone();
        match run(cmd, cfg.external_timeout_secs) {
            Ok(out) if out.ok => {
                return Ok(trim_output(&String::from_utf8_lossy(&out.stdout), count));
            }
            Ok(out) => {
                return Err(format!(
                    "{label} 退出码异常: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                ));
            }
            Err(e) if e.contains("超时") => return Err(format!("{label}: {e}")),
            Err(e) => tried.push(format!("{label}: {e}")),
        }
    }
    if tried.is_empty() {
        Err("未找到可用的反汇编工具（已查找 radare2 / rizin / llvm-objdump / objdump / gdb）；请安装后加入 PATH".into())
    } else {
        Err(format!("外部工具均无法启动: {}", tried.join("; ")))
    }
}

/// 使用默认注册表反汇编。
pub fn disasm(
    cfg: &ReconConfig,
    path: &Path,
    target: &str,
    count: u64,
    max_bytes: u64,
) -> Result<String, String> {
    disasm_with(&registry(), &[], &[], cfg, path, target, count, max_bytes)
}

/// 使用默认注册表探测工具。
pub fn providers(cfg: &ReconConfig) -> Result<Vec<Value>, String> {
    providers_with(&registry(), &[], cfg)
}
