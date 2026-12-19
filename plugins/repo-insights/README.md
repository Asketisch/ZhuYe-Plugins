# repo-insights —— 代码库全景测绘与安全 Codemod 工作台

<p align="center">  <b>中文</b> · <a href="README.en.md">English</a>  </p>

为 ZhuYe CLI 与 ZhuYe-Desktop 提供零外部 LSP/tree-sitter 运行时依赖的代码库测绘、单文件符号大纲、Git 热点矩阵、技术债/超限文件扫描、diff 风险分级以及带备份的多文件安全正则 Codemod 能力。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `repo-insights-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-insights-v0.1.0/zhuye-plugin-repo-insights-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-insights-v0.1.0/zhuye-plugin-repo-insights-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-insights-v0.1.0/zhuye-plugin-repo-insights-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-insights-v0.1.0/zhuye-plugin-repo-insights-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-insights-v0.1.0/zhuye-plugin-repo-insights-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-insights-v0.1.0/zhuye-plugin-repo-insights-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-insights-v0.1.0/zhuye-plugin-repo-insights-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/repo-insights-v0.1.0/zhuye-plugin-repo-insights-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_repo_insights_plugin.sh
zhuye plugin install plugins/repo-insights --scope user
zhuye plugin enable repo-insights@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `repo_overview` | 是 | 统计语言占比、代码/注释/空行、构建清单与最大源文件排行 |
| `repo_outline` | 是 | 秒级提取 Rust/TS/JS/Python/Go/Markdown/TOML 符号与行号大纲 |
| `repo_hotspots` | 是 | 结合 Git 近期提交频次与当前行数计算维护热点评分 |
| `repo_tech_debt` | 是 | 扫描 `TODO/FIXME/HACK/XXX/SAFETY` 与超出行数预算的文件 |
| `repo_diff_risk` | 是 | 评估工作区/分支 diff 风险等级（CI/鉴权/数据库/依赖）与测试同步率 |
| `repo_codemod` | 否 | 多文件正则批量重构，默认 `dry_run = true` 预览，应用前需开启配置并留存备份 |
