---
description: 开发流程：为当前任务开需求访谈（按任务类型的维度清单逐条问清）并出需求简报，或在会话收尾时生成交接文档。参数：[start|status|brief|note|handoff|list] [主题或其他参数]
---

$ARGUMENTS

按第一个词分派，其余作为参数：

- `start <feature|bugfix|refactor|spike> <标题>`：调用 `flow_start`，把 `next_questions` 逐条问给用户——一次只问一个。没有给类型时按用户描述判断：新能力是 feature，修已有问题是 bugfix，不改行为的整理是 refactor，为了拿结论的尝试是 spike。
- `status [主题]`：调用 `flow_status`。不给主题时列出全部主题；给了就汇报还差哪些维度、几个阻塞性问题没答、推迟过哪些假设。
- `brief <主题>`：调用 `flow_brief`。被拒绝说明访谈还没就绪，把 `ready_blockers` 原样告诉用户并继续问，不要改传 `require_ready=false` 来绕过。
- `note <主题> <context|progress|done|blocked|decision|next> <内容>`：调用 `flow_note`。`done` 必须带证据（通过的命令或真实存在的代码位置），没有证据就记 `progress`。
- `handoff <主题>`：调用 `flow_handoff`。`issues` 非空时先补齐（通常是缺下一步）再生成；把 `markdown` 原文交给用户。
- `list`：调用 `flow_status`（不带主题）。
- 都不像时，按「开主题 → 逐条问答 → 就绪后出简报」的完整流程走一遍：先读 `skills/dev-flow/SKILL.md`。

每次问答回来都要 `flow_record`，包括用户没答上来的（只记问题，留成 open）。被拒绝的含糊回答要原样转达，不要替用户做决定。汇报时区分「有证据的完成」「做了没验证」和「推迟的假设」，不要混在一起说。
