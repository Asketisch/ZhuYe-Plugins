# remote-connect 插件（仅 ZhuYe-Desktop）

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

面向 [ZhuYe-Desktop](https://github.com/Asketisch/ZhuYe-Desktop) 的独立 **Sidecar + MCP** 远程连接扩展：提供 Tailscale P2P 同账号工作区/会话协同共享，以及 SSH 远端主机与无头 CLI 自动引导接入。洁净安装桌面端默认不安装本插件，不监听端口也不发起局域网探测。

## 下载与安装

- **桌面端一键安装**：在 `ZhuYe-Desktop`「知识与扩展 → 扩展中心」的 `remote-connect` 卡片点击下载安装，桌面端自动从 `Asketisch/ZhuYe-Plugins` 拉取对应架构归档与 `SHA256SUMS.txt` 并启动按需监督器。
- **手动下载**：前往 [remote-connect Release](https://github.com/Asketisch/ZhuYe-Plugins/releases?q=remote-connect-v) 下载对应平台包（`zhuye-plugin-remote-connect-<version>-<triple>.tar.gz` 或 Windows `.zip`）。

### 平台归档直链

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `remote-connect-v0.1.2`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.2/zhuye-plugin-remote-connect-0.1.2-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.2/zhuye-plugin-remote-connect-0.1.2-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.2/zhuye-plugin-remote-connect-0.1.2-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.2/zhuye-plugin-remote-connect-0.1.2-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.2/zhuye-plugin-remote-connect-0.1.2-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.2/zhuye-plugin-remote-connect-0.1.2-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.2/zhuye-plugin-remote-connect-0.1.2-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.2/zhuye-plugin-remote-connect-0.1.2-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 本地源码构建

```bash
./scripts/build_remote_connect_plugin.sh --package
```
