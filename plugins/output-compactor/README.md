# output-compactor —— 工具输出智能压缩与 SQLite FTS5 检索沙箱

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

融合 `pi.dev` 生态排名靠前的 `billion-context`、`context-mode` 与 `pi-rtk-optimizer` 思路，为 **ZhuYe CLI 与 ZhuYe-Desktop** 提供纯 Rust 原生 `PostToolUse` 输出压缩（基于宿主原生 `rewrite_tool_output` 决策）+ 本地 SQLite FTS5（BM25）检索沙箱 + Token 节省账本。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `output-compactor-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/output-compactor-v0.1.0/zhuye-plugin-output-compactor-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/output-compactor-v0.1.0/zhuye-plugin-output-compactor-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/output-compactor-v0.1.0/zhuye-plugin-output-compactor-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/output-compactor-v0.1.0/zhuye-plugin-output-compactor-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/output-compactor-v0.1.0/zhuye-plugin-output-compactor-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/output-compactor-v0.1.0/zhuye-plugin-output-compactor-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/output-compactor-v0.1.0/zhuye-plugin-output-compactor-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/output-compactor-v0.1.0/zhuye-plugin-output-compactor-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_output_compactor_plugin.sh
zhuye plugin install plugins/output-compactor --scope user
zhuye plugin enable output-compactor@inline
```

## 暴露的 MCP 工具与 Hook

| 工具 / Hook | 只读 | 说明 |
|---|---|---|
| `PostToolUse` (`zhuye-compact-hook`) | — | 对 `bash` 冗长输出按类别压缩（`git status/diff/log`、`cargo test/build`、`pytest`、`rg/grep`、ANSI/`\r` 进度条），完整保留错误与汇总并将原文归档至 FTS5 |
| `ctx_compress_text` | 是 | 预览/应用多阶段压缩并查看节省比例 |
| `ctx_index_file` | 否 | 将大体积文件分块索引至 SQLite FTS5 |
| `ctx_search` | 是 | 在归档原文与索引文件上执行 BM25 检索与片段高亮 |
| `ctx_get_chunk` | 是 | 按行号区间读取归档文档原始完整行 |
| `ctx_list_docs` | 是 | 列出近期归档/索引文档 |
| `ctx_stats` | 是 | 查看累计节省字节/估算 Token 与分类统计 |
| `ctx_prune` | 否 | 清理指定 `doc_id` 或超过保留天数的归档 |
