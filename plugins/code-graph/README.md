# code-graph —— 持久化 SQLite 增量代码知识图谱插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

灵感源自 `dsh.so` 生态热门工具 `@xinhun1994/dsh-codegraph`、`colbymchenry/codegraph` 与 `GitNexus`，使用纯 Rust + SQLite（WAL + SHA-256 增量）构建多语言（Rust/TS/JS/Python/Go）调用图谱，重构前单次查询即可掌握符号定义、调用链与 BFS 爆炸半径。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `code-graph-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-graph-v0.1.0/zhuye-plugin-code-graph-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-graph-v0.1.0/zhuye-plugin-code-graph-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-graph-v0.1.0/zhuye-plugin-code-graph-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-graph-v0.1.0/zhuye-plugin-code-graph-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-graph-v0.1.0/zhuye-plugin-code-graph-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-graph-v0.1.0/zhuye-plugin-code-graph-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-graph-v0.1.0/zhuye-plugin-code-graph-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-graph-v0.1.0/zhuye-plugin-code-graph-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_code_graph_plugin.sh
zhuye plugin install plugins/code-graph --scope user
zhuye plugin enable code-graph@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `cg_index` | 否 | 按 SHA-256 增量索引仓库并持久化至 SQLite |
| `cg_query_symbol` | 是 | 一次返回定义、签名、callers 与 callees |
| `cg_impact` | 是 | 反向 BFS 影响面/爆炸半径分析 |
| `cg_trace_path` | 是 | BFS 查找两符号间的最短调用路径 |
| `cg_hotspots` | 是 | 识别高入度核心枢纽与疑似未引用孤立符号 |
| `cg_stats` | 是 | 查看图谱规模与语言分布 |
