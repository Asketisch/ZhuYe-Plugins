use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;
use zhuye_edit_lens::builtin::{Diagnostic, builtin_checks};
use zhuye_edit_lens::config::LensConfig;
use zhuye_edit_lens::event::{
    HOOK_BUDGET_CAP_SECS, check_file, evaluate_post_tool_hook, evaluate_post_tool_hook_with_env,
    hook_budget_secs,
};
use zhuye_edit_lens::external::{
    Category, ToolEnv, ToolId, detect_tools, plan_tools, run_external,
};
use zhuye_edit_lens::{dispatch_tool_at, tools_json};

fn text(v: &Value) -> String {
    v["content"][0]["text"].as_str().unwrap().to_string()
}

fn parse(v: &Value) -> Value {
    serde_json::from_str(&text(v)).unwrap()
}

fn ws() -> TempDir {
    tempfile::tempdir().unwrap()
}

fn put(ws: &TempDir, rel: &str, body: &str) -> PathBuf {
    let p = ws.path().join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, body).unwrap();
    p
}

fn event(tool: &str, path: Option<&Path>, ws: &Path, is_error: bool) -> String {
    json!({
        "kind": "post_tool_use",
        "tool": tool,
        "args": { "path": path.map(|p| p.to_string_lossy().into_owned()) },
        "is_error": is_error,
        "workspace": ws,
        "ctx": { "workspace": ws }
    })
    .to_string()
}

fn hook(raw: &str, cfg: &LensConfig, _ws: &TempDir) -> Value {
    evaluate_post_tool_hook(raw, cfg)
}

fn codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

// ───────────────────────── builtin ─────────────────────────

#[test]
fn builtin_clean_file_has_no_diagnostics() {
    assert!(builtin_checks("a.rs", "fn main() {\n    println!(\"hi\");\n}\n").is_empty());
    assert!(builtin_checks("a.json", "{\n  \"a\": [1, 2]\n}\n").is_empty());
    assert!(builtin_checks("a.toml", "[package]\nname = \"x\"\nedition = \"2024\"\n").is_empty());
    assert!(builtin_checks("a.txt", "").is_empty());
}

#[test]
fn builtin_flags_newline_whitespace_and_indentation() {
    let d = builtin_checks("a.rs", "fn main() {}");
    assert_eq!(codes(&d), ["missing-final-newline"]);
    assert!(d[0].fixable);
    // 以换行结尾（含 CRLF）就不报
    assert!(
        builtin_checks("a.rs", "fn main() {}\r\n")
            .iter()
            .all(|d| d.code != "missing-final-newline")
    );

    let d = builtin_checks("a.rs", "let a = 1;   \nlet b = 2;\nlet c = 3;\t\n");
    let tw: Vec<u64> = d
        .iter()
        .filter(|d| d.code == "trailing-whitespace")
        .map(|d| d.line)
        .collect();
    assert_eq!(tw, [1, 3]);

    // 超过 5 行只逐行列出前 5 行，并在末条注明剩余数量
    let body: String = (0..8).map(|_| "x  \n").collect();
    let d = builtin_checks("a.txt", &body);
    let tw: Vec<&Diagnostic> = d
        .iter()
        .filter(|d| d.code == "trailing-whitespace")
        .collect();
    assert_eq!(tw.len(), 5);
    assert!(tw[4].message.contains("另有 3 行"), "{}", tw[4].message);

    // Markdown 的行尾双空格是硬换行，不算问题
    assert!(
        builtin_checks("README.md", "a  \nb\n")
            .iter()
            .all(|d| d.code != "trailing-whitespace")
    );

    let d = builtin_checks("a.py", "def f():\n    return 1\n\treturn 2\n");
    let mixed: Vec<u64> = d
        .iter()
        .filter(|d| d.code == "mixed-indentation")
        .map(|d| d.line)
        .collect();
    assert_eq!(mixed, [3], "{d:?}");
    // 同一行里空格后跟制表符也算混用
    let d = builtin_checks("a.py", "def f():\n  \treturn 1\n");
    assert_eq!(
        d.iter().filter(|d| d.code == "mixed-indentation").count(),
        1,
        "{d:?}"
    );
    // 只用一种缩进风格不报
    assert!(
        builtin_checks(
            "a.py",
            "def f():\n    if x:\n        return 1\n    return 2\n"
        )
        .iter()
        .all(|d| d.code != "mixed-indentation")
    );
}

#[test]
fn builtin_flags_conflict_markers_and_syntax_errors() {
    let d = builtin_checks(
        "a.rs",
        "<<<<<<< HEAD\nfn a() {}\n=======\nfn b() {}\n>>>>>>> topic\n",
    );
    let markers: Vec<u64> = d
        .iter()
        .filter(|d| d.code == "merge-conflict-marker")
        .map(|d| d.line)
        .collect();
    assert_eq!(markers, [1, 3, 5]);
    assert!(
        d.iter()
            .filter(|d| d.code == "merge-conflict-marker")
            .all(|d| d.severity == "error")
    );
    // 七个等号的分隔线不是冲突标记
    assert!(
        builtin_checks("a.txt", "=======\nx\n")
            .iter()
            .all(|d| d.code != "merge-conflict-marker")
    );

    let d = builtin_checks("a.json", "{\n  \"a\": 1,,\n}\n");
    assert_eq!(codes(&d), ["json-syntax"]);
    assert_eq!((d[0].line, d[0].severity.as_str()), (2, "error"));
    // tsconfig 允许注释与尾逗号（JSONC），不做严格校验
    assert!(builtin_checks("tsconfig.json", "{\n  // comment\n  \"a\": 1,\n}\n").is_empty());

    let d = builtin_checks("a.toml", "[package\nname = \"x\"\n");
    assert_eq!(codes(&d), ["toml-syntax"]);
    assert_eq!(d[0].line, 1);
    let d = builtin_checks("a.toml", "[package]\nname = \n");
    assert_eq!(d[0].line, 2, "{d:?}");

    let d = builtin_checks("a.txt", "a\r\nb\n");
    assert_eq!(codes(&d), ["mixed-line-endings"]);
}

// ───────────────────────── hook protocol ─────────────────────────

#[test]
fn hook_allows_unrelated_events_and_unsuitable_files() {
    let ws = ws();
    let cfg = LensConfig::default();
    let bad = put(&ws, "a.rs", "fn main() {}\n   \n<<<<<<< x\n");
    assert_eq!(
        hook(&event("bash", Some(&bad), ws.path(), false), &cfg, &ws)["decision"],
        "allow"
    );
    assert_eq!(
        hook(&event("Read", Some(&bad), ws.path(), false), &cfg, &ws)["decision"],
        "allow"
    );
    assert_eq!(
        hook(&event("write", None, ws.path(), false), &cfg, &ws)["decision"],
        "allow"
    );
    assert_eq!(
        hook(&event("write", Some(&bad), ws.path(), true), &cfg, &ws)["decision"],
        "allow"
    );
    assert_eq!(hook("not json at all", &cfg, &ws)["decision"], "allow");
    // 没有 ctx.workspace 时拒绝处理，而不是去猜工作区
    let raw = json!({ "tool": "write", "args": { "path": bad } }).to_string();
    assert_eq!(hook(&raw, &cfg, &ws)["decision"], "allow");

    // 工作区外 / 不存在 / 锁文件 / 二进制 / 超大 / 被忽略的目录
    let outside = tempfile::tempdir().unwrap();
    let out_file = put(&outside, "a.rs", "fn main() {}   \n");
    assert_eq!(
        hook(
            &event("write", Some(&out_file), ws.path(), false),
            &cfg,
            &ws
        )["decision"],
        "allow"
    );
    let missing = ws.path().join("nope.rs");
    assert_eq!(
        hook(&event("edit", Some(&missing), ws.path(), false), &cfg, &ws)["decision"],
        "allow"
    );
    let lock = put(&ws, "package-lock.json", "{\"a\": 1,}   \n");
    assert_eq!(
        hook(&event("write", Some(&lock), ws.path(), false), &cfg, &ws)["decision"],
        "allow"
    );
    let min = put(&ws, "site/app.min.js", "var a=1   \n");
    assert_eq!(
        hook(&event("write", Some(&min), ws.path(), false), &cfg, &ws)["decision"],
        "allow"
    );
    let bin = ws.path().join("blob.bin");
    std::fs::write(&bin, b"abc\0def   \n").unwrap();
    assert_eq!(
        hook(&event("write", Some(&bin), ws.path(), false), &cfg, &ws)["decision"],
        "allow"
    );
    let big = ws.path().join("big.txt");
    std::fs::write(&big, "line   \n".repeat(2 * 1024 * 1024 / 8 + 4)).unwrap();
    assert_eq!(
        hook(&event("write", Some(&big), ws.path(), false), &cfg, &ws)["decision"],
        "allow"
    );
    let long = ws.path().join("long.txt");
    std::fs::write(&long, format!("{}   \n", "a".repeat(1024 * 1024 + 1))).unwrap();
    assert_eq!(
        hook(&event("write", Some(&long), ws.path(), false), &cfg, &ws)["decision"],
        "allow"
    );
    let vendored = put(&ws, "vendor/x.rs", "fn main() {}   \n");
    assert_eq!(
        hook(
            &event("write", Some(&vendored), ws.path(), false),
            &cfg,
            &ws
        )["decision"],
        "allow"
    );
    assert!(
        !ws.path().join(".zhuye").exists(),
        "skipped files must not create state"
    );

    let custom = LensConfig {
        ignore_globs: "**/generated/**".into(),
        ..LensConfig::default()
    };
    let generated = put(&ws, "src/generated/x.rs", "fn main() {}   \n");
    assert_eq!(
        hook(
            &event("write", Some(&generated), ws.path(), false),
            &custom,
            &ws
        )["decision"],
        "allow"
    );
}

#[test]
fn hook_injects_only_new_diagnostics_and_remembers_the_baseline() {
    let ws = ws();
    let cfg = LensConfig::default();
    let clean = put(&ws, "src/clean.rs", "fn main() {}\n");
    assert_eq!(
        hook(&event("write", Some(&clean), ws.path(), false), &cfg, &ws)["decision"],
        "allow"
    );
    assert!(
        !ws.path().join(".zhuye/lens/history.jsonl").exists(),
        "clean file leaves no history"
    );

    let file = put(&ws, "src/app.rs", "fn main() {}   \n");
    let first = hook(&event("write", Some(&file), ws.path(), false), &cfg, &ws);
    assert_eq!(first["decision"], "inject", "{first}");
    let content = first["content"].as_str().unwrap();
    assert!(content.starts_with("[edit-lens] src/app.rs"), "{content}");
    assert!(content.contains("trailing-whitespace"), "{content}");
    assert!(content.contains("L1"), "{content}");

    // 同样的内容再保存一次：已经报告过的问题不再注入
    let again = hook(&event("edit", Some(&file), ws.path(), false), &cfg, &ws);
    assert_eq!(again["decision"], "allow", "{again}");

    // 新问题只报告新增的那一条
    std::fs::write(&file, "fn main() {}   \n<<<<<<< HEAD\n").unwrap();
    let third = hook(&event("edit", Some(&file), ws.path(), false), &cfg, &ws);
    assert_eq!(third["decision"], "inject", "{third}");
    let content = third["content"].as_str().unwrap();
    assert!(
        content.contains("merge-conflict-marker") && !content.contains("trailing-whitespace"),
        "{content}"
    );

    // 问题修掉再出现，会重新报告（基线随当前状态收敛）
    std::fs::write(&file, "fn main() {}\n").unwrap();
    assert_eq!(
        hook(&event("edit", Some(&file), ws.path(), false), &cfg, &ws)["decision"],
        "allow"
    );
    std::fs::write(&file, "fn main() {}   \n").unwrap();
    assert_eq!(
        hook(&event("edit", Some(&file), ws.path(), false), &cfg, &ws)["decision"],
        "inject"
    );

    // 嵌套目录下的文件用相对路径（统一正斜杠）作为键
    let nested = put(&ws, "a/b/c/d.json", "{\"a\": ,}\n");
    let nested_out = hook(&event("write", Some(&nested), ws.path(), false), &cfg, &ws);
    let content = nested_out["content"].as_str().unwrap();
    assert!(content.contains("a/b/c/d.json"), "{content}");

    let history = std::fs::read_to_string(ws.path().join(".zhuye/lens/history.jsonl")).unwrap();
    let lines: Vec<Value> = history
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(lines.len(), 4, "{history}");
    assert_eq!(lines[0]["path"], "src/app.rs");
    assert_eq!(lines[0]["fresh"], 1, "{}", lines[0]);
    assert_eq!(lines[1]["fresh"], 1);
    assert!(
        lines
            .iter()
            .all(|l| l["at"].as_str().is_some_and(|t| !t.is_empty()))
    );
}

#[test]
fn hook_respects_mode_and_diagnostic_cap() {
    let ws = ws();
    let off = LensConfig {
        mode: "off".into(),
        ..LensConfig::default()
    };
    let file = put(
        &ws,
        "a.rs",
        "fn main() {}   \n<<<<<<< a\n=======\n>>>>>>> b\n",
    );
    assert_eq!(
        hook(&event("write", Some(&file), ws.path(), false), &off, &ws)["decision"],
        "allow"
    );
    assert!(
        !ws.path().join(".zhuye").exists(),
        "off mode writes nothing"
    );

    let capped = LensConfig {
        max_diagnostics: 2,
        ..LensConfig::default()
    };
    let out = hook(&event("write", Some(&file), ws.path(), false), &capped, &ws);
    let content = out["content"].as_str().unwrap();
    assert_eq!(
        content.lines().filter(|l| l.starts_with("- ")).count(),
        2,
        "{content}"
    );
    assert!(content.contains("另有 2 条"), "{content}");
}

// ───────────────────────── external tools ─────────────────────────

/// 把测试替身二进制按工具名复制进 `node_modules/.bin`。
fn fake_env(ws: &TempDir, tools: &[ToolId]) -> ToolEnv {
    let bin = ws.path().join("node_modules/.bin");
    std::fs::create_dir_all(&bin).unwrap();
    let exe = env!("CARGO_BIN_EXE_zhuye-lens-faketool");
    for t in tools {
        let dest = bin.join(format!("{}{}", t.id(), std::env::consts::EXE_SUFFIX));
        // 同一次测试中重复调用 fake_env 时避免覆盖仍在运行的 spawn-sleep 孙进程 inode（Linux 报 ETXTBSY）。
        if dest.exists() {
            continue;
        }
        std::fs::copy(exe, &dest).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    ToolEnv {
        workspace: ws.path().to_path_buf(),
        search_dirs: vec![bin],
        allow: Vec::new(),
        typecheck: false,
        path_dirs: None,
        budget_secs: 6,
    }
}

fn fake(behaviours: &[(&str, &str)]) -> Vec<(String, String)> {
    behaviours
        .iter()
        .map(|(tool, mode)| {
            (
                format!("ZHUYE_LENS_FAKE_{}", tool.to_uppercase()),
                mode.to_string(),
            )
        })
        .collect()
}

fn run(
    _ws: &TempDir,
    file: &Path,
    env: &ToolEnv,
    extra: &[(&str, &str)],
) -> zhuye_edit_lens::external::RunOutcome {
    run_external(file, env, Duration::from_secs(10), &fake(extra), false).unwrap()
}

fn full(
    ws: &TempDir,
    rel: &str,
    body: &str,
    tools: &[ToolId],
    extra: &[(&str, &str)],
) -> Vec<Diagnostic> {
    let file = put(ws, rel, body);
    run(ws, &file, &fake_env(ws, tools), extra).diagnostics
}

#[test]
fn plan_maps_files_to_the_tools_the_project_configures() {
    let ws = ws();
    let plain = ToolEnv {
        workspace: ws.path().to_path_buf(),
        search_dirs: vec![],
        allow: vec![],
        typecheck: false,
        path_dirs: None,
        budget_secs: 6,
    };
    // 没有任何项目配置：只有按文件类型必然适用的工具
    assert_eq!(
        plan_tools(&put(&ws, "a.sh", "x\n"), &plain),
        vec![ToolId::Shellcheck]
    );
    assert_eq!(
        plan_tools(&put(&ws, "a.rs", "x\n"), &plain),
        Vec::<ToolId>::new()
    );
    assert!(plan_tools(&put(&ws, "notes.txt", "x\n"), &plain).is_empty());

    put(&ws, "eslint.config.js", "export default [];\n");
    put(&ws, ".prettierrc", "{}\n");
    put(&ws, "pyproject.toml", "[tool.ruff]\nline-length = 100\n");
    put(
        &ws,
        "Cargo.toml",
        "[package]\nname = \"x\"\nedition = \"2024\"\n",
    );
    put(&ws, "biome.json", "{}\n");
    let env = fake_env(&ws, &[]);
    assert_eq!(
        plan_tools(&put(&ws, "src/a.ts", "x\n"), &env),
        vec![ToolId::Prettier, ToolId::Biome, ToolId::Eslint]
    );
    assert_eq!(
        plan_tools(&put(&ws, "src/a.py", "x\n"), &env),
        vec![ToolId::Ruff, ToolId::RuffFormat]
    );
    assert_eq!(
        plan_tools(&put(&ws, "src/a.rs", "x\n"), &env),
        vec![ToolId::Rustfmt]
    );
    // 工作流文件：既在 prettier / biome 的文件族里，又按路径适用 actionlint
    assert_eq!(
        plan_tools(&put(&ws, ".github/workflows/ci.yaml", "x\n"), &env),
        vec![ToolId::Prettier, ToolId::Biome, ToolId::Actionlint]
    );
    // 样式表只走格式化器，不过 ESLint
    assert_eq!(
        plan_tools(&put(&ws, "src/a.css", "x\n"), &env),
        vec![ToolId::Prettier, ToolId::Biome]
    );
}

#[test]
fn external_output_is_parsed_into_diagnostics() {
    let ws = ws();
    // 外部工具只在项目有对应配置时才参与
    put(&ws, "eslint.config.js", "export default [];\n");
    put(&ws, ".prettierrc", "{}\n");
    put(&ws, "pyproject.toml", "[tool.ruff]\n");
    put(&ws, "biome.json", "{}\n");
    let d = full(
        &ws,
        "src/a.js",
        "let x = y;\n",
        &[ToolId::Eslint],
        &[("eslint", "eslint")],
    );
    assert_eq!(d.len(), 2, "{d:?}");
    assert_eq!(
        (
            d[0].tool.as_str(),
            d[0].line,
            d[0].column,
            d[0].severity.as_str(),
            d[0].code.as_str()
        ),
        ("eslint", 1, 4, "error", "no-undef")
    );
    assert_eq!(
        (d[1].line, d[1].severity.as_str(), d[1].code.as_str()),
        (3, "warning", "no-unused-vars")
    );
    assert!(d[0].message.contains("'x' is not defined"), "{d:?}");

    let d = full(
        &ws,
        "src/a.py",
        "import os\n",
        &[ToolId::Ruff, ToolId::RuffFormat],
        &[("ruff", "ruff")],
    );
    assert_eq!(d.len(), 2, "{d:?}");
    assert_eq!(
        (
            d[0].tool.as_str(),
            d[0].line,
            d[0].column,
            d[0].code.as_str()
        ),
        ("ruff", 3, 1, "F401")
    );
    assert_eq!(
        (d[1].tool.as_str(), d[1].code.as_str(), d[1].fixable),
        ("ruff-format", "format", true)
    );

    let d = full(
        &ws,
        "scripts/x.sh",
        "echo $1\n",
        &[ToolId::Shellcheck],
        &[("shellcheck", "shellcheck")],
    );
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(
        (
            d[0].line,
            d[0].column,
            d[0].severity.as_str(),
            d[0].code.as_str()
        ),
        (4, 12, "warning", "SC2086")
    );
    assert!(d[0].message.contains("Double quote"), "{d:?}");

    let d = full(
        &ws,
        ".github/workflows/ci.yml",
        "on: push\n",
        &[ToolId::Actionlint],
        &[("actionlint", "actionlint")],
    );
    assert_eq!(
        (
            d[0].line,
            d[0].column,
            d[0].severity.as_str(),
            d[0].code.as_str()
        ),
        (7, 5, "error", "syntax-check")
    );

    let d = full(
        &ws,
        "src/a.ts",
        "const a=1;\n",
        &[ToolId::Prettier],
        &[("prettier", "prettier")],
    );
    assert_eq!(
        (d[0].tool.as_str(), d[0].code.as_str(), d[0].fixable),
        ("prettier", "format", true)
    );

    let d = full(
        &ws,
        "src/b.ts",
        "const a=1;\n",
        &[ToolId::Biome],
        &[("biome", "biome")],
    );
    assert_eq!(
        (d[0].line, d[0].column, d[0].code.as_str()),
        (2, 1, "suspicious/noDoubleEquals")
    );

    assert!(d[0].message.contains("==="), "{d:?}");
}

#[test]
fn rustfmt_uses_the_crate_edition_and_checks_a_single_file() {
    let ws = ws();
    put(
        &ws,
        "Cargo.toml",
        "[package]\nname = \"x\"\nedition = \"2015\"\n",
    );
    let file = put(&ws, "src/lib.rs", "fn main(){}\n");
    let env = fake_env(&ws, &[ToolId::Rustfmt]);
    let out = run(&ws, &file, &env, &[("rustfmt", "echo")]);
    assert!(out.diagnostics.is_empty());
    let argv: Vec<String> = out
        .last_output
        .lines()
        .filter_map(|l| l.strip_prefix("ARG:"))
        .map(str::to_string)
        .collect();
    assert_eq!(
        argv,
        [
            "--check".to_string(),
            "--edition".to_string(),
            "2015".to_string(),
            file.to_string_lossy().into_owned()
        ],
        "{out:?}"
    );
    // 没有 Cargo.toml 就不跑 rustfmt（无法确定 edition）
    let lone = tempfile::tempdir().unwrap();
    let file = put(&lone, "src/lib.rs", "fn main(){}\n");
    let mut env = fake_env(&lone, &[ToolId::Rustfmt]);
    env.workspace = lone.path().to_path_buf();
    assert!(plan_tools(&file, &env).is_empty());
}

#[test]
fn failing_timeouts_and_floods_are_contained() {
    let ws = ws();
    put(&ws, "eslint.config.js", "export default [];\n");
    let file = put(&ws, "a.js", "x\n");

    // 退出码异常且输出无法解析：收敛成一条诊断，保留首行线索
    let env = fake_env(&ws, &[ToolId::Eslint]);
    let d = run(&ws, &file, &env, &[("eslint", "fail")]).diagnostics;
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].code, "tool-failed");
    assert!(d[0].message.contains("boom"), "{d:?}");
    assert_eq!(d[0].severity, "error");

    // 超时：记为跳过而不是诊断，并按时返回
    let started = Instant::now();
    let out = run_external(
        &file,
        &env,
        Duration::from_millis(600),
        &fake(&[("eslint", "sleep")]),
        false,
    )
    .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert!(out.diagnostics.is_empty());
    assert_eq!(out.skipped.len(), 1);
    assert!(out.skipped[0].contains("超时"), "{:?}", out.skipped);

    // 工具留下持有管道的孙进程：超时同样不能被它拖住
    let started = Instant::now();
    let out = run_external(
        &file,
        &env,
        Duration::from_millis(600),
        &fake(&[("eslint", "spawn-sleep")]),
        false,
    )
    .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(4),
        "{:?}",
        started.elapsed()
    );
    assert!(out.skipped[0].contains("超时"), "{:?}", out.skipped);

    // 预算被前一个工具耗尽：后续工具直接跳过并说明原因
    put(&ws, ".prettierrc", "{}\n");
    let env = fake_env(&ws, &[ToolId::Eslint, ToolId::Prettier]);
    // prettier 在计划里排在 eslint 之前：让 prettier 拖到超时，eslint 就没有预算了
    let out = run_external(
        &file,
        &env,
        Duration::from_millis(600),
        &fake(&[("prettier", "sleep"), ("eslint", "echo")]),
        false,
    )
    .unwrap();
    assert_eq!(out.skipped.len(), 2, "{out:?}");
    assert!(
        out.skipped
            .iter()
            .any(|s| s.contains("eslint") && s.contains("预算")),
        "{:?}",
        out.skipped
    );

    // 洪泛输出被截断，不会撑爆诊断正文
    let d = run(&ws, &file, &env, &[("prettier", "flood")]).diagnostics;
    assert_eq!(d.len(), 1, "{d:?}");
    assert!(d[0].message.len() < 600, "{}", d[0].message.len());
}

#[test]
fn allowlist_and_missing_tools_are_respected() {
    let ws = ws();
    put(&ws, "eslint.config.js", "export default [];\n");
    put(&ws, ".prettierrc", "{}\n");
    let file = put(&ws, "a.js", "x\n");
    // 项目装了 prettier 但没装 eslint：eslint 记为未安装，不报错
    let env = fake_env(&ws, &[ToolId::Prettier]);
    let out = run(&ws, &file, &env, &[("prettier", "echo")]);
    assert!(out.ran.iter().any(|t| t == "prettier"), "{out:?}");
    assert_eq!(out.skipped.len(), 1, "{out:?}");
    assert!(
        out.skipped[0].contains("eslint") && out.skipped[0].contains("未安装"),
        "{:?}",
        out.skipped
    );

    // allow 白名单之外的配置工具不运行
    let env = ToolEnv {
        allow: vec!["prettier".into()],
        ..fake_env(&ws, &[ToolId::Prettier, ToolId::Eslint])
    };
    let out = run(
        &ws,
        &file,
        &env,
        &[("prettier", "echo"), ("eslint", "echo")],
    );
    assert_eq!(out.ran, vec!["prettier".to_string()], "{out:?}");
    assert!(out.skipped.is_empty(), "{:?}", out.skipped);
}

#[test]
fn fix_only_runs_formatters_and_reports_what_changed() {
    let ws = ws();
    put(&ws, "eslint.config.js", "export default [];\n");
    put(&ws, ".prettierrc", "{}\n");
    let file = put(&ws, "a.js", "x\n");
    let env = fake_env(&ws, &[ToolId::Prettier, ToolId::Eslint]);
    // fix 模式下格式化器写回；linter 即使会改文件也不被调用
    let out = run_external(
        &file,
        &env,
        Duration::from_secs(10),
        &fake(&[("prettier", "touch"), ("eslint", "eslint")]),
        true,
    )
    .unwrap();
    assert_eq!(out.fixed, vec!["prettier".to_string()], "{out:?}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "x\n\n");
    assert!(out.last_output.contains("ARG:--write"), "{out:?}");
    assert_eq!(
        out.diagnostics.len(),
        2,
        "lint findings survive a format-only fix: {out:?}"
    );

    // 默认（不 fix）绝不写回
    let file = put(&ws, "b.js", "x\n");
    let out = run(&ws, &file, &env, &[("prettier", "touch")]);
    assert!(
        out.fixed.is_empty() && !out.last_output.contains("ARG:--write"),
        "{out:?}"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "x\n");
}

// ───────────────────────── tools + shared check path ─────────────────────────

#[test]
fn tool_catalog_has_four_prefixed_tools() {
    let tools = tools_json()["tools"].as_array().unwrap().clone();
    let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        ["lens_baseline", "lens_check", "lens_history", "lens_tools"]
    );
    let mut read_only: Vec<&str> = tools
        .iter()
        .filter(|t| t["annotations"]["readOnlyHint"] == true)
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    read_only.sort_unstable();
    assert_eq!(read_only, ["lens_history", "lens_tools"]);
    assert!(
        tools
            .iter()
            .all(|t| t["annotations"]["destructiveHint"] == false)
    );
}

#[test]
fn lens_check_reports_all_diagnostics_and_feeds_the_baseline() {
    let ws = ws();
    let cfg = LensConfig::default();
    let file = put(&ws, "src/a.json", "{\"a\": ,}   \n");
    let v = dispatch_tool_at("lens_check", &json!({ "path": file }), &cfg, ws.path());
    assert_ne!(v["isError"], true, "{}", text(&v));
    let t = parse(&v);
    assert_eq!(t["relative"], "src/a.json");
    let diags = t["diagnostics"].as_array().unwrap();
    assert_eq!(diags.len(), 2, "{t}");
    assert_eq!(diags[0]["code"], "trailing-whitespace");
    assert_eq!(diags[1]["code"], "json-syntax");
    assert_eq!(t["new_count"], 2, "{t}");
    assert!(t["skipped"].is_null(), "{t}");
    assert_eq!(t["fixed"], json!([]), "{t}");

    // 看过一次之后，同一文件的同样问题不再当成新诊断
    let hook_out = hook(&event("write", Some(&file), ws.path(), false), &cfg, &ws);
    assert_eq!(hook_out["decision"], "allow", "{hook_out}");
    let t = parse(&dispatch_tool_at(
        "lens_check",
        &json!({ "path": file }),
        &cfg,
        ws.path(),
    ));
    assert_eq!(t["new_count"], 0, "{t}");

    // 跳过条件对手动检查同样生效
    let lock = put(&ws, "Cargo.lock", "x   \n");
    let t = parse(&dispatch_tool_at(
        "lens_check",
        &json!({ "path": lock }),
        &cfg,
        ws.path(),
    ));
    assert!(t["skipped"].as_str().is_some_and(|s| !s.is_empty()), "{t}");
    assert!(dispatch_tool_at("lens_check", &json!({}), &cfg, ws.path())["isError"] == true);
    let outside = tempfile::tempdir().unwrap();
    let out_file = put(&outside, "a.rs", "fn main() {}\n");
    let v = dispatch_tool_at("lens_check", &json!({ "path": out_file }), &cfg, ws.path());
    assert_eq!(v["isError"], true, "{}", text(&v));
}

#[test]
fn detect_tools_reports_what_is_installed_without_running_anything() {
    let ws = ws();
    let empty = ws.path().join("empty-path");
    std::fs::create_dir_all(&empty).unwrap();
    // 只有一个空目录可查：项目里复制进去的替身会被发现，其余一律未安装
    let env = ToolEnv {
        path_dirs: Some(vec![empty]),
        ..fake_env(&ws, &[ToolId::Eslint])
    };
    let t = detect_tools(&env);
    let by_id: std::collections::BTreeMap<&str, &Value> = t["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| (t["id"].as_str().unwrap(), t))
        .collect();
    assert_eq!(by_id.len(), 10, "{t}");
    assert!(by_id["eslint"]["found"] == true, "{t}");
    assert!(
        by_id["eslint"]["exe"]
            .as_str()
            .is_some_and(|e| e.ends_with("eslint")),
        "{t}"
    );
    assert_eq!(by_id["eslint"]["category"], "lint");
    for missing in [
        "prettier",
        "biome",
        "ruff",
        "shellcheck",
        "actionlint",
        "taplo",
        "rustfmt",
        "tsc",
        "cargo",
    ] {
        assert!(
            by_id[missing]["found"] == false,
            "{missing}: {}",
            by_id[missing]
        );
        assert!(by_id[missing]["exe"].is_null(), "{missing}");
    }
    assert!(
        !ws.path().join(".zhuye").exists(),
        "detection must not create state"
    );
}

#[test]
fn baseline_and_history_tools_manage_state() {
    let ws = ws();
    let cfg = LensConfig::default();
    let file = put(&ws, "src/a.rs", "fn main() {}   \n");
    hook(&event("write", Some(&file), ws.path(), false), &cfg, &ws);

    let t = parse(&dispatch_tool_at(
        "lens_baseline",
        &json!({ "action": "show" }),
        &cfg,
        ws.path(),
    ));
    assert_eq!(t["files"]["src/a.rs"], 1, "{t}");
    assert_eq!(t["total"], 1);
    let t = parse(&dispatch_tool_at(
        "lens_history",
        &json!({}),
        &cfg,
        ws.path(),
    ));
    assert_eq!(t["entries"][0]["path"], "src/a.rs");
    assert_eq!(t["entries"][0]["event"], "post_tool_use");
    assert!(t["entries"][0]["tool"] == "write", "{t}");

    // 忘掉某个文件的基线后，同样的问题会再次被报告
    let t = parse(&dispatch_tool_at(
        "lens_baseline",
        &json!({ "action": "forget", "path": "src/a.rs" }),
        &cfg,
        ws.path(),
    ));
    assert_eq!(t["forgotten"], 1, "{t}");
    assert_eq!(
        hook(&event("edit", Some(&file), ws.path(), false), &cfg, &ws)["decision"],
        "inject"
    );

    let t = parse(&dispatch_tool_at(
        "lens_baseline",
        &json!({ "action": "clear" }),
        &cfg,
        ws.path(),
    ));
    assert_eq!(t["cleared"], 1, "{t}");
    let t = parse(&dispatch_tool_at(
        "lens_baseline",
        &json!({ "action": "show" }),
        &cfg,
        ws.path(),
    ));
    assert_eq!(t["total"], 0, "{t}");
    let t = parse(&dispatch_tool_at(
        "lens_history",
        &json!({ "limit": 1 }),
        &cfg,
        ws.path(),
    ));
    assert_eq!(t["entries"].as_array().unwrap().len(), 1, "{t}");
    // 无效动作被拒绝
    assert!(
        dispatch_tool_at(
            "lens_baseline",
            &json!({ "action": "nuke" }),
            &cfg,
            ws.path()
        )["isError"]
            == true
    );
    assert!(dispatch_tool_at("lens_nope", &json!({}), &cfg, ws.path())["isError"] == true);
}

#[test]
fn auto_fix_in_the_hook_formats_and_reports_what_changed() {
    let ws = ws();
    put(&ws, ".prettierrc", "{}\n");
    fake_env(&ws, &[ToolId::Prettier]);
    let cfg = LensConfig {
        auto_fix: true,
        ..LensConfig::default()
    };
    let file = put(&ws, "a.ts", "const a = 1;");
    // 替身在 fix 模式下只追加换行；内置检查随后按修复后的内容重新计算
    let out = evaluate_post_tool_hook_with_env(
        &event("write", Some(&file), ws.path(), false),
        &cfg,
        &fake(&[("prettier", "touch")]),
    );
    let content = out["content"].as_str().unwrap();
    assert!(content.contains("已自动格式化：prettier"), "{out}");
    assert!(!content.contains("missing-final-newline"), "{content}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "const a = 1;\n");

    // auto_fix 关闭时（默认），同样的替身不会被要求写回
    let file = put(&ws, "b.ts", "const a = 1;");
    let out = evaluate_post_tool_hook_with_env(
        &event("write", Some(&file), ws.path(), false),
        &LensConfig::default(),
        &fake(&[("prettier", "echo")]),
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "const a = 1;");
    assert!(
        out["content"]
            .as_str()
            .is_none_or(|c| !c.contains("已自动格式化")),
        "{out}"
    );
}

#[test]
fn check_file_reports_skip_reasons_for_unsuitable_files() {
    let ws = ws();
    let cfg = LensConfig::default();
    let lock = put(&ws, "yarn.lock", "x   \n");
    let out = check_file(&lock, &cfg, ws.path(), false).unwrap();
    assert_eq!(out.skipped.as_deref(), Some("锁文件"));
    // 大小写不同的锁文件名同样命中
    let cargo_lock = put(&ws, "Cargo.lock", "x   \n");
    let out = check_file(&cargo_lock, &cfg, ws.path(), false).unwrap();
    assert_eq!(out.skipped.as_deref(), Some("锁文件"));
    let dir = ws.path().join("dir");
    std::fs::create_dir_all(&dir).unwrap();
    let out = check_file(&dir, &cfg, ws.path(), false).unwrap();
    assert!(
        out.skipped
            .as_deref()
            .is_some_and(|s| s.contains("不是普通文件")),
        "{out:?}"
    );
    let out = check_file(&lock, &cfg, ws.path(), false).unwrap();
    assert!(out.diagnostics.is_empty() && out.fresh.is_empty());
    assert!(Category::Format.fix_writes_files());
    assert!(!Category::Lint.fix_writes_files());
}

#[test]
fn hook_budget_stays_below_the_host_hook_timeout() {
    // 宿主对超时的命令型钩子 fail-closed：钩子路径的预算必须小于 hooks.json 里的 timeout，
    // 哪怕用户把 timeout_secs 调到上限
    let hooks_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/edit-lens/hooks/hooks.json");
    let hooks: Value =
        serde_json::from_str(&std::fs::read_to_string(&hooks_path).unwrap()).unwrap();
    let timeouts: Vec<u64> = hooks["hooks"]["PostToolUse"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|group| group["hooks"].as_array().unwrap().iter())
        .map(|hook| hook["timeout"].as_u64().unwrap())
        .collect();
    assert!(!timeouts.is_empty());
    let generous = LensConfig {
        timeout_secs: 60,
        ..LensConfig::default()
    };
    assert_eq!(hook_budget_secs(&generous), HOOK_BUDGET_CAP_SECS);
    assert!(HOOK_BUDGET_CAP_SECS < timeouts.into_iter().min().unwrap());
    let tight = LensConfig {
        timeout_secs: 2,
        ..LensConfig::default()
    };
    assert_eq!(hook_budget_secs(&tight), 2);
}

#[test]
fn hook_output_is_allow_even_when_the_check_panics() {
    // 宿主对命令型钩子 fail-closed：非零退出即失败，诊断逻辑 panic 也不能把失败带给钩子
    let out = zhuye_plugin_mcp::run_fail_open(|| -> Value { panic!("boom") });
    assert_eq!(out, json!({ "decision": "allow" }));
}
