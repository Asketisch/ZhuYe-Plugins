---
name: task-board
description: 跨会话长期维护项目级 Kanban 任务看板，利用依赖阻塞关系与 `board_ready` 有序推进复杂开发任务。
triggers:
  - kanban
  - task board
  - backlog
  - 看板
  - 任务板
---

# Task Board 协作规范

1. **跨会话工作入看板**：会跨越多个回合或子代理的大任务统一通过 `board_add_card` 建模并声明 `depends_on`。
2. **只捡就绪任务**：每次开工先调 `board_ready` 选择依赖已满足的最高优先级（`p0`→`p3`）卡片。
