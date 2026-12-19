# openwiki —— 自动化增量代码库 Wiki 插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

灵感源自 `pi.dev` 生态热门项目 `openwiki`（`langchain-ai/openwiki`），零 LLM 强依赖、纯 Rust 扫描多语言仓库（Rust / TypeScript / JavaScript / Python / Go），增量维护 `.zhuye/wiki/` Markdown 文档、Mermaid 模块依赖图、环境变量索引、死链校验与 `AGENTS.md` 导航段。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `openwiki-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/openwiki-v0.1.0/zhuye-plugin-openwiki-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/openwiki-v0.1.0/zhuye-plugin-openwiki-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/openwiki-v0.1.0/zhuye-plugin-openwiki-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/openwiki-v0.1.0/zhuye-plugin-openwiki-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/openwiki-v0.1.0/zhuye-plugin-openwiki-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/openwiki-v0.1.0/zhuye-plugin-openwiki-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/openwiki-v0.1.0/zhuye-plugin-openwiki-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/openwiki-v0.1.0/zhuye-plugin-openwiki-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_openwiki_plugin.sh
zhuye plugin install plugins/openwiki --scope user
zhuye plugin enable openwiki@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `openwiki_sync` | 否 | 扫描并增量生成/更新 Wiki 页面（自动保留 `BEGIN:NOTES` 区块） |
| `openwiki_status` | 是 | 检查 `fresh` / `stale` / `missing` / `orphan` 与 Git HEAD 漂移 |
| `openwiki_verify` | 是 | 校验相对链接死链、孤儿页面与 Mermaid 节点标签引号规范 |
| `openwiki_query` | 是 | 中英文混合 Okapi BM25 检索 Wiki 内容 |
| `openwiki_read_page` | 是 | 读取指定 Wiki 页面全文 |
| `openwiki_update_notes` | 否 | 仅更新页面内的 `<!-- BEGIN:NOTES -->` 人工/Agent 叙述区 |
| `openwiki_export_agents_block` | 是 | 生成可粘贴进 `AGENTS.md` 的渐进导航段落 |
