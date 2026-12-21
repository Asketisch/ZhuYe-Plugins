//! `zhuye-recon-faketool` — 仅测试使用的外部工具替身：回显 argv，或按环境变量模拟耗时 / 失败 / 洪泛输出。

use std::io::Write;

fn main() {
    let mode = std::env::var("ZHUYE_RECON_FAKETOOL_MODE").unwrap_or_default();
    match mode.as_str() {
        "sleep" => std::thread::sleep(std::time::Duration::from_secs(60)),
        "fail" => {
            eprintln!("faketool: boom");
            std::process::exit(3);
        }
        "flood" => {
            let mut out = std::io::stdout().lock();
            let line = "  1000:\tnop\n".repeat(32_768);
            let _ = out.write_all(line.as_bytes());
        }
        // 留下一个继承了 stdout / stderr 的孙进程（再活 5 秒）后长睡，
        // 模拟 gdb、脚本包装器这类会再派生进程的工具
        "spawn-sleep" => {
            let mut grandchild = std::process::Command::new(std::env::current_exe().unwrap())
                .env("ZHUYE_RECON_FAKETOOL_MODE", "sleep-short")
                .spawn()
                .expect("spawn grandchild");
            std::thread::sleep(std::time::Duration::from_secs(60));
            let _ = grandchild.kill();
            let _ = grandchild.wait();
        }
        "sleep-short" => std::thread::sleep(std::time::Duration::from_secs(5)),
        "version" => println!("faketool 9.9.9"),
        _ => {
            println!("FAKETOOL-ARGV");
            for arg in std::env::args().skip(1) {
                println!("ARG:{arg}");
            }
        }
    }
}
