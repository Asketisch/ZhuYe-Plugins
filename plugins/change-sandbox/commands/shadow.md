---
description: 查看当前变更沙箱：状态、被改动的文件、与影子原文的差异，并可还原 / 导出 / 提交。参数：[status|list|diff|undo|export|commit|abandon] [路径或其他参数]
---

$ARGUMENTS

按参数分派：

- `status`（默认）：调用 `shadow_status`，汇报当前变更集、created / modified / deleted 的数量、未能留影的文件数，以及是否在 git 仓库内。
- `list [created|modified|deleted]`：调用 `shadow_list`，逐个列出文件、编辑次数与能否还原；`next_offset` 非空时带上 `offset` 继续翻页，不要把一页当成全部。
- `diff <路径>`：调用 `shadow_diff`；想看更完整的上下文时提高 `context`，输出被截断时改用 `export`。
- `undo <路径>` / `undo all`：调用 `shadow_undo`。这是破坏性操作：先说明会覆盖成什么内容，得到确认再执行。
- `export [路径…]`：调用 `shadow_export`；补丁超过 96 KiB 时传 `output_path` 写到工作区里的文件。
- `commit <说明>`：调用 `shadow_commit`，只提交变更集里的文件；不在 git 仓库里时如实说明。
- `abandon`：调用 `shadow_abandon`，释放影子对象但保持工作区文件不变。

汇报时区分「能还原」与「只记了事件」的文件，后者（超过 `max_shadow_mb` 或存储已满）无法用 `shadow_undo` 恢复，必须明确告知。被 `exclude_globs` 排除、以及经 `bash` 改动的文件不在变更集里，不要声称它们可还原。
