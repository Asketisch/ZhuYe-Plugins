# agent-swarm — Subagent Orchestration Layer (pi-subagents Style)

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by the widely installed `pi-subagents` / `pi-dynamic-workflows` / `pi-goal-x` family, `agent-swarm` adds three things on top of the host's native subagents: ready-to-hand-over role briefs, a validated report ledger, and a merge step that folds several reviews into one consensus digest with evidence verification. State lives as JSON in the workspace; no model API is involved.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `agent-swarm-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/agent-swarm-v0.1.0/zhuye-plugin-agent-swarm-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/agent-swarm-v0.1.0/zhuye-plugin-agent-swarm-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/agent-swarm-v0.1.0/zhuye-plugin-agent-swarm-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/agent-swarm-v0.1.0/zhuye-plugin-agent-swarm-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/agent-swarm-v0.1.0/zhuye-plugin-agent-swarm-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/agent-swarm-v0.1.0/zhuye-plugin-agent-swarm-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/agent-swarm-v0.1.0/zhuye-plugin-agent-swarm-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/agent-swarm-v0.1.0/zhuye-plugin-agent-swarm-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_agent_swarm_plugin.sh
zhuye plugin install plugins/agent-swarm --scope user
zhuye plugin enable agent-swarm@inline
```

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `swarm_run_create` | Write | Creates a run: `review` / `fanout` / `pipeline`; idempotent per id |
| `swarm_brief_add` | Write | Writes a brief for `scout` / `reviewer` / `researcher` / `oracle` / `implementer` / `advisor`, returning the full prompt and report path |
| `swarm_report_submit` | Write | Validates the report header (`status`, `findings[]`) and archives it; inline or by file path |
| `swarm_merge` | Write | Cross-report dedup: consensus (raised by N/M), preserved disagreements, single-source items, incomplete reports, plus a bounded Markdown digest |
| `swarm_verify` | Write | Checks each claim's evidence (command + exit code, or an existing file + line) and lists unverified ones |
| `swarm_status` / `swarm_list` | Yes | Progress of one run and the list of all runs |

## Conventions

- State directory: `.zhuye/swarm/runs/<run_id>/` (`run.json`, `reports/<id>.json`, `merge.json`, `verification.json`).
- Concurrency: pending briefs are capped by `max_parallel`; submitting a report frees a slot. In `pipeline` mode the next stage waits for the previous one.
- Merging relies on `path` + line proximity + title word overlap; single-source items need a second look and disagreements are never flattened.
- `swarm_verify` only checks that evidence is present and files exist; it never runs commands.
