//! 外部 linter / formatter 桥接：只调用项目已装的工具（`node_modules/.bin` 或 PATH），共享时间预算。
//!
//! 固定 argv、不经 shell、带超时与输出上限；任何工具缺失、超时或异常都只降级为「跳过」或一条诊断，不影响宿主的写操作。

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};

use crate::builtin::Diagnostic;
use crate::config::LensConfig;

/// 单个工具 stdout / stderr 的保留上限。
const OUTPUT_CAP: usize = 64 * 1024;
/// 诊断正文的最大字符数。
const MESSAGE_CAP: usize = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    Lint,
    Format,
}

impl Category {
    /// 自动修复时只允许格式化器写回；linter 的 `--fix` 会改动语义，一律不跑。
    pub fn fix_writes_files(self) -> bool {
        matches!(self, Category::Format)
    }

    fn label(self) -> &'static str {
        match self {
            Category::Lint => "lint",
            Category::Format => "format",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolId {
    Prettier,
    Biome,
    Eslint,
    Ruff,
    RuffFormat,
    Shellcheck,
    Actionlint,
    Taplo,
    Rustfmt,
    Tsc,
    Cargo,
}

/// `lens_tools` 展示的全部工具（`ruff-format` 复用 ruff 可执行文件，不单列）。
pub const ALL_TOOLS: [ToolId; 10] = [
    ToolId::Prettier,
    ToolId::Biome,
    ToolId::Eslint,
    ToolId::Ruff,
    ToolId::Shellcheck,
    ToolId::Actionlint,
    ToolId::Taplo,
    ToolId::Rustfmt,
    ToolId::Tsc,
    ToolId::Cargo,
];

impl ToolId {
    pub fn id(&self) -> &'static str {
        match self {
            ToolId::Prettier => "prettier",
            ToolId::Biome => "biome",
            ToolId::Eslint => "eslint",
            ToolId::Ruff | ToolId::RuffFormat => "ruff",
            ToolId::Shellcheck => "shellcheck",
            ToolId::Actionlint => "actionlint",
            ToolId::Taplo => "taplo",
            ToolId::Rustfmt => "rustfmt",
            ToolId::Tsc => "tsc",
            ToolId::Cargo => "cargo",
        }
    }

    /// 结果里区分 `ruff check` 与 `ruff format`。
    fn label(&self) -> &'static str {
        match self {
            ToolId::RuffFormat => "ruff-format",
            other => other.id(),
        }
    }

    pub fn category(&self) -> Category {
        match self {
            ToolId::Prettier | ToolId::RuffFormat | ToolId::Rustfmt => Category::Format,
            _ => Category::Lint,
        }
    }

    fn default_hint(&self) -> &'static str {
        match self {
            ToolId::Prettier | ToolId::Biome | ToolId::Eslint | ToolId::Tsc => "npm install -D",
            ToolId::Ruff | ToolId::RuffFormat => "pip install ruff",
            ToolId::Shellcheck => "安装 shellcheck 并加入 PATH",
            ToolId::Actionlint => "安装 actionlint 并加入 PATH",
            ToolId::Taplo => "cargo install taplo-cli",
            ToolId::Rustfmt => "rustup component add rustfmt",
            ToolId::Cargo => "安装 Rust 工具链",
        }
    }
}

const JS_SCRIPTS: [&str; 9] = ["js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts", "vue"];
const PRETTIER_FAMILY: [&str; 22] = [
    "js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts", "vue", "svelte", "css", "scss", "less",
    "html", "htm", "json", "jsonc", "yaml", "yml", "md", "markdown", "graphql",
];
const PRETTIER_CONFIGS: [&str; 13] = [
    ".prettierrc",
    ".prettierrc.json",
    ".prettierrc.js",
    ".prettierrc.cjs",
    ".prettierrc.mjs",
    ".prettierrc.toml",
    ".prettierrc.yaml",
    ".prettierrc.yml",
    "prettier.config.js",
    "prettier.config.cjs",
    "prettier.config.mjs",
    ".prettierignore",
    "package.json",
];
const BIOME_CONFIGS: [&str; 2] = ["biome.json", "biome.jsonc"];
const ESLINT_CONFIGS: [&str; 10] = [
    "eslint.config.js",
    "eslint.config.mjs",
    "eslint.config.cjs",
    "eslint.config.ts",
    "eslint.config.mts",
    ".eslintrc",
    ".eslintrc.json",
    ".eslintrc.js",
    ".eslintrc.cjs",
    ".eslintrc.yml",
];
const RUFF_CONFIGS: [&str; 3] = ["ruff.toml", ".ruff.toml", "pyproject.toml"];

static EDITION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"edition\s*=\s*"(\d{4})""#).unwrap());

/// 工具解析环境：查找目录、白名单、开关与预算。
pub struct ToolEnv {
    pub workspace: PathBuf,
    /// 优先于 PATH 查找的目录（默认是项目的 `node_modules/.bin`）。
    pub search_dirs: Vec<PathBuf>,
    /// `tools` 白名单；为空表示不限制。
    pub allow: Vec<String>,
    pub typecheck: bool,
    /// `None` 表示沿用进程的 PATH（测试注入空目录以隔离本机环境）。
    pub path_dirs: Option<Vec<PathBuf>>,
    /// 全部外部工具共享的时间预算（秒）。
    pub budget_secs: u64,
}

impl ToolEnv {
    pub fn for_workspace(workspace: &Path, cfg: &LensConfig) -> Self {
        Self {
            workspace: workspace.to_path_buf(),
            search_dirs: vec![workspace.join("node_modules/.bin")],
            allow: cfg.tool_allowlist(),
            typecheck: cfg.typecheck,
            path_dirs: None,
            budget_secs: cfg.timeout_secs,
        }
    }

    fn lookup_dirs(&self) -> Vec<PathBuf> {
        self.path_dirs.clone().unwrap_or_else(|| {
            std::env::var_os("PATH")
                .map(|p| std::env::split_paths(&p).collect())
                .unwrap_or_default()
        })
    }

    fn allowed(&self, id: ToolId) -> bool {
        self.allow.is_empty() || self.allow.iter().any(|a| a == id.id())
    }

    fn has_config(&self, names: &[&str]) -> bool {
        names.iter().any(|n| self.workspace.join(n).is_file())
    }

    fn file_contains(&self, rel: &str, needle: &str) -> bool {
        std::fs::read_to_string(self.workspace.join(rel)).is_ok_and(|t| t.contains(needle))
    }
}

/// 工作区相对键（统一正斜杠）；工作区之外或规范化失败时返回 `None`。
pub fn relative_key(workspace: &Path, file: &Path) -> Option<String> {
    // 修复原因/依据：移除未规范化的字面前缀分支，并禁止回退时 unwrap_or_default() 返回 Some("")，
    // 防止指向工作区外部的悬空软链绕过边界检查。
    let base = zhuye_plugin_mcp::strip_verbatim_prefix(
        &zhuye_plugin_mcp::canonicalize_with_ancestor(workspace).ok()?,
    );
    let target = zhuye_plugin_mcp::strip_verbatim_prefix(
        &zhuye_plugin_mcp::canonicalize_with_ancestor(file).ok()?,
    );
    target
        .strip_prefix(&base)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
}

/// 从文件所在目录向上（到工作区根为止）找最近的 `Cargo.toml` 所在目录。
fn nearest_manifest_dir(env: &ToolEnv, file: &Path) -> Option<PathBuf> {
    let mut dir = file.parent()?.to_path_buf();
    loop {
        if dir.join("Cargo.toml").is_file() {
            return Some(dir);
        }
        if !dir.starts_with(&env.workspace) || dir == env.workspace {
            return None;
        }
        dir = dir.parent()?.to_path_buf();
    }
}

/// 最近的 `Cargo.toml` 声明的 edition；未声明时按 Rust 默认的 2015。
fn cargo_edition(env: &ToolEnv, file: &Path) -> Option<String> {
    let dir = nearest_manifest_dir(env, file)?;
    let text = std::fs::read_to_string(dir.join("Cargo.toml")).ok()?;
    Some(
        EDITION_RE
            .captures(&text)
            .map_or_else(|| "2015".to_string(), |c| c[1].to_string()),
    )
}

/// 一次计划好的调用。
#[derive(Debug, Clone)]
pub struct Planned {
    pub id: ToolId,
    pub check: Vec<String>,
    pub fix: Vec<String>,
    pub cwd: Option<PathBuf>,
}

fn planned(id: ToolId, check: Vec<String>, fix: Vec<String>) -> Planned {
    Planned {
        id,
        check,
        fix,
        cwd: None,
    }
}

/// 决定一个文件适用哪些工具：只看项目里实际存在的配置文件与文件类型。
pub fn plan(file: &Path, env: &ToolEnv) -> Vec<Planned> {
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = crate::builtin::extension(&name);
    let path = file.to_string_lossy().into_owned();
    let mut out: Vec<Planned> = Vec::new();

    let in_prettier_family = PRETTIER_FAMILY.contains(&ext.as_str());
    if in_prettier_family
        && (env.has_config(&PRETTIER_CONFIGS[..12])
            || env.file_contains("package.json", "\"prettier\""))
    {
        out.push(planned(
            ToolId::Prettier,
            vec!["--check".into(), path.clone()],
            vec!["--write".into(), path.clone()],
        ));
    }
    if in_prettier_family && env.has_config(&BIOME_CONFIGS) {
        out.push(planned(
            ToolId::Biome,
            vec!["check".into(), path.clone()],
            vec![],
        ));
    }
    if JS_SCRIPTS.contains(&ext.as_str()) && env.has_config(&ESLINT_CONFIGS) {
        out.push(planned(ToolId::Eslint, vec![path.clone()], vec![]));
    }
    if ext == "py" || ext == "pyi" {
        if env.has_config(&RUFF_CONFIGS[..2]) || env.file_contains("pyproject.toml", "[tool.ruff") {
            out.push(planned(
                ToolId::Ruff,
                vec![
                    "check".into(),
                    "--output-format".into(),
                    "concise".into(),
                    path.clone(),
                ],
                vec![],
            ));
            out.push(planned(
                ToolId::RuffFormat,
                vec!["format".into(), "--check".into(), path.clone()],
                vec!["format".into(), path.clone()],
            ));
        }
    }
    if ext == "sh" || ext == "bash" {
        out.push(planned(ToolId::Shellcheck, vec![path.clone()], vec![]));
    }
    let rel = relative_key(&env.workspace, file).unwrap_or_default();
    if rel.starts_with(".github/workflows/") && (ext == "yml" || ext == "yaml") {
        out.push(planned(ToolId::Actionlint, vec![path.clone()], vec![]));
    }
    if ext == "toml" && env.has_config(&["taplo.toml", ".taplo.toml"]) {
        out.push(planned(
            ToolId::Taplo,
            vec!["check".into(), path.clone()],
            vec![],
        ));
    }
    if ext == "rs"
        && let Some(edition) = cargo_edition(env, file)
    {
        out.push(planned(
            ToolId::Rustfmt,
            vec![
                "--check".into(),
                "--edition".into(),
                edition.clone(),
                path.clone(),
            ],
            vec!["--edition".into(), edition, path],
        ));
    }
    // 类型检查默认关：面向整个工程，耗时长
    if env.typecheck {
        if JS_SCRIPTS.contains(&ext.as_str()) && env.has_config(&["tsconfig.json"]) {
            out.push(planned(ToolId::Tsc, vec!["--noEmit".into()], vec![]));
        }
        if ext == "rs"
            && let Some(manifest_dir) = nearest_manifest_dir(env, file)
        {
            let mut p = planned(ToolId::Cargo, vec!["check".into(), "-q".into()], vec![]);
            p.cwd = Some(manifest_dir);
            out.push(p);
        }
    }
    out.into_iter().filter(|p| env.allowed(p.id)).collect()
}

/// 一个文件适用的工具 id 列表（只做规划，不查可执行文件）。
pub fn plan_tools(file: &Path, env: &ToolEnv) -> Vec<ToolId> {
    plan(file, env).into_iter().map(|p| p.id).collect()
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// 定位可执行文件：先查 `search_dirs`，再查 PATH；Windows 只认 `.exe`（`.cmd` 垫片会经 cmd.exe，不调用）。
pub fn resolve_tool(id: ToolId, env: &ToolEnv) -> Option<PathBuf> {
    let base = id.id();
    env.search_dirs
        .iter()
        .chain(env.lookup_dirs().iter())
        .map(|dir| {
            if cfg!(windows) {
                dir.join(format!("{base}.exe"))
            } else {
                dir.join(base)
            }
        })
        .find(|c| is_executable_file(c))
}

/// `lens_tools`：探测结果，不运行任何工具。
pub fn detect_tools(env: &ToolEnv) -> Value {
    let tools: Vec<Value> = ALL_TOOLS
        .iter()
        .map(|id| {
            let exe = resolve_tool(*id, env);
            json!({
                "id": id.id(),
                "category": id.category().label(),
                "found": exe.is_some(),
                "exe": exe.map(|p| p.to_string_lossy().into_owned()),
                "enabled": env.allowed(*id),
                "typecheck": matches!(id, ToolId::Tsc | ToolId::Cargo),
                "hint": id.default_hint(),
            })
        })
        .collect();
    json!({
        "budget_secs": env.budget_secs,
        "typecheck": env.typecheck,
        "tools": tools
    })
}

/// 一次外部工具运行的结果汇总。
#[derive(Debug, Default)]
pub struct RunOutcome {
    pub diagnostics: Vec<Diagnostic>,
    /// 未运行的工具及原因（未安装 / 超时 / 预算用尽）。
    pub skipped: Vec<String>,
    pub ran: Vec<String>,
    /// 实际写回了文件的格式化器。
    pub fixed: Vec<String>,
    /// 最后一个运行工具的 stdout（测试与诊断用，已截断）。
    pub last_output: String,
}

struct RunOut {
    ok: bool,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

enum RunErr {
    /// 无法启动（路径不可执行等）。
    Spawn(String),
    Timeout,
}

/// 读完管道直到 EOF，但只保留开头 `OUTPUT_CAP` 字节（读空管道才能让子进程正常退出）。
fn drain(mut pipe: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let room = OUTPUT_CAP.saturating_sub(buf.len());
                    buf.extend_from_slice(&chunk[..n.min(room)]);
                }
            }
        }
        buf
    })
}

/// 运行子进程直到退出或超时。超时后不等排空线程：被终止的工具可能留下仍持有管道的孙进程。
fn run_with_timeout(mut cmd: Command, timeout: Duration) -> Result<RunOut, RunErr> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| RunErr::Spawn(e.to_string()))?;
    let idle = || std::thread::spawn(Vec::new);
    let t_out = child.stdout.take().map_or_else(idle, drain);
    let t_err = child.stderr.take().map_or_else(idle, drain);
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                drop((t_out, t_err));
                return Err(RunErr::Timeout);
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                drop((t_out, t_err));
                return Err(RunErr::Spawn(format!("等待进程失败: {e}")));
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

fn clip(message: &str) -> String {
    message.trim().chars().take(MESSAGE_CAP).collect()
}

fn first_lines(parts: &[&str]) -> String {
    parts
        .iter()
        .flat_map(|p| p.lines())
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .take(2)
        .collect::<Vec<_>>()
        .join(" / ")
}

static ESLINT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\s*(\d+):(\d+)\s+(error|warning)\s+(.*?)\s{2,}(\S+)\s*$").unwrap()
});
static RUFF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^(.+?):(\d+):(\d+):\s*([A-Z]+\d+)\s+(?:\[\*\]\s+)?(.*)$").unwrap()
});
static SHELLCHECK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^(.+?):(\d+):(\d+):\s*(error|warning|note|style|info):\s*(SC\d+):\s*(.*)$")
        .unwrap()
});
static ACTIONLINT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^(.+?):(\d+):(\d+):\s*(error|warning|info):\s*(.*?)\s*(?:\[([^\]]+)\])?$")
        .unwrap()
});
static PRETTIER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\[warn\]\s+(.+)$").unwrap());
static BIOME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^(.+?):(\d+):(\d+)\s+(\S+)\s+━").unwrap());
static TSC_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^(.+?)\((\d+),(\d+)\): error (TS\d+): (.*)$").unwrap());
static RUSTC_LOC_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*--> (.+?):(\d+):(\d+)\s*$").unwrap());

fn num(s: &str) -> u64 {
    s.parse().unwrap_or(0)
}

/// 把工具输出解析成诊断；一行都解析不出时返回空，由调用方兜底。
fn parse_output(id: ToolId, stdout: &str, stderr: &str) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    match id {
        ToolId::Eslint => {
            for cap in ESLINT_RE.captures_iter(stdout) {
                out.push(Diagnostic::new(
                    id.label(),
                    &cap[5],
                    &cap[3],
                    num(&cap[1]),
                    num(&cap[2]),
                    clip(&cap[4]),
                    false,
                ));
            }
        }
        ToolId::Ruff => {
            for cap in RUFF_RE.captures_iter(stdout) {
                out.push(Diagnostic::new(
                    id.label(),
                    &cap[4],
                    "error",
                    num(&cap[2]),
                    num(&cap[3]),
                    clip(&cap[5]),
                    cap[5].starts_with("[*]"),
                ));
            }
        }
        ToolId::RuffFormat => {
            for line in stdout
                .lines()
                .filter_map(|l| l.strip_prefix("Would reformat: "))
            {
                out.push(Diagnostic::new(
                    id.label(),
                    "format",
                    "warning",
                    0,
                    0,
                    format!("ruff format 会改写此文件：{}", line.trim()),
                    true,
                ));
            }
        }
        ToolId::Shellcheck => {
            for cap in SHELLCHECK_RE.captures_iter(stdout) {
                let severity = match &cap[4] {
                    "error" => "error",
                    "warning" | "style" => "warning",
                    _ => "info",
                };
                out.push(Diagnostic::new(
                    id.label(),
                    &cap[5],
                    severity,
                    num(&cap[2]),
                    num(&cap[3]),
                    clip(&cap[6]),
                    false,
                ));
            }
        }
        ToolId::Actionlint => {
            for cap in ACTIONLINT_RE.captures_iter(stdout) {
                out.push(Diagnostic::new(
                    id.label(),
                    cap.get(6).map_or("actionlint", |m| m.as_str()),
                    &cap[4],
                    num(&cap[2]),
                    num(&cap[3]),
                    clip(&cap[5]),
                    false,
                ));
            }
        }
        ToolId::Prettier => {
            for cap in PRETTIER_RE.captures_iter(stdout) {
                if cap[1].starts_with("Code style") || cap[1].starts_with("Linting") {
                    continue;
                }
                out.push(Diagnostic::new(
                    id.label(),
                    "format",
                    "warning",
                    0,
                    0,
                    "prettier: 格式不符合项目配置",
                    true,
                ));
            }
        }
        ToolId::Rustfmt => {
            if stdout.contains("Diff in ") || stderr.contains("Diff in ") {
                let hunks = stdout.matches("Diff in ").count() + stderr.matches("Diff in ").count();
                out.push(Diagnostic::new(
                    id.label(),
                    "format",
                    "warning",
                    0,
                    0,
                    format!("rustfmt: 格式不符合规范（{hunks} 处差异）"),
                    true,
                ));
            }
        }
        ToolId::Biome => {
            let mut pending: Option<(u64, u64, String)> = None;
            for line in stdout.lines() {
                if let Some(cap) = BIOME_RE.captures_iter(line).next() {
                    let rule = cap[4].trim_start_matches("lint/").to_string();
                    pending = Some((num(&cap[2]), num(&cap[3]), rule));
                    continue;
                }
                let trimmed = line.trim_start_matches([' ', '×', '✖', '!']).trim();
                if !trimmed.is_empty() && trimmed != "×" {
                    if let Some((line_no, col, rule)) = pending.take() {
                        out.push(Diagnostic::new(
                            id.label(),
                            &rule,
                            "error",
                            line_no,
                            col,
                            clip(trimmed),
                            false,
                        ));
                    }
                }
            }
        }
        ToolId::Tsc => {
            for cap in TSC_RE.captures_iter(stdout) {
                out.push(Diagnostic::new(
                    id.label(),
                    &cap[4],
                    "error",
                    num(&cap[2]),
                    num(&cap[3]),
                    clip(&cap[5]),
                    false,
                ));
            }
        }
        ToolId::Cargo => {
            let mut message = String::new();
            for line in stderr.lines().chain(stdout.lines()) {
                let trimmed = line.trim_start();
                if trimmed.starts_with("error") {
                    message = trimmed.trim_end_matches([':', ' ']).to_string();
                    continue;
                }
                if let Some(cap) = RUSTC_LOC_RE.captures_iter(line).next()
                    && !message.is_empty()
                {
                    out.push(Diagnostic::new(
                        id.label(),
                        "type-error",
                        "error",
                        num(&cap[2]),
                        num(&cap[3]),
                        clip(&message),
                        false,
                    ));
                    message.clear();
                }
            }
        }
        ToolId::Taplo => {}
    }
    out
}

/// 对一个文件运行所有适用的外部工具。`fix` 为真时在检查之后追加一轮「只跑格式化器」的写回。
pub fn run_external(
    file: &Path,
    env: &ToolEnv,
    budget: Duration,
    extra_env: &[(String, String)],
    fix: bool,
) -> Result<RunOutcome, String> {
    let plans = plan(file, env);
    let mut out = RunOutcome::default();
    let budget = if budget.is_zero() {
        Duration::from_secs(env.budget_secs.max(1))
    } else {
        budget
    };

    let passes: [(bool, Duration); 2] = [(false, budget), (true, budget)];
    for &(is_fix, pass_budget) in passes.iter() {
        if is_fix && (!fix || out.diagnostics.iter().all(|d| !d.fixable)) {
            continue;
        }
        let deadline = Instant::now() + pass_budget;
        for planned in &plans {
            // 检查轮全部工具都跑；写回轮只跑格式化器
            if is_fix && !planned.id.category().fix_writes_files() {
                continue;
            }
            let id = planned.id;
            let label = id.label().to_string();
            let Some(exe) = resolve_tool(id, env) else {
                if !is_fix {
                    out.skipped
                        .push(format!("{label}：未安装（{}）", id.default_hint()));
                }
                continue;
            };
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                out.skipped.push(format!("{label}：时间预算已用尽"));
                continue;
            }
            let argv: Vec<String> = if is_fix { &planned.fix } else { &planned.check }.clone();
            let mut cmd = Command::new(&exe);
            cmd.args(&argv);
            if let Some(cwd) = &planned.cwd {
                cmd.current_dir(cwd);
            }
            for (k, v) in extra_env {
                cmd.env(k, v);
            }
            match run_with_timeout(cmd, remaining) {
                Err(RunErr::Timeout) => {
                    let waited = remaining.as_millis();
                    out.skipped
                        .push(format!("{label}：超过 {waited} 毫秒未结束，已终止（超时）"));
                }
                Err(RunErr::Spawn(e)) => out.diagnostics.push(Diagnostic::new(
                    &label,
                    "tool-failed",
                    "error",
                    0,
                    0,
                    format!("{label} 无法启动：{e}"),
                    false,
                )),
                Ok(run) => {
                    out.ran.push(label.clone());
                    out.last_output = String::from_utf8_lossy(&run.stdout)
                        .chars()
                        .take(4000)
                        .collect();
                    let (stdout, stderr) = (
                        String::from_utf8_lossy(&run.stdout),
                        String::from_utf8_lossy(&run.stderr),
                    );
                    if is_fix {
                        if run.ok {
                            out.fixed.push(label);
                        } else {
                            out.diagnostics.push(Diagnostic::new(
                                &label,
                                "tool-failed",
                                "error",
                                0,
                                0,
                                clip(&first_lines(&[&stdout, &stderr])),
                                false,
                            ));
                        }
                        continue;
                    }
                    if !run.ok {
                        let mut parsed = parse_output(id, &stdout, &stderr);
                        if parsed.is_empty() {
                            parsed.push(Diagnostic::new(
                                &label,
                                "tool-failed",
                                "error",
                                0,
                                0,
                                clip(&first_lines(&[&stdout, &stderr])),
                                false,
                            ));
                        }
                        out.diagnostics.extend(parsed);
                    }
                }
            }
        }
    }

    // 已写回的格式化器对应的格式诊断不再成立
    let fixed: Vec<&String> = out.fixed.iter().collect();
    out.diagnostics
        .retain(|d| !(d.fixable && fixed.iter().any(|f| **f == d.tool)));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_key_rejects_dangling_symlink_escape() {
        let ws = tempfile::TempDir::new().unwrap();
        let outside = tempfile::TempDir::new().unwrap();
        let inside = ws.path().join("src").join("main.rs");
        assert_eq!(
            relative_key(ws.path(), &inside).as_deref(),
            Some("src/main.rs")
        );
        assert_eq!(relative_key(ws.path(), &outside.path().join("x.rs")), None);

        #[cfg(unix)]
        {
            let dangling = ws.path().join("escape_link.rs");
            std::os::unix::fs::symlink(outside.path().join("missing.rs"), &dangling).unwrap();
            assert_eq!(
                relative_key(ws.path(), &dangling),
                None,
                "指向工作区外的悬空软链必须返回 None"
            );
            let dir_link = ws.path().join("dir_out");
            std::os::unix::fs::symlink(outside.path(), &dir_link).unwrap();
            assert_eq!(
                relative_key(ws.path(), &dir_link.join("nested.rs")),
                None,
                "经目录软链逃逸的子路径必须返回 None"
            );
        }
    }
}
