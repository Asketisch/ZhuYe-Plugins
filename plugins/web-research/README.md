# web-research —— 免 Key 多源网络研究与离线现代 Web 指南插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

灵感源自 `pi.dev` 生态下载榜前列的 `pi-web-access` 与 `modern-web-guidance`，为 **ZhuYe CLI 与 ZhuYe-Desktop** 提供纯 Rust、零 API Key 依赖的洁净网页提取、RSS/Atom/Sitemap/`llms.txt` 解析、YouTube 字幕提取、arXiv/Wikipedia/crates.io/npm/PyPI/GitHub 结构化查询、本地 PDF 检查与离线现代 Web 平台最佳实践指南库。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `web-research-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/web-research-v0.1.0/zhuye-plugin-web-research-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/web-research-v0.1.0/zhuye-plugin-web-research-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/web-research-v0.1.0/zhuye-plugin-web-research-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/web-research-v0.1.0/zhuye-plugin-web-research-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/web-research-v0.1.0/zhuye-plugin-web-research-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/web-research-v0.1.0/zhuye-plugin-web-research-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/web-research-v0.1.0/zhuye-plugin-web-research-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/web-research-v0.1.0/zhuye-plugin-web-research-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_web_research_plugin.sh
zhuye plugin install plugins/web-research --scope user
zhuye plugin enable web-research@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `research_fetch_clean` | 是 | SSRF 防护+DNS 钉定+本地缓存的洁净 HTML→Markdown 提取（支持关键词聚焦） |
| `research_feed` | 是 | 解析 RSS 2.0、Atom、XML Sitemap 与 `llms.txt` |
| `research_youtube_transcript` | 是 | 免 yt-dlp 解析 YouTube 公开字幕轨（timedtext XML） |
| `research_lookup_entity` | 是 | 免 Key 查询 `arxiv` / `wikipedia` / `crates` / `npm` / `pypi` / `github` |
| `research_pdf_inspect` | 是 | 纯 Rust 离线提取本地 PDF 元数据、页数与文本流检索 |
| `web_guidance_search` | 是 | 离线检索 18 篇现代 Web 平台标准指南（Baseline / 原生组件 / INP / A11y / CSP） |
| `web_guidance_get` | 是 | 按 ID 读取现代 Web 指南详情与可直接复用的代码片段 |
