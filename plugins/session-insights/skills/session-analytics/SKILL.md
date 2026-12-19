---
name: session-analytics
description: Use when summarizing daily engineering work from ZhuYe traces, diagnosing agent retry loops or context bloat in rollout logs, exporting sanitized eval cases, or auditing AGENTS.md / SKILL.md / plugin.toml health.
---

# 会话轨迹分析与上下文文档审计规范

1. **站会工作汇总**：优先调用 `session_standup_digest`，再结合当前 `git log` 输出按工作区聚合的脱敏进展清单。
2. **Trace 效率调优**：对卡顿或消耗偏高的会话运行 `session_waste_analyze`，排查连续 3 次以上重复工具调用与超过 16 KiB 的超大工具输出。
3. **评测数据集沉淀**：将真实高质量问答用 `session_export_eval_cases` 导出（保持 `redact = true` 脱敏），沉淀为可复用的 `.jsonl` 回归测试集。
4. **文档防腐**：每次新增插件或重构目录后运行 `session_lint_context_docs` 检查断链和版本不一致。
