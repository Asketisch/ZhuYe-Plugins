# safety-net — PreToolUse Guardrail for Destructive Commands & Secret Reads

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by `cc-safety-net` from the `pi.dev` ecosystem, `safety-net` complements `security-guard` (write-side secret scanning) by guarding `bash`, `delete`, and `read` tool calls before execution using a structured shell parser, safe-alternative hints, and audit logging.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `safety-net-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/safety-net-v0.1.0/zhuye-plugin-safety-net-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/safety-net-v0.1.0/zhuye-plugin-safety-net-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/safety-net-v0.1.0/zhuye-plugin-safety-net-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/safety-net-v0.1.0/zhuye-plugin-safety-net-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/safety-net-v0.1.0/zhuye-plugin-safety-net-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/safety-net-v0.1.0/zhuye-plugin-safety-net-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/safety-net-v0.1.0/zhuye-plugin-safety-net-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/safety-net-v0.1.0/zhuye-plugin-safety-net-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_safety_net_plugin.sh
zhuye plugin install plugins/safety-net --scope user
zhuye plugin enable safety-net@inline
```

## MCP Tools & Hook

| Tool / Hook | Read-Only | Description |
|---|---|---|
| `safety_check_command` | Yes | Structurally parses chained/wrapped shell commands (`sudo`, `env`, `sh -c`, `$(...)`) and reports triggered rules & safe alternatives |
| `safety_check_path` | Yes | Checks whether a path targets sensitive credential files (`.env`, SSH keys, cloud creds) or protected system/repo paths |
| `safety_list_rules` | Yes | Lists active built-in rules, severities, and effective plugin configuration |
| `safety_audit_summary` | Yes | Summarizes recent blocked/warned tool events from `$ZHUYE_HOME/safety-net/audit.jsonl` |
| `PreToolUse` (`zhuye-safety-hook`) | — | Guards `bash`, `delete`, and `read` (`standard` / `strict` / `warn` / `off` modes) |
