---
description: 多文件正则批量重构（默认 dry_run 预览 diff，确认无误后再应用）。参数：<正则> -> <替换内容> [glob]
---

请先强制使用 `dry_run = true` 调用 `repo_codemod` 展示完整匹配文件和替换前后对比，不要在未经用户确认或确认开关开启前直接落盘：

$ARGUMENTS
