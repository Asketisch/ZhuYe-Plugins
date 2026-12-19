---
name: config-vault
description: 修改核心配置前先创建保存点、排障配置语法与权限异常，或导出不含明文密钥的可迁移配置包。
triggers:
  - config backup
  - snapshot
  - doctor
  - rollback config
  - 配置备份
  - 配置体检
  - 保存点
---

# Config Vault 操作规范

1. **大改前先存档**：批量调整 `config.toml`、`permissions.toml` 或 `mcp.json` 前先调 `cfg_snapshot_create`。
2. **外发必脱敏**：共享或归档配置一律使用 `cfg_export_bundle`，避免泄露明文密钥。
