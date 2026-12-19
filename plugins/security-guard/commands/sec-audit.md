---
description: 对指定目录执行全面安全体检（密钥泄露 + 依赖 OSV CVE + SAST 静态扫描）。参数：[目标目录，默认 .]
---

请并行调用 `sec_scan_secrets`、`sec_audit_dependencies` 与 `sec_scan_sast` 对目标目录进行安全审计，然后按 Critical / High / Medium / Info 分级汇总结论与修复建议：

目标：$ARGUMENTS
