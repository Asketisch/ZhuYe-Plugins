---
description: 启动或续写一个结构化多步推理会话（支持假设/证据、分支探索与修订链）
---

使用 `think-graph` 工具推进当前问题的结构化推理：

1. 若还没有会话，调用 `think_step` 创建（为 `session_id` 取简洁 kebab-case 名称）。
2. 若发现前提有误，调用 `think_revise` 追加修订节点（保留原始记录与 `revises_id` 谱系）。
3. 若存在互斥方案，调用 `think_branch` 开立备选分支对比。
4. 最后调用 `think_summarize` 与 `think_tree(format="mermaid")` 输出收敛结论与推理图。
