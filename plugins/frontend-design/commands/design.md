---
description: 界面设计流程：存设计计划、盘点设计令牌、审计可访问性 / 对比度 / 模板化信号，或计算一对颜色的对比度。参数：[plan|tokens|audit|contrast|rules] [路径或其他参数]
---

$ARGUMENTS

按第一个词分派，其余作为参数：

- `plan …`：没有参数时调用 `design_plan`（`action: "list"`）列出已有计划；给了 `save` 与内容时按给定的调色板 / 字体 / 原则保存。新建计划必须先有 `brief`；`self_review` 的 `generic_risk` 与 `changes` 两段都写了，计划才会变成 reviewed。
- `tokens [路径…]`：调用 `design_tokens` 盘点颜色、间距、圆角、字号与字体。路径留空时用 `.`；先看 `flags` 里的失控信号，再看 `near_duplicates`。
- `audit [路径…] [--plan <id>] [--groups a11y,contrast,tells,tokens,plan]`：调用 `design_audit`。先处理 `severity` 为 error 的发现，再看 warn；`tells` 分组是 info，逐条判断是有意为之还是顺手写出来的。`truncated` 为 true 说明还有没列出来的发现，缩小 `paths` 或提高 `max_findings` 再查。
- `contrast <文字色> <背景色>`：调用 `design_contrast`，汇报对比度、是否达到 AA / AAA，不达标时给出 `fix`。
- `rules`：调用 `design_rules` 列出全部规则。
- 都不像时，按「存计划 → 实现 → 审计」的完整流程走一遍：先读 `skills/frontend-design/SKILL.md`。

汇报时如实区分三类结果：计划状态（draft / reviewed / 没有计划）、审计计数（error / warn / info 各多少）以及被跳过的文件（`skipped` 与 `skipped_more`）。只读工具不会修改任何文件；`design_plan` 只写工作区里的 `.zhuye/design/plans/`。
