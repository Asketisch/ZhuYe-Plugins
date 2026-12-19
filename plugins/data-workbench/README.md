# data-workbench —— SQLite 与结构化数据分析工作台

<p align="center">  <b>中文</b> · <a href="README.en.md">English</a>  </p>

基于内置 `rusqlite`（SQLite 3 + FTS5 + JSON1）与纯 Rust RFC 4180 表格引擎，为 ZhuYe CLI 与 ZhuYe-Desktop 提供零外部依赖的本地数据库检查、CSV/TSV/JSONL 内存 SQL 分析、列统计画像与格式互转能力。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `data-workbench-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/data-workbench-v0.1.0/zhuye-plugin-data-workbench-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/data-workbench-v0.1.0/zhuye-plugin-data-workbench-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/data-workbench-v0.1.0/zhuye-plugin-data-workbench-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/data-workbench-v0.1.0/zhuye-plugin-data-workbench-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/data-workbench-v0.1.0/zhuye-plugin-data-workbench-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/data-workbench-v0.1.0/zhuye-plugin-data-workbench-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/data-workbench-v0.1.0/zhuye-plugin-data-workbench-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/data-workbench-v0.1.0/zhuye-plugin-data-workbench-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_data_workbench_plugin.sh
zhuye plugin install plugins/data-workbench --scope user
zhuye plugin enable data-workbench@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `data_sqlite_inspect` | 是 | 列举 SQLite 表、列、主键、外键、索引、视图、触发器与页统计 |
| `data_sqlite_query` | 是 | 强制只读连接与参数化 SQL 查询（支持 Markdown/JSON/CSV） |
| `data_sqlite_exec` | 否 | 事务级写/DDL 操作（默认关闭，需 `allow_writes = true`） |
| `data_sqlite_diff` | 是 | 对比两个 SQLite 数据库表/列/行数差异 |
| `data_query_file` | 是 | 将 CSV/TSV/JSONL/JSON 载入内存 SQLite 执行完整 SQL（含多表 JOIN） |
| `data_profile_file` | 是 | 计算列类型、空值率、基数、均值/中位数与 Top-K 值 |
| `data_convert` | 否 | CSV / TSV / JSONL / JSON / Markdown 互转或 SQLite 导出 |
