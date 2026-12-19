# diagram-studio — Pure-Rust SVG Charts, Architecture Graphs & Mermaid Validator

<p align="center">  <a href="README.md">中文</a> · <b>English</b>  </p>

Zero-dependency vector visualization plugin for ZhuYe-Desktop and CLI: themed SVG charts, layered architecture graphs, workspace dependency graphing, and strict Mermaid validation/repair.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `diagram-studio-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/diagram-studio-v0.1.0/zhuye-plugin-diagram-studio-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/diagram-studio-v0.1.0/zhuye-plugin-diagram-studio-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/diagram-studio-v0.1.0/zhuye-plugin-diagram-studio-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/diagram-studio-v0.1.0/zhuye-plugin-diagram-studio-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/diagram-studio-v0.1.0/zhuye-plugin-diagram-studio-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/diagram-studio-v0.1.0/zhuye-plugin-diagram-studio-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/diagram-studio-v0.1.0/zhuye-plugin-diagram-studio-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/diagram-studio-v0.1.0/zhuye-plugin-diagram-studio-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_diagram_studio_plugin.sh
zhuye plugin install plugins/diagram-studio --scope user
zhuye plugin enable diagram-studio@inline
```

## Exposed MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `diagram_validate_mermaid` | Yes | Validate and auto-repair Mermaid syntax (unquoted brackets, HTML tags, unclosed blocks) |
| `diagram_chart_svg` | No | Render themed SVG charts (`bar`/`grouped_bar`/`stacked_bar`/`line`/`area`/`scatter`/`pie`/`donut`/`heatmap`/`gantt`) |
| `diagram_arch_svg` | No | Auto-layered architecture box-and-arrow SVG renderer |
| `diagram_repo_graph` | Yes | Scan workspace manifests to emit Mermaid and SVG dependency graphs |
