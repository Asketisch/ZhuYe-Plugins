---
name: error-procedures
description: 排障遇到反复出现的报错时，检索或沉淀极简 1 行经验卡（`.zhuye/procedures/*.md`），平时零上下文占用、报错时按需触发。
triggers:
  - procedure
  - experience card
  - recurring error
  - 经验卡
  - 报错经验
  - 错题沉淀
---

# Error Procedures 使用规范

1. **只存可复用根因与一行修复法**：每次解决踩坑报错后，调用 `proc_add` 将精准正则 `pattern` 与 1 行 `hint` 写入 `.zhuye/procedures/`（项目专属）或 `global`（跨项目通用）。
2. **保持短小精准**：经验卡的价值在于“零常驻 Token + 报错瞬间直击要点”，避免把长篇手册塞进 `hint`。
3. **正反馈演进**：某张卡片确实帮上忙时调用 `proc_record_feedback(helpful=true)` 提高其排序权重。
