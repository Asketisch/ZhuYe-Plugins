# openwiki — Incremental Codebase Wiki & Architecture Map Plugin

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by `openwiki` on `pi.dev`, this pure-Rust MCP plugin incrementally generates and verifies a navigable `.zhuye/wiki/` documentation site with language metrics, public symbol indexes, Mermaid dependency graphs, cycle detection, env-var catalogs, BM25 search, and `AGENTS.md` navigation snippets—preserving human/agent notes across syncs.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `openwiki-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/openwiki-v0.1.0/zhuye-plugin-openwiki-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/openwiki-v0.1.0/zhuye-plugin-openwiki-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/openwiki-v0.1.0/zhuye-plugin-openwiki-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/openwiki-v0.1.0/zhuye-plugin-openwiki-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/openwiki-v0.1.0/zhuye-plugin-openwiki-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/openwiki-v0.1.0/zhuye-plugin-openwiki-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/openwiki-v0.1.0/zhuye-plugin-openwiki-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/openwiki-v0.1.0/zhuye-plugin-openwiki-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_openwiki_plugin.sh
zhuye plugin install plugins/openwiki --scope user
zhuye plugin enable openwiki@inline
```

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `openwiki_sync` | No | Incrementally generates/updates Wiki pages while preserving `BEGIN:NOTES` blocks |
| `openwiki_status` | Yes | Reports `fresh`, `stale`, `missing`, and `orphan` pages plus Git HEAD drift |
| `openwiki_verify` | Yes | Lints dead internal links, orphan pages, and Mermaid label quoting |
| `openwiki_query` | Yes | Mixed CJK/ASCII Okapi BM25 search across Wiki pages |
| `openwiki_read_page` | Yes | Reads a specific Wiki page confined to `wiki_dir` |
| `openwiki_update_notes` | No | Updates only the `<!-- BEGIN:NOTES -->` narrative block of a page |
| `openwiki_export_agents_block` | Yes | Generates a ready-to-paste `AGENTS.md` navigation snippet (read-only) |
