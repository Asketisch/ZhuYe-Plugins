# session-insights — Session Trace Diagnostics & Context Docs Linter

<p align="center">  <a href="README.md">中文</a> · <b>English</b>  </p>

Brings observability and continuous improvement to ZhuYe CLI and ZhuYe-Desktop sessions: inspect recent local JSONL rollouts, pinpoint retry loops and oversized tool outputs, compile redacted engineering standup digests, export sanitized JSONL eval fixtures, and lint `AGENTS.md` / `SKILL.md` / `plugin.toml` health.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `session-insights-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-insights-v0.1.0/zhuye-plugin-session-insights-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-insights-v0.1.0/zhuye-plugin-session-insights-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-insights-v0.1.0/zhuye-plugin-session-insights-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-insights-v0.1.0/zhuye-plugin-session-insights-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-insights-v0.1.0/zhuye-plugin-session-insights-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-insights-v0.1.0/zhuye-plugin-session-insights-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-insights-v0.1.0/zhuye-plugin-session-insights-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-insights-v0.1.0/zhuye-plugin-session-insights-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build From Source

```bash
./scripts/build_session_insights_plugin.sh
zhuye plugin install plugins/session-insights --scope user
zhuye plugin enable session-insights@inline
```

## Exposed MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `session_list_recent` | Yes | Scan recent local JSONL traces, turn counts, and tool error tallies |
| `session_waste_analyze` | Yes | Flag consecutive retry loops, error-prone tools, and >16KiB payloads |
| `session_standup_digest` | Yes | Summarize recent workspace activity into a redacted engineering digest |
| `session_lint_context_docs` | Yes | Validate `AGENTS.md` / `SKILL.md` / `plugin.toml` links, budgets, and parity |
| `session_export_eval_cases` | No | Extract sanitized Q&A pairs into `.jsonl` evaluation fixtures |
