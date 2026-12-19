---
description: 对指定 HTTP/HTTPS 端点运行并发性能基准测试并输出延迟分位数。参数：<URL> [总请求数] [并发数]
---

请调用 `qa_http_bench` 执行基准测量，汇总 RPS、状态码分布与 p50/p90/p95/p99 延迟（若为本地回环服务需确认已开启 `allow_private_networks`）：

$ARGUMENTS
