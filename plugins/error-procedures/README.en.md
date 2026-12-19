# error-procedures — On-Demand Error Experience Cards Plugin

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by `@fubai-fenzhi/dsh-procedures` on `dsh.so`, `error-procedures` keeps zero standing context overhead and injects concise one-line fix hints only when `PostToolUseFailure` or a failing `bash` output matches a card (20 built-in cards plus project/global Markdown cards).

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `error-procedures-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/error-procedures-v0.1.0/zhuye-plugin-error-procedures-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/error-procedures-v0.1.0/zhuye-plugin-error-procedures-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/error-procedures-v0.1.0/zhuye-plugin-error-procedures-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/error-procedures-v0.1.0/zhuye-plugin-error-procedures-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/error-procedures-v0.1.0/zhuye-plugin-error-procedures-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/error-procedures-v0.1.0/zhuye-plugin-error-procedures-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/error-procedures-v0.1.0/zhuye-plugin-error-procedures-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/error-procedures-v0.1.0/zhuye-plugin-error-procedures-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_error_procedures_plugin.sh
zhuye plugin install plugins/error-procedures --scope user
zhuye plugin enable error-procedures@inline
```

## MCP Tools & Hook

| Tool / Hook | Read-Only | Description |
|---|---|---|
| `PostToolUseFailure` / `PostToolUse(bash)` (`zhuye-proc-hook`) | — | Injects concise `[procedure:<id>]` hints only on matching tool errors |
| `proc_list` / `proc_search` / `proc_export` | Yes | Browse, search, and export active cards (project > global > built-in) |
| `proc_add` / `proc_record_feedback` / `proc_delete` | No | Create, upvote, and remove custom procedure cards |
