# code-graph — Persistent SQLite Incremental Code Knowledge Graph

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by `@xinhun1994/dsh-codegraph`, `codegraph`, and `GitNexus`, this pure-Rust plugin maintains an incremental SQLite call graph across Rust, TS/JS, Python, and Go for one-shot symbol lookup, BFS blast-radius analysis, shortest call-path tracing, and architectural hotspot discovery.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `code-graph-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-graph-v0.1.0/zhuye-plugin-code-graph-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-graph-v0.1.0/zhuye-plugin-code-graph-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-graph-v0.1.0/zhuye-plugin-code-graph-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-graph-v0.1.0/zhuye-plugin-code-graph-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-graph-v0.1.0/zhuye-plugin-code-graph-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-graph-v0.1.0/zhuye-plugin-code-graph-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-graph-v0.1.0/zhuye-plugin-code-graph-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-graph-v0.1.0/zhuye-plugin-code-graph-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_code_graph_plugin.sh
zhuye plugin install plugins/code-graph --scope user
zhuye plugin enable code-graph@inline
```

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `cg_index` | No | Incrementally indexes source files using SHA-256 skip checks |
| `cg_query_symbol` | Yes | Returns definition, signature, callers, and callees in one call |
| `cg_impact` | Yes | Reverse BFS blast-radius analysis up to N hops |
| `cg_trace_path` | Yes | Finds shortest BFS call path between two symbols |
| `cg_hotspots` | Yes | Identifies high fan-in hubs and potentially unreferenced symbols |
| `cg_stats` | Yes | Reports graph size and language breakdown |
