---
name: spec-driven-review
description: 规格驱动开发（SDD）、ADR 架构决策沉淀、Plannotator 风格计划/Diff 批注审阅与 Ponytail 极简工程重构纪律。在规划复杂功能、多轮审阅方案或收尾精简代码时使用。
triggers:
  - spec
  - sdd
  - adr
  - annotate
  - plannotator
  - simplify
  - ponytail
  - 规格
  - 批注
  - 简化重构
---

# Spec-Driven & Minimalist Review 规范

1. **先规格再动手**：涉及跨模块或高风险变更时，用 `spec_create` 落地 `REQ-*`、`Non-Goals` 与可验证验收标准，确保每条需求均被 `T-*` 任务覆盖（`uncovered_requirements == []`）。
2. **批注闭环**：人工或 Advisor 提出的改动意见统一经 `review_annotate` 锚定到文件/行号；开工修订前运行 `review_export_feedback`，落实后再 `review_resolve_annotation`。
3. **极简工程纪律**：实现完毕后跑 `review_simplify_audit`，删除无用封装、调试残留与吞错写法，避免超出需求范围的过度工程。
