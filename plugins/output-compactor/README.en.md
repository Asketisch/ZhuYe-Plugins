# output-compactor — Tool Output Compaction & SQLite FTS5 Search Sandbox

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by `billion-context`, `context-mode`, and `pi-rtk-optimizer` from the `pi.dev` ecosystem, `output-compactor` combines a native `PostToolUse` (`rewrite_tool_output`) compaction pipeline with a local SQLite FTS5 (BM25) archive and token-savings ledger.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `output-compactor-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/output-compactor-v0.1.0/zhuye-plugin-output-compactor-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/output-compactor-v0.1.0/zhuye-plugin-output-compactor-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/output-compactor-v0.1.0/zhuye-plugin-output-compactor-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/output-compactor-v0.1.0/zhuye-plugin-output-compactor-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/output-compactor-v0.1.0/zhuye-plugin-output-compactor-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/output-compactor-v0.1.0/zhuye-plugin-output-compactor-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/output-compactor-v0.1.0/zhuye-plugin-output-compactor-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/output-compactor-v0.1.0/zhuye-plugin-output-compactor-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_output_compactor_plugin.sh
zhuye plugin install plugins/output-compactor --scope user
zhuye plugin enable output-compactor@inline
```

## MCP Tools & Hook

| Tool / Hook | Read-Only | Description |
|---|---|---|
| `PostToolUse` (`zhuye-compact-hook`) | — | Compacts noisy `bash` output (`git status/diff/log`, `cargo test/build`, `pytest`, `rg/grep`, ANSI/`\r`) while keeping errors/summaries and archiving raw output to FTS5 |
| `ctx_compress_text` | Yes | Previews compaction and token savings on arbitrary text |
| `ctx_index_file` | No | Chunks and indexes large local files into SQLite FTS5 |
| `ctx_search` | Yes | Runs BM25 full-text search with highlighted snippets |
| `ctx_get_chunk` | Yes | Retrieves exact line ranges from archived documents |
| `ctx_list_docs` | Yes | Lists recent archived/indexed documents |
| `ctx_stats` | Yes | Reports cumulative bytes/tokens saved by category |
| `ctx_prune` | No | Deletes a specific `doc_id` or records older than retention days |
