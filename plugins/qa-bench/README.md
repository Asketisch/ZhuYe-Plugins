# qa-bench —— 性能压测与测试覆盖率分析工作台

<p align="center">  <b>中文</b> · <a href="README.en.md">English</a>  </p>

为 ZhuYe CLI 与 ZhuYe-Desktop 提供零外部 `wrk`/`ab`/`genhtml` 依赖的可控并发 HTTP 压测分位统计（p50/p90/p95/p99/RPS）、JUnit XML 报告解析、LCOV 覆盖率热点分析、`cargo test` 输出结构化提取及自动化回归门禁比对能力。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `qa-bench-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/qa-bench-v0.1.0/zhuye-plugin-qa-bench-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/qa-bench-v0.1.0/zhuye-plugin-qa-bench-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/qa-bench-v0.1.0/zhuye-plugin-qa-bench-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/qa-bench-v0.1.0/zhuye-plugin-qa-bench-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/qa-bench-v0.1.0/zhuye-plugin-qa-bench-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/qa-bench-v0.1.0/zhuye-plugin-qa-bench-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/qa-bench-v0.1.0/zhuye-plugin-qa-bench-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/qa-bench-v0.1.0/zhuye-plugin-qa-bench-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_qa_bench_plugin.sh
zhuye plugin install plugins/qa-bench --scope user
zhuye plugin enable qa-bench@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `qa_http_bench` | 否 | 并发 HTTP 压测与延迟分位/状态码统计（默认拦截私网防 SSRF） |
| `qa_parse_junit` | 是 | 解析 JUnit XML，提炼通过/失败计数、最慢 Top 15 与失败信息 |
| `qa_parse_lcov` | 是 | 解析 `lcov.info` 统计总覆盖率与最低覆盖率热点文件 |
| `qa_parse_cargo_test` | 是 | 解析 `cargo test` JSON/文本输出中的失败测试与编译错误 |
| `qa_compare_runs` | 是 | 对比基线与候选 QA 报告（P95 延迟 / 失败数 / 覆盖率） |
