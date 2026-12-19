# patch-apply — Atomic Multi-File Unified Diff Patch Engine

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by `drscrewdriver/dsh-patch-edit-plus` (84K/30d), `patch-apply` applies multi-file unified diffs atomically (all-or-nothing): every hunk is validated in memory with fuzzy line-offset matching before any file is written, with `.bak` backups and workspace confinement.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `patch-apply-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/patch-apply-v0.1.0/zhuye-plugin-patch-apply-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/patch-apply-v0.1.0/zhuye-plugin-patch-apply-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/patch-apply-v0.1.0/zhuye-plugin-patch-apply-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/patch-apply-v0.1.0/zhuye-plugin-patch-apply-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/patch-apply-v0.1.0/zhuye-plugin-patch-apply-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/patch-apply-v0.1.0/zhuye-plugin-patch-apply-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/patch-apply-v0.1.0/zhuye-plugin-patch-apply-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/patch-apply-v0.1.0/zhuye-plugin-patch-apply-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_patch_apply_plugin.sh
zhuye plugin install plugins/patch-apply --scope user
zhuye plugin enable patch-apply@inline
```

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `patch_validate` | Yes | Validates unified diff syntax and hunk counts |
| `patch_preview` | Yes | Dry-runs all hunks against disk without writing |
| `patch_apply` | No | Applies all files atomically with `.bak` backups |
