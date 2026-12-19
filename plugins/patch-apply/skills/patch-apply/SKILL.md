---
name: patch-apply
description: 一次性原子修改多个文件时优先使用 unified diff + `patch_preview` + `patch_apply`，杜绝半截改动污染工作区。
triggers:
  - apply patch
  - unified diff
  - multi-file edit
  - 原子补丁
  - 多文件 diff
---

# Patch Apply 规范

1. **先预览再落盘**：一律先跑 `patch_preview` 确认 `fuzz_used` 与目标文件清单，再调 `patch_apply`。
2. **禁止越界**：所有补丁路径严格限制在目标仓库之内。
