# session-insights —— 会话轨迹诊断与上下文工程审计

<p align="center">  <b>中文</b> · <a href="README.en.md">English</a>  </p>

帮助 ZhuYe CLI 与 ZhuYe-Desktop 用户沉淀与诊断 Agent 执行轨迹：自动扫描本机 Rollout/Trace 文件，识别连续重复重试与超大输出瓶颈、生成脱敏每日工程站会摘要、导出可直接复用的 JSONL 评测夹具，并检查工作区 `AGENTS.md` / `SKILL.md` / `plugin.toml` 健康度。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `session-insights-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-insights-v0.1.0/zhuye-plugin-session-insights-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-insights-v0.1.0/zhuye-plugin-session-insights-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-insights-v0.1.0/zhuye-plugin-session-insights-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-insights-v0.1.0/zhuye-plugin-session-insights-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-insights-v0.1.0/zhuye-plugin-session-insights-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-insights-v0.1.0/zhuye-plugin-session-insights-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-insights-v0.1.0/zhuye-plugin-session-insights-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-insights-v0.1.0/zhuye-plugin-session-insights-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_session_insights_plugin.sh
zhuye plugin install plugins/session-insights --scope user
zhuye plugin enable session-insights@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `session_list_recent` | 是 | 扫描近期本机 JSONL 会话列表、轮次及工具错误计数 |
| `session_waste_analyze` | 是 | 检测连续重试死循环、高频失败工具与 >16KiB 超大输出 |
| `session_standup_digest` | 是 | 汇总最近 N 天各工作区的脱敏工程工作摘要 |
| `session_lint_context_docs` | 是 | 审计 `AGENTS.md` / `SKILL.md` / `plugin.toml` 断链、Frontmatter 与版本一致 |
| `session_export_eval_cases` | 否 | 抽取并脱敏历史对话对，导出标准评测集 `.jsonl` |
