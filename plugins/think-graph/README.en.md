# think-graph — Structured Reasoning Scratchpad & Revision Graph

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by `@modelcontextprotocol/server-sequential-thinking`, `think-graph` persists multi-step reasoning sessions with hypotheses, evidence, alternative branches, immutable `revises_id` audit chains, Mermaid flowcharts, and compact summaries.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `think-graph-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/think-graph-v0.1.0/zhuye-plugin-think-graph-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/think-graph-v0.1.0/zhuye-plugin-think-graph-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/think-graph-v0.1.0/zhuye-plugin-think-graph-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/think-graph-v0.1.0/zhuye-plugin-think-graph-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/think-graph-v0.1.0/zhuye-plugin-think-graph-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/think-graph-v0.1.0/zhuye-plugin-think-graph-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/think-graph-v0.1.0/zhuye-plugin-think-graph-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/think-graph-v0.1.0/zhuye-plugin-think-graph-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_think_graph_plugin.sh
zhuye plugin install plugins/think-graph --scope user
zhuye plugin enable think-graph@inline
```

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `think_step` / `think_branch` / `think_revise` | No | Append steps, fork branches, and add lineage-preserving revisions |
| `think_tree` / `think_summarize` | Yes | Export Markdown/Mermaid/JSON graphs and convergence summaries |
| `think_clear` | No (destructive) | Delete a persisted reasoning session |
