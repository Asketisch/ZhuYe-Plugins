---
description: 检查 SQLite 数据库架构或对 CSV/TSV/JSONL 数据集执行分析与统计画像。参数：<文件路径或问题描述>
---

请使用 `data-workbench` 插件提供的 `data_*` MCP 工具分析用户指定的数据源：

目标：$ARGUMENTS

执行步骤：
1. 若目标为 `.db` / `.sqlite` / `.sqlite3`：先调用 `data_sqlite_inspect` 获取完整表结构与行数，再用 `data_sqlite_query` 执行只读 `SELECT` 查询。
2. 若目标为 `.csv` / `.tsv` / `.jsonl` / `.json`：先调用 `data_profile_file` 了解列类型、空值率与分布，再按需使用 `data_query_file` 编写 SQL（支持多表 JOIN、聚合、窗口函数与 `json_extract`）。
3. 严禁盲目 `SELECT *` 拉取全表；始终用合理的 `LIMIT` 或聚合统计回答用户问题。
