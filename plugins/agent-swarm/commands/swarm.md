---
description: 发起或查看一次子代理协作（review 多评审 / fanout 并行分工 / pipeline 分阶段 / status 看进度）。参数：模式 [主题]
---

按参数分派；未给参数时先调用 `swarm_list` 汇报最近的运行，再给出三种模式的用法。

$ARGUMENTS

- **`review <主题>`**：多评审。`swarm_run_create(pattern="review")` → 为每位评审各写一份 `swarm_brief_add(role="reviewer", instructions=…)` → 把返回的 `prompt` 原样交给子代理 → 收到报告后 `swarm_report_submit` → 全部交回后 `swarm_merge`，只读摘要里的共识与分歧。
- **`fanout <主题>`**：并行分工。同样先建运行，但每份简报圈定不同的文件范围；合并阶段把多份报告同时指出的重叠问题挑出来复核。
- **`pipeline <主题>`**：分阶段。用 `stage` 标注阶段；前一阶段的简报全部提交后才能创建下一阶段（侦察 → 实现 → 核验）。
- **`status [run_id]`**：调用 `swarm_status` 汇报简报待办、报告状态与合并 / 核验结论；未给 run_id 时先用 `swarm_list` 取最近一次。

任何模式下都遵守：主线程只读 `swarm_merge` 的摘要，不逐份通读报告；结论声称「已完成 / 已通过」时，先用 `swarm_verify` 核验证据再转述。
