//! `zhuye-lens-faketool` — 仅测试使用的外部 linter / formatter 替身。
//!
//! 行为由环境变量 `ZHUYE_LENS_FAKE_<大写工具名>`（回落 `ZHUYE_LENS_FAKE`）决定；被检查的路径取最后一个参数。
//! 不依赖 shell，六个构建目标上都能跑。

use std::io::Write;

fn mode() -> String {
    // 优先取 argv[0]：hard_link / symlink 共享 inode 时 current_exe() 可能解析回原始替身名。
    let stem = std::env::args_os()
        .next()
        .map(std::path::PathBuf::from)
        .filter(|p| p.file_stem().is_some())
        .or_else(|| std::env::current_exe().ok())
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_default()
        .to_ascii_uppercase()
        .replace('-', "_");
    std::env::var(format!("ZHUYE_LENS_FAKE_{stem}"))
        .or_else(|_| std::env::var("ZHUYE_LENS_FAKE"))
        .unwrap_or_default()
}

fn echo_args(args: &[String]) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "FAKETOOL-ARGV");
    for arg in args {
        let _ = writeln!(out, "ARG:{arg}");
    }
}

fn main() {
    let mode = mode();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let file = args.last().cloned().unwrap_or_default();
    let mut out = std::io::stdout().lock();
    match mode.as_str() {
        "eslint" => {
            let _ = write!(
                out,
                "\n{file}\n  1:4  error    'x' is not defined  no-undef\n  3:1  warning  'y' is assigned a value but never used  no-unused-vars\n\n✖ 2 problems (1 error, 1 warning)\n"
            );
            std::process::exit(1);
        }
        "ruff" => {
            if args.iter().any(|a| a == "format") {
                let _ = writeln!(out, "Would reformat: {file}");
            } else {
                let _ = writeln!(out, "{file}:3:1: F401 [*] `os` imported but unused");
            }
            std::process::exit(1);
        }
        "shellcheck" => {
            let _ = writeln!(
                out,
                "{file}:4:12: warning: SC2086: Double quote to prevent globbing [SC2086]"
            );
            std::process::exit(1);
        }
        "actionlint" => {
            let _ = writeln!(
                out,
                "{file}:7:5: error: property \"runs-on\" is not allowed [syntax-check]"
            );
            std::process::exit(1);
        }
        "prettier" => {
            let _ = write!(
                out,
                "Checking formatting...\n[warn] {file}\n[warn] Code style issues found in 1 file.\n"
            );
            std::process::exit(1);
        }
        "format-diff" => {
            let _ = write!(
                out,
                "Diff in {file} at line 1:\n- fn main(){{}}\n+ fn main() {{}}\n"
            );
            std::process::exit(1);
        }
        "biome" => {
            let _ = write!(
                out,
                "{file}:2:1 lint/suspicious/noDoubleEquals  ━━━\n\n  ✖ Use === instead of ==.\n"
            );
            std::process::exit(1);
        }
        "taplo" => {
            eprintln!("ERROR incorrect formatting\n  ┌── {file}:1:1");
            std::process::exit(1);
        }
        "tsc" => {
            let _ = writeln!(
                out,
                "src/a.ts(4,7): error TS2322: Type 'string' is not assignable to type 'number'."
            );
            std::process::exit(2);
        }
        "fail" => {
            eprintln!("faketool: boom");
            std::process::exit(2);
        }
        "sleep" => std::thread::sleep(std::time::Duration::from_secs(60)),
        // 留下一个继承了 stdout / stderr 的孙进程（再活 5 秒）后长睡，
        // 模拟 npm 垫片、wrapper 脚本这类会再派生进程的工具
        "spawn-sleep" => {
            let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
            // 清除优先级更高的 ZHUYE_LENS_FAKE_<TOOL>，防止孙进程递归 spawn-sleep 造成 fork 炸弹。
            for (k, _) in std::env::vars_os() {
                if k.to_string_lossy().starts_with("ZHUYE_LENS_FAKE_") {
                    cmd.env_remove(k);
                }
            }
            let mut grandchild = cmd
                .env("ZHUYE_LENS_FAKE", "sleep-short")
                .spawn()
                .expect("spawn grandchild");
            std::thread::sleep(std::time::Duration::from_secs(60));
            let _ = grandchild.kill();
            let _ = grandchild.wait();
        }
        "sleep-short" => std::thread::sleep(std::time::Duration::from_secs(5)),
        "flood" => {
            let line = "x".repeat(120) + "\n";
            for _ in 0..9000 {
                let _ = out.write_all(line.as_bytes());
            }
            std::process::exit(1);
        }
        // 模拟格式化器：只有被要求写回（--write / format）时才改文件
        "touch" => {
            let writes = args.iter().any(|a| a == "--write" || a == "format");
            if writes {
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(&file)
                {
                    let _ = f.write_all(b"\n");
                }
                echo_args(&args);
            } else {
                let _ = write!(
                    out,
                    "Checking formatting...\n[warn] {file}\n[warn] Code style issues found in 1 file.\n"
                );
                std::process::exit(1);
            }
        }
        _ => echo_args(&args),
    }
}
