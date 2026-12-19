# data-workbench — Local SQLite & Tabular SQL Analytics Workbench

<p align="center">  <a href="README.md">中文</a> · <b>English</b>  </p>

Zero-dependency SQLite workbench and in-memory SQL analytics engine over CSV/TSV/JSONL/JSON files for ZhuYe CLI and ZhuYe-Desktop.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `data-workbench-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/data-workbench-v0.1.0/zhuye-plugin-data-workbench-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/data-workbench-v0.1.0/zhuye-plugin-data-workbench-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/data-workbench-v0.1.0/zhuye-plugin-data-workbench-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/data-workbench-v0.1.0/zhuye-plugin-data-workbench-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/data-workbench-v0.1.0/zhuye-plugin-data-workbench-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/data-workbench-v0.1.0/zhuye-plugin-data-workbench-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/data-workbench-v0.1.0/zhuye-plugin-data-workbench-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/data-workbench-v0.1.0/zhuye-plugin-data-workbench-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_data_workbench_plugin.sh
zhuye plugin install plugins/data-workbench --scope user
zhuye plugin enable data-workbench@inline
```

## Exposed MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `data_sqlite_inspect` | Yes | Inspect SQLite tables, columns, FKs, indexes, views, triggers, and integrity |
| `data_sqlite_query` | Yes | Read-only parameterized SQL queries (`markdown` / `json` / `csv`) |
| `data_sqlite_exec` | No | Transactional write/DDL SQL (gated by `allow_writes = true`, default `false`) |
| `data_sqlite_diff` | Yes | Schema and row-count diff between two SQLite databases |
| `data_query_file` | Yes | Run full SQL (`JOIN`, `GROUP BY`, window funcs) directly on CSV/TSV/JSONL/JSON files |
| `data_profile_file` | Yes | Column types, nulls, distinct counts, numeric stats, and top values |
| `data_convert` | No | Convert between `csv`, `tsv`, `jsonl`, `json`, `markdown` or export SQLite tables |
