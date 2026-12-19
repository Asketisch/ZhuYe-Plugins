---
name: qa-engineering
description: Use when running HTTP latency/throughput benchmarks, triaging JUnit XML or cargo test failures, finding low-coverage hotspots in LCOV reports, or gating regressions between baseline and candidate runs.
---

# QA 基准测试与质量门禁规范

1. **SSRF 与压测节制**：`qa_http_bench` 默认拦截私网/localhost，压测本地预览服务前引导用户在插件配置中确认启用 `allow_private_networks = true`，并发和总请求数从轻量档（如 50 次 / 4 并发）起步。
2. **结构化提炼测试失败**：优先用 `qa_parse_junit` / `qa_parse_cargo_test` 提取失败断言与最慢用例排行，避免让模型通读几万行原始 CI 日志。
3. **回归对比门禁**：优化前保存一次基线 JSON，优化后再运行 `qa_compare_runs` 给出量化的延迟与覆盖率增减判定。
