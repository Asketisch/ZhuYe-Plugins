# edit-lens — Instant Post-Edit Diagnostics (pi-lens Style)

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by the widely installed `pi-lens`: after every `write` / `edit` a PostToolUse hook gives immediate feedback and injects only the diagnostics that are **new this time** — the same issue is never reported twice. Pure Rust, no language runtime required.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `edit-lens-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/edit-lens-v0.1.0/zhuye-plugin-edit-lens-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/edit-lens-v0.1.0/zhuye-plugin-edit-lens-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/edit-lens-v0.1.0/zhuye-plugin-edit-lens-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/edit-lens-v0.1.0/zhuye-plugin-edit-lens-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/edit-lens-v0.1.0/zhuye-plugin-edit-lens-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/edit-lens-v0.1.0/zhuye-plugin-edit-lens-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/edit-lens-v0.1.0/zhuye-plugin-edit-lens-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/edit-lens-v0.1.0/zhuye-plugin-edit-lens-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_edit_lens_plugin.sh
zhuye plugin install plugins/edit-lens --scope user
zhuye plugin enable edit-lens@inline
```

## What It Does

- **Built-in checks (always on, zero dependencies)**: missing final newline, trailing whitespace, mixed indentation, mixed line endings, unresolved merge-conflict markers, JSON / TOML syntax.
- **Tools the project already uses**: they only take part when the matching config exists — `prettier`, `biome`, `eslint`, `ruff check` / `ruff format`, `shellcheck`, `actionlint`, `taplo`, `rustfmt`. Executables are looked up only in `node_modules/.bin` or PATH and launched with fixed arguments, never through a shell.
- **Baseline dedup**: diagnostics are recorded in `.zhuye/lens/baseline.json`; an issue is reported again only after it has been fixed and reappears.
- **Bounded output**: the hook injects at most `max_diagnostics` entries (default 8) and summarises the rest.
- **Optional auto-format**: `auto_fix` is off by default; even when on, only formatters run — never a linter's autofix.

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `lens_check` | Write (only with `fix=true`) | Runs every diagnostic on one file and returns the full list |
| `lens_tools` | Yes | Detects the tools applicable to this project and available on this machine; runs nothing |
| `lens_baseline` | Write | `show` / `clear` / `forget` the diagnostic baseline |
| `lens_history` | Yes | Recent diagnostic history |

## What Gets Skipped

Files outside the workspace, lock files and minified artifacts (`*.min.js`, `*.map`, …), paths matched by `ignore_globs`, binary files, files over 2 MiB, and generated blobs with lines over 1 MiB. External tools share one `timeout_secs` budget (6 s by default): a tool that overruns is terminated and recorded as skipped, and a missing tool never raises an error.

The hook only ever emits `allow` or `inject` and never blocks the host's write. Type checking (`tsc --noEmit`, `cargo check -q`) is off by default. The host gives the hook 10 seconds, so whatever `timeout_secs` is set to the hook spends at most 8 (the `lens_check` tool uses the full budget); the diagnostics logic is guarded against panics.
