# docs-lookup — Context7-Style Live Library Documentation Plugin

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by `Context7` (66k★, top-10 global MCP server), `docs-lookup` fetches version-accurate documentation from MDN, crates.io/docs.rs, npm, PyPI, GitHub, and `/llms.txt` with topic-focused extraction and local TTL caching (optional Context7 API key supported).

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `docs-lookup-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/docs-lookup-v0.1.0/zhuye-plugin-docs-lookup-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/docs-lookup-v0.1.0/zhuye-plugin-docs-lookup-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/docs-lookup-v0.1.0/zhuye-plugin-docs-lookup-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/docs-lookup-v0.1.0/zhuye-plugin-docs-lookup-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/docs-lookup-v0.1.0/zhuye-plugin-docs-lookup-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/docs-lookup-v0.1.0/zhuye-plugin-docs-lookup-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/docs-lookup-v0.1.0/zhuye-plugin-docs-lookup-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/docs-lookup-v0.1.0/zhuye-plugin-docs-lookup-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_docs_lookup_plugin.sh
zhuye plugin install plugins/docs-lookup --scope user
zhuye plugin enable docs-lookup@inline
```

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `docs_resolve_library` | Yes | Resolves canonical docs/versions across crates.io, npm, PyPI, MDN & Context7 |
| `docs_fetch_library` | Yes | Fetches README/docs and extracts sections matching `topic` |
| `docs_search_mdn` | Yes | Searches MDN Web Docs API directly |
| `docs_fetch_llms_txt` | Yes | Fetches and filters `/llms.txt` or `/llms-full.txt` |
