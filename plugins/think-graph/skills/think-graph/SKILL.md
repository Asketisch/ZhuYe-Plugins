---
name: think-graph
description: 面对架构权衡、根因排查或多约束决策时，使用持久化思考图谱记录步骤、假设、证据、分支与修订链。
---

# Think Graph 使用规范

- 每次得出关键中间结论时调用 `think_step`，填入 `hypothesis` / `evidence` 与真实 `confidence`（0..1）。
- 发现早期判断需要推翻时，优先用 `think_revise` 而不是口头覆盖，确保审计谱系可追溯。
- 需要对比 A/B 方案时，用 `think_branch` 从分叉节点开立分支，并在结论收敛时将 `next_thought_needed` 设为 `false`。
- 收尾调用 `think_summarize` 核对无遗留未验证假设。
