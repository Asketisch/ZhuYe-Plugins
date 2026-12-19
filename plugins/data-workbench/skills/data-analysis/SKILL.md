---
name: data-analysis
description: 本地 SQLite 数据库诊断与 CSV/TSV/JSONL 零依赖 SQL 数据分析技能。当需要检查数据库 schema、对比两份库差异、对大体积表格做聚合/JOIN 查询或统计列画像时优先使用。
triggers:
  - sqlite
  - sql
  - csv
  - jsonl
  - 数据库
  - 数据分析
  - data-workbench
---

# Data Workbench 数据分析工作流

你已挂载 `data-workbench` MCP 工具集（`data_sqlite_inspect` / `data_sqlite_query` / `data_sqlite_exec` / `data_sqlite_diff` / `data_query_file` / `data_profile_file` / `data_convert`）：

1. **先探结构再查询**：打开 SQLite 先跑 `data_sqlite_inspect`，分析 CSV/JSONL 先跑 `data_profile_file`，避免猜列名或拉爆上下文。
2. **多文件 SQL 关联**：需要跨 CSV 与 JSONL 做 `JOIN` 时，使用 `data_query_file(tables={...}, sql=...)`，单文件默认表名为 `t`。
3. **只读优先**：优先使用 `data_sqlite_query`（只读锁 + `PRAGMA query_only`），仅在用户明确授权写库时才使用 `data_sqlite_exec`。
