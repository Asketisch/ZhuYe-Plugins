# notify-bridge —— 多渠道 IM 与桌面完成通知桥插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

针对 `dshmarket.com` 拥有 504 个插件的「通知与集成」生态（`dsh-im` / `dsh-notify-me` / `dsh-feishu-bridge` / `dsh-slack`），为 **ZhuYe CLI 与 ZhuYe-Desktop** 提供纯 Rust、零外部 SDK 的多渠道通知桥（`TurnSettled` Hook + MCP）。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `notify-bridge-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/notify-bridge-v0.1.0/zhuye-plugin-notify-bridge-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/notify-bridge-v0.1.0/zhuye-plugin-notify-bridge-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/notify-bridge-v0.1.0/zhuye-plugin-notify-bridge-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/notify-bridge-v0.1.0/zhuye-plugin-notify-bridge-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/notify-bridge-v0.1.0/zhuye-plugin-notify-bridge-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/notify-bridge-v0.1.0/zhuye-plugin-notify-bridge-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/notify-bridge-v0.1.0/zhuye-plugin-notify-bridge-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/notify-bridge-v0.1.0/zhuye-plugin-notify-bridge-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_notify_bridge_plugin.sh
zhuye plugin install plugins/notify-bridge --scope user
zhuye plugin enable notify-bridge@inline
```

## 暴露的 MCP 工具与 Hook

| 工具 / Hook | 只读 | 说明 |
|---|---|---|
| `TurnSettled` (`zhuye-notify-hook`) | — | 回合报错或工具调用达到阈值时自动推送（内置冷却防抖） |
| `notify_send` / `notify_test` | 否 | 向飞书/企业微信/钉钉（含加签）/Slack/Discord/Telegram/通用 Webhook/桌面原生弹窗推送消息 |
| `notify_status` / `notify_history` | 是 | 查看已配置渠道（零明文回显）与近期投递历史 |
