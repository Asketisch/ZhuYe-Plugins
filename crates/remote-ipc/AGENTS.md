# crates/remote-ipc/ —— 远程扩展插件双向 IPC 协议契约

> **何时读我**：增删 `desktop-host` 与 `zhuye-remote-host` Sidecar 间共享协议字段或跨进程 RPC 指令前读我。

## 层定位

本 crate（`remote-ipc`，lib `zhuye_remote_ipc`）零网络、零 GUI、零系统钥匙串依赖，负责定义宿主（`desktop-host`）与独立远程扩展 Sidecar（`remote-host`）之间的长度前缀 JSON 帧与共享 DTO。

## 模块导航

| 文件 | 一句话职责 |
|---|---|
| `src/codec.rs` | `u32_le_len + JSON` 帧编解码与异步 Socket 读写（16 MiB 上限） |
| `src/types_tailscale.rs` | Tailscale 状态、身份、网格发现、端点与共享策略配置 DTO |
| `src/types_ssh.rs` | SSH 主机、指纹检查、建连阶段、目录浏览与 PTY 事件 DTO |
| `src/protocol.rs` | `HostToRemoteMsg` / `RemoteToHostMsg` 双向请求、反向委派与异步推送协议（v2，含 `ListLiveSessions` / `GetSessionSnapshot`） |
| `src/qr.rs` | 零依赖纯 Rust ISO/IEC 18004 QR Code 编码器（Byte 模式 / EC-M / V1..=10）与 SVG 渲染 |
| `src/lib.rs` | 根模块与统一导出 |

## 约束

- 自有 `.rs` 文件严格 ≤ 500 行、注释一律中文。
- 不得引入任何 GUI、OS 钥匙串、OpenSSH 或 `reqwest` 网络实现。
