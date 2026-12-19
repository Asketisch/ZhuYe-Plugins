---
description: 先 Dry-Run 预览再全有或全无应用多文件 unified diff。参数：<仓库路径> <unified diff>
---

请先调用 `patch_preview` 验证全部 hunk 均可无冲突匹配，确认安全后再调用 `patch_apply` 原子应用：

$ARGUMENTS
