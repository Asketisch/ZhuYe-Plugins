# free-search — Keyless Multi-Engine Meta-Search Plugin

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by top-downloaded `dsh-free-search` (267K/30d) and `dsh-union-search` (310K/30d), `free-search` aggregates DuckDuckGo, Bing, HackerNews, StackOverflow, and Wikipedia with RRF (k=60) rank fusion and local TTL caching—no API keys required.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `free-search-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/free-search-v0.1.0/zhuye-plugin-free-search-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/free-search-v0.1.0/zhuye-plugin-free-search-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/free-search-v0.1.0/zhuye-plugin-free-search-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/free-search-v0.1.0/zhuye-plugin-free-search-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/free-search-v0.1.0/zhuye-plugin-free-search-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/free-search-v0.1.0/zhuye-plugin-free-search-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/free-search-v0.1.0/zhuye-plugin-free-search-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/free-search-v0.1.0/zhuye-plugin-free-search-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_free_search_plugin.sh
zhuye plugin install plugins/free-search --scope user
zhuye plugin enable free-search@inline
```

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `free_search` | Yes | Keyless multi-engine search with RRF fusion and caching |
| `free_search_news` | Yes | Recent tech stories from HackerNews ordered by date |
| `free_search_engines` | Yes | Lists active engines and cache settings |
