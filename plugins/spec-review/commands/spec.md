---
description: 创建或查看仓库内的 SDD 规格包、REQ↔T 追踪与任务进度。参数：[仓库路径] [slug]
---

请先调用 `spec_list`（若指定了 slug 则再调用 `spec_status`）检查当前规格与未处理批注；若用户要新建规格，请整理清晰的需求列表、Non-Goals 与验收标准后调用 `spec_create`：

$ARGUMENTS
