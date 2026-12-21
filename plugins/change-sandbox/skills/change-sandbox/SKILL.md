---
name: change-sandbox
description: 需要查看或回顾本会话改了哪些文件、想在批量编辑或重构前留一个还原点、要撤销 agent 的改动、或要把本轮改动单独 diff / 导出 / 提交时，使用 change-sandbox 的影子时间线。
---

# 变更沙箱规范

- **留影发生在写之前**：`write` / `edit` / `notebook_edit` / `delete` 触发前，钩子把目标现存的原字节存进 `.zhuye/shadow/<变更集>/objects/`，同一变更集里后续的编辑不再重复存。钩子永远放行，从不阻断写操作。
- **影子原文 ≠ 上一次保存**：`shadow_diff` 与 `shadow_undo` 对比的都是这个变更集第一次改动之前的版本，不是上一次编辑的结果。
- **变更集按会话隔离**：每个会话写进自己的变更集；`change_set` 留空时取最近更新的活跃变更集。提交或放弃之后，同一会话的下一次写入开启新的变更集。
- **bash 改动不留影**：`sed -i`、`mv`、格式化器、代码生成这类不经文件工具的改动钩子看不到。执行之前先 `shadow_snapshot(paths=[…])` 拍一个还原点；git 仓库里已经改过的文件可用 `from_git=true` 取 HEAD 版本补拍。
- **还原是破坏性操作**：`shadow_undo` 会覆盖当前内容（新建的文件会被删除）。先 `shadow_diff` 看清会丢掉什么，向用户说明后再执行；`all=true` 作用于整个变更集，更要先确认。
- **还原之后的文件离开时间线**：再次写入或 `shadow_snapshot` 时以当时的内容重新留影，新的还原点才是下一次 `shadow_undo` 的目标。
- **导出的补丁可以直接应用**：`shadow_export` 产出多文件 unified diff，交给 patch-apply 即可复现本轮改动；二进制文件不进补丁，只能用 `shadow_undo` 还原。
- **只记了事件的文件不能还原**：超过 `max_shadow_mb`（默认 16 MiB）、存储达到 `max_store_mb`，或一次删除目录超过 500 个文件时只记事件。汇报时把这类文件与可还原的分开说，不要暗示可以撤回。
- **大变更集要翻页**：`shadow_list` 按字节预算分页，`next_offset` 非空就继续；各类清单超过 200 条时只列前 200 条并在 `omitted` 里报数。
- **提交只带变更集里的文件**：`shadow_commit` 以固定参数调用 git，只提交变更集记录的路径，不会把工作区里其它改动带进去；不在 git 仓库里会直接报错。
- **尊重排除规则**：`exclude_globs`（默认 `node_modules`、`.git`、`target`、`dist`、`build`、`.venv`）与工作区外的文件不留影，这是有意的，不要为此放宽配置。
