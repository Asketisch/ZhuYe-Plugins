# repo-insights — Zero-Config Codebase Telemetry & Safe Codemod Workbench

<p align="center">  <a href="README.md">中文</a> · <b>English</b>  </p>

Provides language breakdown statistics, zero-LSP multi-language symbol outlines, Git churn hotspot rankings, technical debt / oversized file auditing, diff risk scoring, and backup-protected regex codemods for ZhuYe CLI and ZhuYe-Desktop.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `repo-insights-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-insights-v0.1.0/zhuye-plugin-repo-insights-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-insights-v0.1.0/zhuye-plugin-repo-insights-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-insights-v0.1.0/zhuye-plugin-repo-insights-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-insights-v0.1.0/zhuye-plugin-repo-insights-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-insights-v0.1.0/zhuye-plugin-repo-insights-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-insights-v0.1.0/zhuye-plugin-repo-insights-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-insights-v0.1.0/zhuye-plugin-repo-insights-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-insights-v0.1.0/zhuye-plugin-repo-insights-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build From Source

```bash
./scripts/build_repo_insights_plugin.sh
zhuye plugin install plugins/repo-insights --scope user
zhuye plugin enable repo-insights@inline
```

## Exposed MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `repo_overview` | Yes | Summarize languages, SLOC/comments/blanks, build manifests, and largest files |
| `repo_outline` | Yes | Extract Rust/TS/JS/Python/Go/Markdown/TOML symbol outlines with line numbers |
| `repo_hotspots` | Yes | Combine Git churn frequency with line count to rank maintenance hotspots |
| `repo_tech_debt` | Yes | Scan `TODO/FIXME/HACK/XXX/SAFETY` markers and oversized files above budget |
| `repo_diff_risk` | Yes | Score workspace/branch diff risk domains and test companion coverage |
| `repo_codemod` | No | Regex batch refactoring; defaults to `dry_run = true` preview and writes backups to `$ZHUYE_HOME/repo-insights/backups/<YYYYMMDDTHHMMSS>-<uuid8>/` |
