# docs-lookup —— 对标 Context7 的实时库文档查询插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

对标全球高星 MCP / Claude Code 官方插件 `Context7`（66k★），免 Key 实时拉取 **MDN、crates.io/docs.rs、npm README、PyPI、GitHub README 与 `/llms.txt`**，并支持按 `topic` 聚焦抽取章节与可选 Context7 API Key。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `docs-lookup-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/docs-lookup-v0.1.0/zhuye-plugin-docs-lookup-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/docs-lookup-v0.1.0/zhuye-plugin-docs-lookup-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/docs-lookup-v0.1.0/zhuye-plugin-docs-lookup-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/docs-lookup-v0.1.0/zhuye-plugin-docs-lookup-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/docs-lookup-v0.1.0/zhuye-plugin-docs-lookup-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/docs-lookup-v0.1.0/zhuye-plugin-docs-lookup-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/docs-lookup-v0.1.0/zhuye-plugin-docs-lookup-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/docs-lookup-v0.1.0/zhuye-plugin-docs-lookup-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_docs_lookup_plugin.sh
zhuye plugin install plugins/docs-lookup --scope user
zhuye plugin enable docs-lookup@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `docs_resolve_library` | 是 | 定位库在 crates.io/npm/PyPI/MDN/Context7 的权威版本与文档 URL |
| `docs_fetch_library` | 是 | 拉取库 README/文档并按 `topic` 提取相关章节 |
| `docs_search_mdn` | 是 | 直接查询 MDN Web Docs API |
| `docs_fetch_llms_txt` | 是 | 抓取文档站点 `/llms.txt` 或 `/llms-full.txt` |
