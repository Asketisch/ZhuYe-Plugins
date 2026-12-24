# remote-connect 插件（仅 ZhuYe-Desktop）

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

面向 [ZhuYe-Desktop](https://github.com/Asketisch/ZhuYe-Desktop) 的独立 **Sidecar + MCP** 远程连接扩展：提供 Tailscale P2P 同账号工作区/会话协同共享、**移动端 Web 会话控制界面（PWA + 二维码）**，以及 SSH 远端主机与无头 CLI 自动引导接入。洁净安装桌面端默认不安装本插件，不监听端口也不发起局域网探测。

## 移动端 Web 会话控制（Tailscale）

启用 `remote-connect` 后，默认随 `4732` 端口同步开启零构建移动端网页端（`http://<tailscale-ip-or-dns>:4732/mobile`，可在 `plugin.toml` 或桌面端「远程连接」页通过 `enable_mobile_web` 开关控制）：

- **实时会话**：挂载 Desktop 前台/后台活跃会话（断连或 `Op::Shutdown` 不影响桌面主会话），支持在途流式输出恢复、发送消息、运行中引导（Steer）、中断与压缩/重命名。
- **审批与问答**：工具/Hook/Plan 审批、`AskUserQuestion` 多选题、`AskUserInput` 自由文本与 MCP Elicitation。
- **工作区与终端**：文件浏览/编辑、全文搜索、Git 状态/Diff/暂存/提交，以及交互式 PTY 终端（写操作与终端受 `allow_remote_write` 实时门控）。
- **鉴权与安全**：`same-user-auto` 下仅放行同 Tailscale 账号设备（非 Tailnet 来源连静态页也返回 `403`）；本机回环请求需配置并提供 `auth_token`（无 token 返回 `401`），携带代理头（如 `tailscale serve --bg 4732` 反代至 `127.0.0.1`）在无 token 时返回 `403`、`same-user-plus-token` 下因无法核验原始对端 WHOIS 亦拒绝。`same-user-plus-token` / `token-only` 下经 `HttpOnly; SameSite=Strict` Cookie 交换与 `Origin == Host` 同源 CSRF/CSWSH 防护。如需 HTTPS PWA 安装或语音听写，请先配置 `auth_token` 后再执行：`tailscale serve --bg 4732`。

## 下载与安装

- **桌面端一键安装**：在 `ZhuYe-Desktop`「知识与扩展 → 扩展中心」的 `remote-connect` 卡片点击下载安装，桌面端自动从 `Asketisch/ZhuYe-Plugins` 拉取对应架构归档与 `SHA256SUMS.txt` 并启动按需监督器。
- **手动下载**：前往 [remote-connect Release](https://github.com/Asketisch/ZhuYe-Plugins/releases?q=remote-connect-v) 下载对应平台包（`zhuye-plugin-remote-connect-<version>-<triple>.tar.gz` 或 Windows `.zip`）。

### 平台归档直链

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `remote-connect-v0.1.5`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.5/zhuye-plugin-remote-connect-0.1.5-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.5/zhuye-plugin-remote-connect-0.1.5-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.5/zhuye-plugin-remote-connect-0.1.5-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.5/zhuye-plugin-remote-connect-0.1.5-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.5/zhuye-plugin-remote-connect-0.1.5-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.5/zhuye-plugin-remote-connect-0.1.5-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.5/zhuye-plugin-remote-connect-0.1.5-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.5/zhuye-plugin-remote-connect-0.1.5-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 本地源码构建

```bash
./scripts/build_remote_connect_plugin.sh --package
```
