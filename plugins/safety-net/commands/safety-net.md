---
description: 查看 Safety Net 防护网生效规则、当前模式与近期拦截审计摘要。
---

请并行调用 `safety_list_rules` 与 `safety_audit_summary`，向用户汇报：
1. 当前模式（standard / strict / warn / off）及自定义豁免/拦截规则；
2. 近期拦截或警告统计（按规则 ID 与动作分布）；
3. 若存在 `.zhuye/safety-net.json` 项目策略调整建议，给出最小示例。
