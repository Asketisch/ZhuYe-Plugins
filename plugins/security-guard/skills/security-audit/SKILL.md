---
name: security-audit
description: 代码密钥泄露排查、Lockfile 依赖 CVE 漏洞审计、多语言 SAST-Lite 与 JWT/哈希检查技能。在提交代码前、审计第三方库或排查安全风险时使用。
triggers:
  - security
  - secret
  - cve
  - osv
  - sast
  - jwt
  - 安全审计
  - 漏洞扫描
---

# Security Guard 安全审计规范

1. **三路并行审计**：由于 `sec_scan_secrets`、`sec_audit_dependencies` 与 `sec_scan_sast` 均为只读并发工具，审计项目时可同时发起。
2. **禁止泄露原始密钥**：所有命中的凭据都会被工具自动打码，切勿要求用户或工具回显明文凭据；指导用户将密钥迁入环境变量或 ZhuYe `secret://<key>`。
3. **Hook 写入防护**：本插件在 `write`/`edit` 时通过 `zhuye-sec-hook` 实时预警硬编码密钥，可在扩展配置将 `secret_guard_mode` 切换为 `block` 强制拦截。
