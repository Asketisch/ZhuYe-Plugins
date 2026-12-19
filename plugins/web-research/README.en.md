# web-research — Keyless Multi-Source Web Research & Modern Web Guidance

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by `pi-web-access` and `modern-web-guidance` from the `pi.dev` catalog, this pure-Rust, zero-API-key plugin provides SSRF-guarded article extraction with TTL caching, RSS/Atom/Sitemap/`llms.txt` parsing, YouTube caption extraction, structured entity lookups (arXiv, Wikipedia, crates.io, npm, PyPI, GitHub), pure-Rust local PDF inspection, and an offline catalog of modern web platform best practices.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `web-research-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/web-research-v0.1.0/zhuye-plugin-web-research-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/web-research-v0.1.0/zhuye-plugin-web-research-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/web-research-v0.1.0/zhuye-plugin-web-research-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/web-research-v0.1.0/zhuye-plugin-web-research-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/web-research-v0.1.0/zhuye-plugin-web-research-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/web-research-v0.1.0/zhuye-plugin-web-research-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/web-research-v0.1.0/zhuye-plugin-web-research-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/web-research-v0.1.0/zhuye-plugin-web-research-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_web_research_plugin.sh
zhuye plugin install plugins/web-research --scope user
zhuye plugin enable web-research@inline
```

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `research_fetch_clean` | Yes | SSRF-guarded, DNS-pinned, TTL-cached clean HTML→Markdown extraction |
| `research_feed` | Yes | Parses RSS 2.0, Atom, XML Sitemaps, and `llms.txt` |
| `research_youtube_transcript` | Yes | Extracts public YouTube timedtext caption tracks without `yt-dlp` |
| `research_lookup_entity` | Yes | Keyless structured lookups across `arxiv`, `wikipedia`, `crates`, `npm`, `pypi`, and `github` |
| `research_pdf_inspect` | Yes | Pure-Rust offline PDF metadata, page count, and stream search |
| `web_guidance_search` | Yes | Offline search across 18 modern web platform guides |
| `web_guidance_get` | Yes | Fetches a specific guide with legacy anti-patterns and modern snippets |
