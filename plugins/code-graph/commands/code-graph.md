---
description: 为仓库增量构建代码知识图谱，或分析某符号的调用链与修改爆炸半径。参数：<仓库路径> [符号名]
---

请先调用 `cg_index` 确保图谱为最新，然后若指定了符号则并行调用 `cg_query_symbol` 与 `cg_impact`，否则调用 `cg_hotspots` 汇报核心枢纽符号：

$ARGUMENTS
