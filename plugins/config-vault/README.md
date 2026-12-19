# config-vault —— 配置快照、脱敏导出与健康体检医生插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

灵感源自 `dsh.so` 与 `dshmarket.com` 上的配置备份与健康检查类插件（`dsh-config-manager` / `dsh-undo-savepoint` / `dsh-plugin-health`），提供 `$ZHUYE_HOME` 配置文件快照、脱敏 Diff、安全回滚保存点、脱敏迁移包导出与语法/权限/软链体检。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `config-vault-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/config-vault-v0.1.0/zhuye-plugin-config-vault-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/config-vault-v0.1.0/zhuye-plugin-config-vault-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/config-vault-v0.1.0/zhuye-plugin-config-vault-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/config-vault-v0.1.0/zhuye-plugin-config-vault-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/config-vault-v0.1.0/zhuye-plugin-config-vault-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/config-vault-v0.1.0/zhuye-plugin-config-vault-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/config-vault-v0.1.0/zhuye-plugin-config-vault-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/config-vault-v0.1.0/zhuye-plugin-config-vault-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_config_vault_plugin.sh
zhuye plugin install plugins/config-vault --scope user
zhuye plugin enable config-vault@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `cfg_snapshot_create` | 否 | 创建带 SHA-256 清单的时间戳配置快照 |
| `cfg_snapshot_list` / `cfg_snapshot_diff` | 是 | 列出快照并输出自动脱敏的行级 Diff |
| `cfg_snapshot_restore` | 否 | 受 `allow_restore` 门控的安全回滚（自动创建 `pre-restore` 保存点） |
| `cfg_export_bundle` | 否 | 导出自动脱敏（`***REDACTED***`）的便携配置 JSON 包 |
| `cfg_doctor` | 是 | 体检 TOML/JSON 语法、Unix 权限过宽告警、失效软链与目录体积 |
