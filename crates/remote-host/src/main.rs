//! `zhuye-remote-host` 独立 Sidecar / MCP / SSH-Askpass 可执行入口。

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    // 1. Windows OpenSSH SSH_ASKPASS 自回调短路径：校验口令存在并按行原样输出，否则非 0 退出。
    if std::env::var_os("ZHUYE_ASKPASS_SELF").is_some_and(|v| !v.is_empty()) {
        let Some(pw) = std::env::var("ZHUYE_SSH_ASKPASS_SECRET")
            .ok()
            .map(|s| s.trim_end_matches(['\r', '\n']).to_string())
            .filter(|s| !s.is_empty())
        else {
            std::process::exit(1);
        };
        println!("{pw}");
        return;
    }

    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut is_mcp = false;
    let mut connect_addr: Option<String> = None;
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--mcp" => is_mcp = true,
            "--connect" => {
                if let Some(addr) = args.get(i + 1) {
                    connect_addr = Some(addr.clone());
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(r) => r,
        Err(e) => {
            eprintln!("zhuye-remote-host runtime init failed: {e}");
            std::process::exit(1);
        }
    };

    if is_mcp {
        if let Err(e) = rt.block_on(zhuye_remote_host::mcp::run_mcp_stdio()) {
            eprintln!("zhuye-remote-host mcp failed: {e}");
            std::process::exit(1);
        }
        return;
    }

    let Some(addr) = connect_addr else {
        eprintln!("usage: zhuye-remote-host --connect <host:port> | --mcp");
        std::process::exit(2);
    };

    let token = std::env::var("ZHUYE_SIDECAR_TOKEN").unwrap_or_default();
    if let Err(e) = rt.block_on(zhuye_remote_host::ipc_client::run_sidecar_client(
        &addr, &token,
    )) {
        tracing::error!(target: "zhuye_remote_host", "Sidecar 退出异常: {e}");
        std::process::exit(1);
    }
}
