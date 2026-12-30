# `remote-host` 远程连接 Sidecar 插件指南

`remote-host` 编译独立可执行文件 `zhuye-remote-host`（Windows 下为 `zhuye-remote-host.exe`），承载原内建于桌面宿主中的全部远程互联能力，随可下载扩展 `remote-connect` 按需分发，默认桌面安装包不包含本可执行程序。

## 模块职责

| 目录 / 文件 | 职责 |
|---|---|
| `src/main.rs` | Sidecar 进程入口：支持 `ZHUYE_ASKPASS_SELF` 密码自回调、`--mcp` stdio MCP 工具模式与 `--connect <addr>` 宿主双向 TCP 帧通道 |
| `src/dispatch.rs` | 穷尽分发来自宿主的全部 40 项 `SidecarRequest` RPC（Tailscale / P2P / 实时会话快照 / HTTP 服务 / SSH / PTY / Shell） |
| `src/runtime_state.rs` | 进程共享上下文 `SidecarState`、`HostReverseReq` 反向宿主 RPC 调用、原子文件写与轻量 Base64 编解码 |
| `src/http_client.rs` | `.no_proxy()` P2P 长连接复用 HTTP 客户端池（绕过系统本地代理直连 `100.64.0.0/10` / `*.ts.net`） |
| `src/tailscale/` | 多候选二进制探测（macOS 原生 app 二进制优先）、3s 单命令 `status --json=true` 解析、`100.64.0.0/10` 网卡兜底与 WHOIS 同账户校验 |
| `src/p2p/` | Multi-candidate P2P 探测（IPv4 -> MagicDNS -> IPv6）、6s DERP 超时、手动 IP 直连 `probe_manual_peer`、HTTP/WS 会话（含 `live=1` 附着与 404 回退 `/mobile/api/*`）及 PTY 客户端 |
| `src/server/` | 双栈绑定 `[::]:4732` / `0.0.0.0:4732` HTTP/1.1 Keep-Alive 与 WebSocket 服务端（Linux 优先双栈并归一化 IPv4 映射地址，支持 Tailscale IPv6 ULA；含 `http_dispatch.rs` 路由分发与 `/v1/live-sessions` / `/v1/sessions/{sid}/snapshot`、`web.rs` 静态资源注册及 `/mobile/motion.js` 零依赖动效层与 Warm Graphite 主题 PWA（含可折叠 `.activity-group` 活动组与 `<system-reminder>` 剥离）、`limits.rs` RAII 连接限流、`ws_hub.rs` 按流隔离转发中心），通过 `WsRelayHub` 与 `HostReverseReq` 透传本机工作区/会话/终端 |
| `src/ssh/` | 跨平台 OpenSSH 传输、`known_hosts` 指纹核验、自包含 `AskpassGuard`、`gh-proxy` CLI 引导与宿主中继、模型配置同步、SSH 会话及 PTY；Windows 探测与 ZIP 中继统一经 PowerShell `-EncodedCommand`（UTF-16LE Base64）下发，避免 Git Bash / cmd.exe 展开 `$` 与引号 |
| `src/mcp.rs` | stdio JSON-RPC 2.0 工具服务（暴露 `tailscale_status`、`tailscale_probe_peer`、`remote_list_ssh_hosts`；`tailscale_probe_peer` 仅允许 Tailscale 网段/`*.ts.net` 且不外泄本机 `auth_token`） |

## 不变量

1. 本 crate 禁止依赖 `zhuye-core`、`zhuye-llm`、`zhuye-secrets`、`zhuye-git`、`zhuye-ast` 与任何 GUI crate；所有宿主侧凭据、工作区状态、HostedSession 与 CLI 中继下载通过 `HostReverseReq` 向宿主发起反向 RPC。
2. 所有源与测试 `.rs` 文件严格 ≤ 800 行；跨进程双向推送均经 `SidecarPushEvent` 完成，`ipc_client.rs` 经 `decode_host_msg_tolerant` 仅容错跳过未知 `hosted_session_event` 推送帧（非 push 坏帧仍 fail-closed）；非回环请求（含 `/v1/identity`）统一拉取 Tailscale 身份供 WHOIS 鉴权，`constant_time_eq` 走定长 `sha2` 摘要比对，HTTP `Content-Length` / `Transfer-Encoding` 冲突或畸形一律 400 断开，`limits.rs` 实施全局 128 / 单 IP 32 并发限流（超限 503），`POST /mobile/api/auth` 实施按 IP 60s 内最多 5 次失败的限流（超限 429 并附 `Retry-After: 60`），P2P 客户端响应体与 `WsRelayHub` 按 `stream_id` / `pty_id` 隔离的独立通道（单流容量 512）均设硬上限与 `stream_lagged`（附 `details.skipped`）通知；WS 无法解析的 `Submission` 回发 `invalid_submission`，非法 `WsPtyFrame` 回发 `error`；`same-user-auto` 下直连 loopback 无 `auth_token` 返 401（含 `POST /mobile/api/auth`），带反向代理转发头（`X-Forwarded-*` / `Forwarded` / `X-Real-IP` / `Tailscale-User-*`）的 loopback 请求不得绕过鉴权（`SameUserAuto` 无口令与 `SameUserPlusToken` 一律 403）；`share_workspaces=false` 时 `/status` 与 `/mobile/api/bootstrap` 清空 `workspace` / `session_id`（`server/auth_tests.rs` 与 `server/limits_tests.rs` 覆盖）；P2P WS 客户端（`p2p/{ws_client,pty_client}.rs`）统一经 `Authorization: Bearer` 传递口令，PWA 在 `stream_lagged` 时带冷却重拉快照并提示 `records_truncated`。
