---
name: codebase-analysis
description: Use when onboarding onto a repository, sizing files before reading, hunting git maintenance hotspots, auditing tech debt / oversized modules, assessing PR diff risk, or performing safe multi-file regex codemods.
---

# 代码库架构分析与安全 Codemod 规范

1. **先大纲后读全文件**：面对未知或大体积源文件，优先调用 `repo_outline` 获取函数/结构体/类与行号范围，避免一次性消耗大量上下文。
2. **盘点基线与债务**：新接手仓库先并行调用 `repo_overview`、`repo_hotspots` 和 `repo_tech_debt`，识别超限文件（默认 >500 行）与频繁震荡模块。
3. **发布前风险门禁**：提交 PR 或合并分支前运行 `repo_diff_risk`，关注 CI/鉴权/迁移/依赖改动是否附带测试文件。
4. **安全 Codemod**：`repo_codemod` 默认 `dry_run = true`，必须先审查匹配数量与示例变更，并在用户确认后方可使用 `dry_run = false`（要求用户已启用 `allow_codemod_apply`）。
