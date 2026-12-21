# edit-lens —— 对标 pi-lens 的编辑后即时诊断插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

对标高下载量的 `pi-lens`：每次 `write` / `edit` 之后通过 PostToolUse 钩子即时反馈，而且只注入**这次新出现**的诊断——同一问题不重复提醒。纯 Rust，不依赖任何语言运行时。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `edit-lens-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/edit-lens-v0.1.0/zhuye-plugin-edit-lens-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/edit-lens-v0.1.0/zhuye-plugin-edit-lens-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/edit-lens-v0.1.0/zhuye-plugin-edit-lens-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/edit-lens-v0.1.0/zhuye-plugin-edit-lens-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/edit-lens-v0.1.0/zhuye-plugin-edit-lens-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/edit-lens-v0.1.0/zhuye-plugin-edit-lens-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/edit-lens-v0.1.0/zhuye-plugin-edit-lens-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/edit-lens-v0.1.0/zhuye-plugin-edit-lens-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_edit_lens_plugin.sh
zhuye plugin install plugins/edit-lens --scope user
zhuye plugin enable edit-lens@inline
```

## 它做什么

- **内置检查（始终开启，零依赖）**：文件末尾换行、行尾空白、缩进风格混用、换行符混用、未解决的合并冲突标记、JSON / TOML 语法。
- **项目已装的工具**：只有项目里存在对应配置时才参与——`prettier`、`biome`、`eslint`、`ruff check` / `ruff format`、`shellcheck`、`actionlint`、`taplo`、`rustfmt`。可执行文件只从 `node_modules/.bin` 或 PATH 查找，固定参数、不经 shell。
- **基线去重**：诊断记录在 `.zhuye/lens/baseline.json`；问题修掉后再次出现才会重新提醒。
- **有界输出**：钩子最多注入 `max_diagnostics` 条（默认 8），其余只报数量。
- **可选自动格式化**：`auto_fix` 默认关闭；开启后也只运行格式化器，从不跑 linter 的自动修复。

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `lens_check` | 写（仅 `fix=true` 时） | 对单个文件运行全部诊断，返回完整清单 |
| `lens_tools` | 是 | 探测本项目适用且本机可用的工具与时间预算，不运行任何工具 |
| `lens_baseline` | 写 | `show` / `clear` / `forget` 诊断基线 |
| `lens_history` | 是 | 近期的诊断历史 |

## 什么会被跳过

工作区之外的文件、锁文件与压缩生成物（`*.min.js`、`*.map` 等）、`ignore_globs` 命中的路径、二进制文件、超过 2 MiB 的文件、单行超过 1 MiB 的生成物。外部工具共享 `timeout_secs`（默认 6 秒）预算：超时的工具被终止并记为跳过，缺失的工具不会报错。

钩子只会输出 `allow` 或 `inject`，从不阻断宿主的写操作；类型检查（`tsc --noEmit`、`cargo check -q`）默认关闭。宿主给钩子 10 秒，所以无论 `timeout_secs` 配多大，钩子最多用 8 秒（`lens_check` 工具用完整预算）；诊断逻辑有 panic 兜底。
