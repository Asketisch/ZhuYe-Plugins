---
name: code-graph-analysis
description: 在重构公共函数、追踪调用链路或排查影响面（blast radius）时，使用持久化 SQLite 代码知识图谱进行单次高效查询。
triggers:
  - code graph
  - call graph
  - blast radius
  - impact analysis
  - 调用图
  - 影响面
  - 爆炸半径
---

# Code Graph 重构分析规范

1. **改前先查爆炸半径**：修改公共函数/核心接口前运行 `cg_index` 与 `cg_impact`，避免遗漏间接调用方。
2. **一跳查全**：使用 `cg_query_symbol` 同时获取定义位置、callers 与 callees；需要定位跨模块通路时用 `cg_trace_path`。
