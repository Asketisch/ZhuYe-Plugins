# `remote-host` 远程连接 Sidecar 插件指南

`remote-host` 编译独立可执行文件 `zhuye-remote-host`（Windows 下为 `zhuye-remote-host.exe`），承载原内建于桌面宿主中的全部远程互联能力，随可下载扩展 `remote-connect` 按需分发，默认桌面安装包不包含本可执行程序。

## 模块职责

| 目录 / 文件 | 职责 |
|---|---|
| `src/main.rs` | Sidecar 进程入口：支持 `ZHUYE_ASKPASS_SELF` 密码自回调、`--mcp` stdio MCP 工具模式与 `--connect <addr>` 宿主双向 TCP 帧通道 |
| `src/dispatch.rs` | 穷尽分发来自宿主的全部 38 项 `SidecarRequest` RPC（Tailscale / P2P / HTTP 服务 / SSH / PTY / Shell） |
| `src/runtime_state.rs` | 进程共享上下文 `SidecarState`、`HostReverseReq` 反向宿主 RPC 调用、原子文件写与轻量 Base64 编解码 |
| `src/http_client.rs` | `.no_proxy()` P2P 长连接复用 HTTP 客户端池（绕过系统本地代理直连 `100.64.0.0/10` / `*.ts.net`） |
| `src/tailscale/` | 多候选二进制探测（macOS 原生 app 二进制优先）、3s 单命令 `status --json=true` 解析、`100.64.0.0/10` 网卡兜底与 WHOIS 同账户校验 |
| `src/p2p/` | Multi-candidate P2P 探测（IPv4 -> MagicDNS -> IPv6）、6s DERP 超时、手动 IP 直连 `probe_manual_peer`、HTTP/WS 会话及 PTY 客户端 |
| `src/server/` | 绑定 `0.0.0.0:4732` HTTP/1.1 Keep-Alive、WebSocket 与嵌入式移动端 PWA Web 服务（`auth.rs` / `http.rs` / `mobile_api.rs` / `web.rs` / `web/` / `ws_bridge.rs`），支持 Cookie 换取、同源 CSRF/CSWSH 防护、二维码 SVG 与实时会话/PTY/文件/Git 透传 |
| `src/ssh/` | 跨平台 OpenSSH 传输、`known_hosts` 指纹核验、自包含 `AskpassGuard`、`gh-proxy` CLI 引导与宿主中继、模型配置同步、SSH 会话及 PTY |
| `src/mcp.rs` | stdio JSON-RPC 2.0 工具服务（暴露 `tailscale_status`、`tailscale_probe_peer`、`remote_list_ssh_hosts`） |

## 不变量

1. 本 crate 禁止依赖 `zhuye-core`、`zhuye-llm`、`zhuye-secrets`、`zhuye-git`、`zhuye-ast` 与任何 GUI crate；所有宿主侧凭据、工作区状态、HostedSession 与 CLI 中继下载通过 `HostReverseReq` 向宿主发起反向 RPC。
2. 所有源与测试 `.rs` 文件严格 ≤ 500 行；跨进程双向推送均经 `SidecarPushEvent` 完成。
