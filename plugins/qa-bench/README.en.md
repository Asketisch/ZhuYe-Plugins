# qa-bench — HTTP Load Benchmark, JUnit & LCOV QA Workbench

<p align="center">  <a href="README.md">中文</a> · <b>English</b>  </p>

Adds SSRF-guarded concurrent HTTP benchmarking (RPS & p50/p90/p95/p99 latencies), JUnit XML parsing, LCOV coverage hotspot ranking, `cargo test` structured extraction, and regression gating to ZhuYe CLI and ZhuYe-Desktop without external CLI dependencies.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `qa-bench-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/qa-bench-v0.1.0/zhuye-plugin-qa-bench-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/qa-bench-v0.1.0/zhuye-plugin-qa-bench-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/qa-bench-v0.1.0/zhuye-plugin-qa-bench-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/qa-bench-v0.1.0/zhuye-plugin-qa-bench-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/qa-bench-v0.1.0/zhuye-plugin-qa-bench-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/qa-bench-v0.1.0/zhuye-plugin-qa-bench-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/qa-bench-v0.1.0/zhuye-plugin-qa-bench-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/qa-bench-v0.1.0/zhuye-plugin-qa-bench-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build From Source

```bash
./scripts/build_qa_bench_plugin.sh
zhuye plugin install plugins/qa-bench --scope user
zhuye plugin enable qa-bench@inline
```

## Exposed MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `qa_http_bench` | No | Concurrent HTTP benchmark with p50/p90/p95/p99 latencies and SSRF guard |
| `qa_parse_junit` | Yes | Parse JUnit XML suites for failures and slowest test cases |
| `qa_parse_lcov` | Yes | Parse `lcov.info` totals and lowest-coverage hotspot files |
| `qa_parse_cargo_test` | Yes | Extract failed tests and compiler errors from `cargo test` output |
| `qa_compare_runs` | Yes | Compare baseline vs candidate QA JSON for regressions |
