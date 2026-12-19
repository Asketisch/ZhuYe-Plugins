# repo-pack — Repomix-Style Repository Context Packer

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by `repomix` and `mcp-git-ingest`, `repo-pack` bundles repositories into secret-masked, binary-free, token-budgeted Markdown/XML/JSON context packages with optional comment/blank compression and pagination.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `repo-pack-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-pack-v0.1.0/zhuye-plugin-repo-pack-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-pack-v0.1.0/zhuye-plugin-repo-pack-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-pack-v0.1.0/zhuye-plugin-repo-pack-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-pack-v0.1.0/zhuye-plugin-repo-pack-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-pack-v0.1.0/zhuye-plugin-repo-pack-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-pack-v0.1.0/zhuye-plugin-repo-pack-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-pack-v0.1.0/zhuye-plugin-repo-pack-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-pack-v0.1.0/zhuye-plugin-repo-pack-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_repo_pack_plugin.sh
zhuye plugin install plugins/repo-pack --scope user
zhuye plugin enable repo-pack@inline
```

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `pack_estimate_tokens` | Yes | Estimates per-file and total tokens without dumping code |
| `pack_tree` | Yes | Renders a compact filtered repository tree |
| `pack_repository` | R/W | Packs files into XML/Markdown/JSON with redaction & pagination |
