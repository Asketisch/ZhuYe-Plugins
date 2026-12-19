# notify-bridge — Multi-Channel IM & Desktop Notification Bridge

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Closing the outbound-notification gap highlighted by `dsh-im`, `dsh-notify-me`, `dsh-feishu-bridge`, and `dsh-slack` on `dshmarket.com`, `notify-bridge` delivers SSRF-guarded notifications across Feishu/Lark (HMAC), WeCom, DingTalk (HMAC), Slack, Discord, Telegram, generic webhooks, and native OS popups on `TurnSettled` or via MCP tools.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `notify-bridge-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/notify-bridge-v0.1.0/zhuye-plugin-notify-bridge-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/notify-bridge-v0.1.0/zhuye-plugin-notify-bridge-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/notify-bridge-v0.1.0/zhuye-plugin-notify-bridge-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/notify-bridge-v0.1.0/zhuye-plugin-notify-bridge-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/notify-bridge-v0.1.0/zhuye-plugin-notify-bridge-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/notify-bridge-v0.1.0/zhuye-plugin-notify-bridge-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/notify-bridge-v0.1.0/zhuye-plugin-notify-bridge-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/notify-bridge-v0.1.0/zhuye-plugin-notify-bridge-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_notify_bridge_plugin.sh
zhuye plugin install plugins/notify-bridge --scope user
zhuye plugin enable notify-bridge@inline
```

## MCP Tools & Hook

| Tool / Hook | Read-Only | Description |
|---|---|---|
| `TurnSettled` (`zhuye-notify-hook`) | — | Automatically notifies on turn errors or multi-tool runs with cooldown throttling |
| `notify_send` / `notify_test` | No | Sends messages to configured IM webhooks or native OS notification center |
| `notify_status` / `notify_history` | Yes | Lists active channels (secrets never echoed) and recent delivery history |
