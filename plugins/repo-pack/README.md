# repo-pack —— 对标 Repomix / mcp-git-ingest 的仓库上下文打包器

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

对标全球高星 MCP 生态工具 `repomix` / `mcp-git-ingest`，纯 Rust 快速将仓库打包为自动脱敏、跳过二进制与构建产物、支持注释/空行压缩及 Token 分片的 Markdown/XML/JSON 文档。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `repo-pack-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-pack-v0.1.0/zhuye-plugin-repo-pack-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-pack-v0.1.0/zhuye-plugin-repo-pack-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-pack-v0.1.0/zhuye-plugin-repo-pack-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-pack-v0.1.0/zhuye-plugin-repo-pack-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-pack-v0.1.0/zhuye-plugin-repo-pack-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-pack-v0.1.0/zhuye-plugin-repo-pack-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-pack-v0.1.0/zhuye-plugin-repo-pack-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-pack-v0.1.0/zhuye-plugin-repo-pack-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_repo_pack_plugin.sh
zhuye plugin install plugins/repo-pack --scope user
zhuye plugin enable repo-pack@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `pack_estimate_tokens` | 是 | 统计仓库 Token 分布并列出最重文件 |
| `pack_tree` | 是 | 输出过滤后的紧凑仓库目录树 |
| `pack_repository` | 写/读 | 打包为 XML/Markdown/JSON（自动脱敏、可压缩、支持 Token 分片或写盘） |
