---
name: forge-workflow
description: Use when triaging GitHub/GitLab Pull Requests, checking failing CI Actions/Pipelines, searching repository issues, or compiling release notes from Conventional Commits.
---

# GitHub / GitLab 协作与发版规范

1. **自动识别仓库**：优先调用 `forge_repo_detect` 从当前工作区 `git remote` 自动解析 `provider` 与 `owner/repo`，避免手工拼写出错。
2. **PR/CI 联查**：评审 PR 时并查 `forge_pr_inspect` 的变更文件统计与 `forge_ci_runs` 对应分支流水线状态。
3. **离线发版说明**：`forge_release_notes` 纯本地运行、不消耗 API 配额，适合直接用于发版前核对 Breaking Changes 与新增特性。
