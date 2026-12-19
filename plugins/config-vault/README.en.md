# config-vault — Config Snapshots, Redacted Export & Health Doctor

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by `dsh-config-manager`, `dsh-undo-savepoint`, and `dsh-plugin-health`, `config-vault` provides SHA-256 timestamped snapshots, redacted diffs, savepoint-guarded restores, portable secret-redacted export bundles, and a `$ZHUYE_HOME` health doctor.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `config-vault-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/config-vault-v0.1.0/zhuye-plugin-config-vault-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/config-vault-v0.1.0/zhuye-plugin-config-vault-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/config-vault-v0.1.0/zhuye-plugin-config-vault-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/config-vault-v0.1.0/zhuye-plugin-config-vault-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/config-vault-v0.1.0/zhuye-plugin-config-vault-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/config-vault-v0.1.0/zhuye-plugin-config-vault-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/config-vault-v0.1.0/zhuye-plugin-config-vault-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/config-vault-v0.1.0/zhuye-plugin-config-vault-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_config_vault_plugin.sh
zhuye plugin install plugins/config-vault --scope user
zhuye plugin enable config-vault@inline
```

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `cfg_snapshot_create` | No | Creates a timestamped config snapshot with SHA-256 manifest |
| `cfg_snapshot_list` / `cfg_snapshot_diff` | Yes | Lists snapshots and renders secret-redacted line diffs |
| `cfg_snapshot_restore` | No | Restores a snapshot (gated by `allow_restore`, creates `pre-restore` savepoint) |
| `cfg_export_bundle` | No | Exports a portable JSON bundle with secrets masked as `***REDACTED***` |
| `cfg_doctor` | Yes | Checks TOML/JSON syntax, loose Unix permissions, broken symlinks & disk usage |
