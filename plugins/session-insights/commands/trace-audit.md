---
description: 剖析历史会话 JSONL 轨迹的工具调用效率、重复重试死循环与超大输出，并可导出评测夹具。参数：<可选会话文件路径>
---

请先调用 `session_list_recent` 定位目标会话（若用户未指定路径则取最近一条），随后调用 `session_waste_analyze` 输出瓶颈与改进建议：

$ARGUMENTS
