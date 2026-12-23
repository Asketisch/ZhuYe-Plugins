# session-scope — Per-Session Workspace Boundary & Read-Only Guard

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by `@xarleyn/dsh-session-scope` on `dsh.so`, `session-scope` enforces workspace boundaries, extra-root allowlists, read-only directory globs, and deny globs via `PreToolUse` hooks.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `session-scope-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-scope-v0.1.0/zhuye-plugin-session-scope-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-scope-v0.1.0/zhuye-plugin-session-scope-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-scope-v0.1.0/zhuye-plugin-session-scope-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-scope-v0.1.0/zhuye-plugin-session-scope-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-scope-v0.1.0/zhuye-plugin-session-scope-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-scope-v0.1.0/zhuye-plugin-session-scope-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-scope-v0.1.0/zhuye-plugin-session-scope-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-scope-v0.1.0/zhuye-plugin-session-scope-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_session_scope_plugin.sh
zhuye plugin install plugins/session-scope --scope user
zhuye plugin enable session-scope@inline
```

## MCP Tools & Hook

| Tool / Hook | Read-Only | Description |
|---|---|---|
| `PreToolUse` (`zhuye-scope-hook`) | — | Guards `read`, `write`, `edit`, `delete`, `notebook_edit`, `grep`, and `glob` |
| `scope_status` / `scope_check_path` | Yes | Inspects active scope rules and dry-run checks paths |
| `scope_init_policy` | No | Initializes `.zhuye/scope.json` template |
| `scope_audit_summary` | Yes | Summarizes blocked out-of-scope events from `$ZHUYE_HOME/session-scope/audit.jsonl` |

## Security Boundaries

- Under the default `mode = "enforce"`, the hook **fails closed**: malformed/empty event payloads, missing path arguments, missing/invalid `/ctx/workspace`, corrupt `ZHUYE_PLUGIN_CONFIG_JSON`, and invalid globs all return `deny`.
- This plugin guards only the file tools registered in `hooks.json` (`read`, `write`, `edit`, `delete`, `notebook_edit`, `grep`, `glob`). It does **not** constrain built-in `bash`, the standalone `shell` MCP plugin, or other unmatched MCP tools — rely on host approvals and `env_clear` isolation for command execution tools.
