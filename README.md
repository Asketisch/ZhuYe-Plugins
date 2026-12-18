# 烛夜插件仓库 ZhuYe-Plugins

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

<p align="center">“折烛夜一花，倾与二君子尝。”<br><sub>——《纂异记·嵩岳嫁女》</sub></p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" alt="许可证：MIT"></a>
  <a href="https://github.com/Asketisch/ZhuYe-Plugins/actions/workflows/ci.yml"><img src="https://github.com/Asketisch/ZhuYe-Plugins/actions/workflows/ci.yml/badge.svg" alt="CI 状态"></a>
  <a href="#参与贡献与联系"><img src="https://img.shields.io/badge/contact-song.jobmail%40gmail.com-2ea44f?style=flat-square" alt="联系邮箱"></a>
</p>

烛夜（ZhuYe）家族的**统一独立插件仓库**，集中收录面向 [ZhuYe](https://github.com/Asketisch/ZhuYe)（CLI / Rust & Python / TypeScript SDK 运行时）与 [ZhuYe-Desktop](https://github.com/Asketisch/ZhuYe-Desktop)（纯 Rust + GPUI 原生桌面端）的可独立分发插件，并采用 **按插件独立构建与独立发布**（`<plugin>-v<version>` + 浮动目录索引 `catalog` / `plugins-index.json`）：既支持推送单个仓库级大版本 tag（`v*.*.*`）一键批量发布全部未发版插件（CI 自动派生各插件 tag 与 Release），也支持仅当某个插件新增或源码/清单变更时独立发布该插件的新版本，不随宿主机主版本重复打包全部插件。

## CLI 与 Desktop 插件差异说明

两个宿主共用同一套 `plugin.toml` / `.mcp.json` / `hooks.json` 插件格式与六类 capability（commands / subagents / skills / hooks / MCP / WASM），但在能力载体上按 **`hosts`** 明确区分：

| 类别 | `hosts` | 说明 | 插件 |
|---|---|---|---|
| **双端共享插件** | `["cli", "desktop"]` | 能力与归档格式在 CLI 与 Desktop 完全通用，下载均指向本仓库 | `kms`、`shell`、`git-tools`、`computer-use`、`memory-distill`、`code-search`、`plugin-demo` |
| **CLI 专用插件** | `["cli"]` | ZhuYe-Desktop 已原生内置 CEF OSR 受控浏览器（`browser-host`），仅 CLI 需安装外部浏览器发现/代理 shim | `browser` |
| **Desktop 专用插件** | `["desktop"]` | 依赖桌面端 `remote_ext` 监督器与 `zhuye-remote-ipc` 协议，为桌面端提供 Tailscale P2P 工作区共享与 SSH 远端接入 Sidecar | `remote-connect` |
| **引擎内置 / 门控插件** | `["cli", "desktop"]` | 代码随宿主机核心编译内置（`BUNDLED_PLUGIN_DEFAULTS`，无需独立下载），本仓保留 `plugin.toml` 与说明文档作为目录元数据镜像 | `web-search`、`notebook`、`smart-switch`、`goal-queue`、`verify-hooks`、`lsp`、`model-routing`、`background-watch` |

## 1. 双端共享可独立分发插件

默认直接直装：

```bash
# 从本仓库按本机架构自动解析 catalog 并下载校验直装（默认指向 Asketisch/ZhuYe-Plugins）
zhuye plugin install-release kms --scope user
zhuye plugin enable kms@inline
```

<!-- BEGIN:PLUGINS_SHARED_ZH -->
| 插件（清单 id） | 版本 | 源码 | 独立 Tag | 分发下载 / 获取 | 定位 |
|---|---|---|---|---|---|
| [**kms**](plugins/kms/README.md) (`kms@inline`) | `0.1.0` | [`crates/kms`](crates/kms) | [`kms-v0.1.0`](https://github.com/Asketisch/ZhuYe-Plugins/releases/tag/kms-v0.1.0) | macOS: [arm64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/kms-v0.1.0/zhuye-plugin-kms-0.1.0-aarch64-apple-darwin.tar.gz) · [x64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/kms-v0.1.0/zhuye-plugin-kms-0.1.0-x86_64-apple-darwin.tar.gz) / Linux: [x64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/kms-v0.1.0/zhuye-plugin-kms-0.1.0-x86_64-unknown-linux-gnu.tar.gz) · [arm64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/kms-v0.1.0/zhuye-plugin-kms-0.1.0-aarch64-unknown-linux-gnu.tar.gz) / Win: x64: [tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/kms-v0.1.0/zhuye-plugin-kms-0.1.0-x86_64-pc-windows-msvc.tar.gz) / [zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/kms-v0.1.0/zhuye-plugin-kms-0.1.0-x86_64-pc-windows-msvc.zip) · arm64: [tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/kms-v0.1.0/zhuye-plugin-kms-0.1.0-aarch64-pc-windows-msvc.tar.gz) / [zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/kms-v0.1.0/zhuye-plugin-kms-0.1.0-aarch64-pc-windows-msvc.zip) | 本地 Markdown 知识库：多 wiki 分页 + grep 检索 + dream 洞见固化（支持 CLI 与 Desktop） |
| [**shell**](plugins/shell/README.md) (`shell@inline`) | `0.1.0` | [`crates/shell`](crates/shell) | [`shell-v0.1.0`](https://github.com/Asketisch/ZhuYe-Plugins/releases/tag/shell-v0.1.0) | macOS: [arm64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/shell-v0.1.0/zhuye-plugin-shell-0.1.0-aarch64-apple-darwin.tar.gz) · [x64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/shell-v0.1.0/zhuye-plugin-shell-0.1.0-x86_64-apple-darwin.tar.gz) / Linux: [x64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/shell-v0.1.0/zhuye-plugin-shell-0.1.0-x86_64-unknown-linux-gnu.tar.gz) · [arm64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/shell-v0.1.0/zhuye-plugin-shell-0.1.0-aarch64-unknown-linux-gnu.tar.gz) / Win: x64: [tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/shell-v0.1.0/zhuye-plugin-shell-0.1.0-x86_64-pc-windows-msvc.tar.gz) / [zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/shell-v0.1.0/zhuye-plugin-shell-0.1.0-x86_64-pc-windows-msvc.zip) · arm64: [tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/shell-v0.1.0/zhuye-plugin-shell-0.1.0-aarch64-pc-windows-msvc.tar.gz) / [zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/shell-v0.1.0/zhuye-plugin-shell-0.1.0-aarch64-pc-windows-msvc.zip) | 常驻 shell 会话池：后台启动进程、增量读输出、写 stdin、kill，适合 REPL / dev server（支持 CLI 与 Desktop） |
| [**git-tools**](plugins/git-tools/README.md) (`git-tools@inline`) | `0.1.0` | [`crates/git-tools`](crates/git-tools) | [`git-tools-v0.1.0`](https://github.com/Asketisch/ZhuYe-Plugins/releases/tag/git-tools-v0.1.0) | macOS: [arm64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/git-tools-v0.1.0/zhuye-plugin-git-tools-0.1.0-aarch64-apple-darwin.tar.gz) · [x64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/git-tools-v0.1.0/zhuye-plugin-git-tools-0.1.0-x86_64-apple-darwin.tar.gz) / Linux: [x64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/git-tools-v0.1.0/zhuye-plugin-git-tools-0.1.0-x86_64-unknown-linux-gnu.tar.gz) · [arm64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/git-tools-v0.1.0/zhuye-plugin-git-tools-0.1.0-aarch64-unknown-linux-gnu.tar.gz) / Win: x64: [tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/git-tools-v0.1.0/zhuye-plugin-git-tools-0.1.0-x86_64-pc-windows-msvc.tar.gz) / [zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/git-tools-v0.1.0/zhuye-plugin-git-tools-0.1.0-x86_64-pc-windows-msvc.zip) · arm64: [tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/git-tools-v0.1.0/zhuye-plugin-git-tools-0.1.0-aarch64-pc-windows-msvc.tar.gz) / [zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/git-tools-v0.1.0/zhuye-plugin-git-tools-0.1.0-aarch64-pc-windows-msvc.zip) | git 工作流：分支 / PR / diff 探测 + checkpoint 快照 + Stop 自动 checkpoint（支持 CLI 与 Desktop） |
| [**computer-use**](plugins/computer-use/README.md) (`computer-use@inline`) | `0.1.0` | [`crates/computer-use`](crates/computer-use) | [`computer-use-v0.1.0`](https://github.com/Asketisch/ZhuYe-Plugins/releases/tag/computer-use-v0.1.0) | macOS: [arm64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/computer-use-v0.1.0/zhuye-plugin-computer-use-0.1.0-aarch64-apple-darwin.tar.gz) · [x64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/computer-use-v0.1.0/zhuye-plugin-computer-use-0.1.0-x86_64-apple-darwin.tar.gz) / Linux: [x64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/computer-use-v0.1.0/zhuye-plugin-computer-use-0.1.0-x86_64-unknown-linux-gnu.tar.gz) · [arm64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/computer-use-v0.1.0/zhuye-plugin-computer-use-0.1.0-aarch64-unknown-linux-gnu.tar.gz) / Win: x64: [tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/computer-use-v0.1.0/zhuye-plugin-computer-use-0.1.0-x86_64-pc-windows-msvc.tar.gz) / [zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/computer-use-v0.1.0/zhuye-plugin-computer-use-0.1.0-x86_64-pc-windows-msvc.zip) · arm64: [tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/computer-use-v0.1.0/zhuye-plugin-computer-use-0.1.0-aarch64-pc-windows-msvc.tar.gz) / [zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/computer-use-v0.1.0/zhuye-plugin-computer-use-0.1.0-aarch64-pc-windows-msvc.zip) | 屏幕 / 鼠标 / 键盘操作（`--features real`: xcap + enigo；macOS 需授屏幕录制与辅助功能权限，支持 CLI 与 Desktop） |
| [**memory-distill**](plugins/memory-distill/README.md) (`memory-distill@inline`) | `0.1.0` | [`crates/memory-distill`](crates/memory-distill) | [`memory-distill-v0.1.0`](https://github.com/Asketisch/ZhuYe-Plugins/releases/tag/memory-distill-v0.1.0) | macOS: [arm64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/memory-distill-v0.1.0/zhuye-plugin-memory-distill-0.1.0-aarch64-apple-darwin.tar.gz) · [x64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/memory-distill-v0.1.0/zhuye-plugin-memory-distill-0.1.0-x86_64-apple-darwin.tar.gz) / Linux: [x64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/memory-distill-v0.1.0/zhuye-plugin-memory-distill-0.1.0-x86_64-unknown-linux-gnu.tar.gz) · [arm64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/memory-distill-v0.1.0/zhuye-plugin-memory-distill-0.1.0-aarch64-unknown-linux-gnu.tar.gz) / Win: x64: [tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/memory-distill-v0.1.0/zhuye-plugin-memory-distill-0.1.0-x86_64-pc-windows-msvc.tar.gz) / [zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/memory-distill-v0.1.0/zhuye-plugin-memory-distill-0.1.0-x86_64-pc-windows-msvc.zip) | 端侧 GGUF 小模型写侧记忆沉淀与两阶段语义整理（`llama-cpp-2` 可选 feature，推荐 `LFM2.5-350M-GGUF`，支持 CLI 与 Desktop） |
| [**code-search**](plugins/code-search/README.md) (`code-search@inline`) | `0.1.0` | [`crates/code-search`](crates/code-search) | [`code-search-v0.1.0`](https://github.com/Asketisch/ZhuYe-Plugins/releases/tag/code-search-v0.1.0) | macOS: [arm64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-search-v0.1.0/zhuye-plugin-code-search-0.1.0-aarch64-apple-darwin.tar.gz) · [x64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-search-v0.1.0/zhuye-plugin-code-search-0.1.0-x86_64-apple-darwin.tar.gz) / Linux: [x64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-search-v0.1.0/zhuye-plugin-code-search-0.1.0-x86_64-unknown-linux-gnu.tar.gz) · [arm64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-search-v0.1.0/zhuye-plugin-code-search-0.1.0-aarch64-unknown-linux-gnu.tar.gz) / Win: x64: [tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-search-v0.1.0/zhuye-plugin-code-search-0.1.0-x86_64-pc-windows-msvc.tar.gz) / [zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-search-v0.1.0/zhuye-plugin-code-search-0.1.0-x86_64-pc-windows-msvc.zip) · arm64: [tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-search-v0.1.0/zhuye-plugin-code-search-0.1.0-aarch64-pc-windows-msvc.tar.gz) / [zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/code-search-v0.1.0/zhuye-plugin-code-search-0.1.0-aarch64-pc-windows-msvc.zip) | 持久化代码索引检索增强（兼容 coidx）：支持 Remote HTTP 与 Local stdio 双模式、布尔/正则/Tree-sitter 符号与多仓库多分支检索（支持 CLI 与 Desktop） |
| [**plugin-demo**](plugins/plugin-demo/README.md) (`demo@inline`) | `0.1.0` | [`plugins/plugin-demo/wasm`](plugins/plugin-demo/wasm) | [`plugin-demo-v0.1.0`](https://github.com/Asketisch/ZhuYe-Plugins/releases/tag/plugin-demo-v0.1.0) | [tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/plugin-demo-v0.1.0/zhuye-plugin-demo-0.1.0-any.tar.gz) · [zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/plugin-demo-v0.1.0/zhuye-plugin-demo-0.1.0-any.zip)（跨平台 / WASM） | 全能力示例：六类 capability 各配最小可运行样例（目录名 `plugin-demo`，清单名 `demo`，跨平台通用） |
<!-- END:PLUGINS_SHARED_ZH -->

## 2. 宿主专用独立插件（按 CLI / Desktop 区分）

<!-- BEGIN:PLUGINS_HOST_SPECIFIC_ZH -->
| 插件（清单 id） | 适用端 | 版本 | 源码 | 独立 Tag | 分发下载 | 定位与分端说明 |
|---|---|---|---|---|---|---|
| [**browser**](plugins/browser/README.md) (`browser@inline`) | 仅 **CLI** | `0.2.0` | [`crates/browser`](crates/browser) | [`browser-v0.2.0`](https://github.com/Asketisch/ZhuYe-Plugins/releases/tag/browser-v0.2.0) | macOS: [arm64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/browser-v0.2.0/zhuye-plugin-browser-0.2.0-aarch64-apple-darwin.tar.gz) · [x64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/browser-v0.2.0/zhuye-plugin-browser-0.2.0-x86_64-apple-darwin.tar.gz) / Linux: [x64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/browser-v0.2.0/zhuye-plugin-browser-0.2.0-x86_64-unknown-linux-gnu.tar.gz) · [arm64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/browser-v0.2.0/zhuye-plugin-browser-0.2.0-aarch64-unknown-linux-gnu.tar.gz) / Win: x64: [tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/browser-v0.2.0/zhuye-plugin-browser-0.2.0-x86_64-pc-windows-msvc.tar.gz) / [zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/browser-v0.2.0/zhuye-plugin-browser-0.2.0-x86_64-pc-windows-msvc.zip) · arm64: [tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/browser-v0.2.0/zhuye-plugin-browser-0.2.0-aarch64-pc-windows-msvc.tar.gz) / [zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/browser-v0.2.0/zhuye-plugin-browser-0.2.0-aarch64-pc-windows-msvc.zip) | 受控浏览器接口：提供 `BrowserBackend` trait、`DevToolsActivePort` 发现契约与外部 MCP 代理 shim（仅 CLI 使用；ZhuYe-Desktop 已原生内置 `browser-host` CEF OSR） |
| [**remote-connect**](plugins/remote-connect/README.md) (`remote-connect@inline`) | 仅 **Desktop** | `0.1.2` | [`crates/remote-host`](crates/remote-host) | [`remote-connect-v0.1.2`](https://github.com/Asketisch/ZhuYe-Plugins/releases/tag/remote-connect-v0.1.2) | macOS: [arm64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.2/zhuye-plugin-remote-connect-0.1.2-aarch64-apple-darwin.tar.gz) · [x64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.2/zhuye-plugin-remote-connect-0.1.2-x86_64-apple-darwin.tar.gz) / Linux: [x64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.2/zhuye-plugin-remote-connect-0.1.2-x86_64-unknown-linux-gnu.tar.gz) · [arm64](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.2/zhuye-plugin-remote-connect-0.1.2-aarch64-unknown-linux-gnu.tar.gz) / Win: x64: [tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.2/zhuye-plugin-remote-connect-0.1.2-x86_64-pc-windows-msvc.tar.gz) / [zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.2/zhuye-plugin-remote-connect-0.1.2-x86_64-pc-windows-msvc.zip) · arm64: [tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.2/zhuye-plugin-remote-connect-0.1.2-aarch64-pc-windows-msvc.tar.gz) / [zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.2/zhuye-plugin-remote-connect-0.1.2-aarch64-pc-windows-msvc.zip) | 远程连接扩展：提供 Tailscale P2P 同账号工作区/会话协同共享与 SSH 远端主机接入独立 Sidecar 进程（仅 ZhuYe-Desktop 使用） |
<!-- END:PLUGINS_HOST_SPECIFIC_ZH -->

## 3. 引擎内置 / 门控插件元数据（无需单独下载）

下表 **8** 个带有独立 `plugin.toml` 清单与文档的插件随 `ZhuYe` / `ZhuYe-Desktop` 主程序编译内置，另有 **17** 个无独立目录的 `BUNDLED_PLUGIN_DEFAULTS` 进程内扩展（`plan-mode`、`goal-mode`、`smart-prompt`、`privacy-masking`、`deliverables`、`btw`、`arena`、`spill-locator`、`memory-curator`、`skill-curator`、`turn-meter`、`harness-profile`、`code-mode`、`workflow-dag`、`tool-defer`，加 `model-routing`/`background-watch`；共 23 项），可通过 `[plugins].profile`（`standard` / `pure`）或 `zhuye plugin enable/disable` 控制开关，在 Desktop 中通过扩展中心 / 输入框菜单 / 观测页签呈现。

<!-- BEGIN:PLUGINS_BUILTIN_ZH -->
| 插件 | 默认状态 | 适用端 | 上游源码路径 | 定位 |
|---|---|---|---|---|
| [`web-search`](plugins/web-search/README.md) | **默认开** | CLI, Desktop | `crates/abilities/tools/src/builtins/web/web_search.rs` | `web_search` 工具（Brave API）。**门控型，默认开**；disable 即工具不注册（区别于 `[active].disallowed_tools` 仅隐藏） |
| [`notebook`](plugins/notebook/README.md) | **默认开** | CLI, Desktop | `crates/abilities/tools/src/builtins/fs/notebook_edit.rs` | `notebook_edit` 工具（Jupyter cell 级编辑）。**门控型，默认开** |
| [`smart-switch`](plugins/smart-switch/README.md) | **默认开** | CLI, Desktop | `crates/abilities/llm/src/smart_switch.rs` | 智能切换编排器：对声明 `check_via` 的凭据周期轮询余额/套餐 API（默认 5 分钟），耗尽提前冷却、充值恢复解除，组级耗尽发 `Routing{group_drained}`。**门控型，默认开** |
| [`goal-queue`](plugins/goal-queue/README.md) | 默认关 | CLI, Desktop | `crates/orchestration/goal` | FIFO 队列模式：启用后注册 `queue` 工具并启动队列 driver（**门控型，默认关**；常规自验证目标循环已由默认开启的 `goal-mode` 内置插件提供） |
| [`verify-hooks`](plugins/verify-hooks/README.md) | 默认关 | CLI, Desktop | `crates/abilities/hooks/src/builtins` | `verification` / `test_runner` 校验双 hook 的插件启用路径。**门控型，默认关**（双路径：与 config `[hooks] enabled` 等价） |
| [`lsp`](plugins/lsp/README.md) | 默认关 | CLI, Desktop | `crates/integrations/lsp` | LSP 集成的**粗粒度开关**与文档载体：激活始终由 `[lsp_servers]` 配置驱动；disable 即整体关闭。**门控型** |
| [`model-routing`](plugins/model-routing/README.md) | **默认开** | CLI, Desktop | `crates/integrations/model-routing` | 自动切换模型插件：`TierRouter` 启发式分级与迟滞防抖、`effort` 映射、`fallbacks` 降级、配额冷却与 `models.dev` 后台刷新（**进程内 RuntimePlugin，默认开，支持热重载**） |
| [`background-watch`](plugins/background-watch/plugin.toml) | **默认开** | CLI, Desktop | `crates/resources/plugin/src/background_watch.rs` | 后台进程完成事件监听插件：事件驱动 `background_wait` / `background_kill` 工具、防轮询提示钩子与空闲期自动唤醒续跑（**进程内 RuntimePlugin，默认开，支持热重载**） |
<!-- END:PLUGINS_BUILTIN_ZH -->

## 从源码构建与本地打包

```bash
# 单插件构建并打包当前平台归档（生成 .tar.gz、Windows .zip、.sha256 与 SHA256SUMS.txt）
./scripts/build_plugin.sh --plugin kms --package

# 各插件亦可调用各自构建脚本（均支持 --fast / --target <triple> / --package / --dry-run）
./scripts/build_remote_connect_plugin.sh --package
./scripts/build_memory_distill_plugin.sh --package
./scripts/build_plugin_demo_wasm.sh --package
```

> 索引与文档维护遵循单一事实源（`plugins/catalog.toml`）：修改任何插件配置或版本号后运行 `python3 scripts/sync_catalog.py`，CI 会强制执行 `--check`。

## 独立发版机制

- **触发方式（仅 Tag / 手动发版，平时 `push main` 仅跑轻量 `ci.yml`）**：
  1. **批量发版（推荐）**：推送单个仓库级大版本 tag（如 `v0.1.0`）或手动触发 `workflow_dispatch` 运行 `release-batch.yml`——`plan_batch_release.py` 自动跳过已在远端发版的插件，按 `runner` 分组合机串行构建未发布插件（`macos-15` 同机合并双架构、每腿 ≤ 4 任务，并复用 `rust-cache`，避开公共仓库并发额度与单 job 6 小时上限），单作业 `publish` 自动为各插件创建 `<plugin>-v<version>` tag 与独立 Release（`make_latest: 'false'`，绝不互相覆盖）；注意单次 push 不要携带超过 3 个 tag，否则 GitHub Actions 触发不可靠（实测大量丢失，见 `LESSONS.md`）；
  2. **单插件发版**：推送单个 `<plugin>-v<version>` tag（如 `kms-v0.1.1`、`remote-connect-v0.1.3`）或手动 `workflow_dispatch` `release-plugin.yml`，仅构建并发布该插件的新版本。
- **统一索引**：每次独立发布完成后同步更新浮动 `catalog` Release 内的 `plugins-index.json`（与仓内根目录 `plugins-index.json` 保持一致），CLI 与 Desktop 均自动发现每个插件的最新独立 tag 与 `SHA256SUMS.txt`。

## 参与贡献与联系

- 维护与合作联系：`song.jobmail@gmail.com`
- 许可证：仓库根结构与脚本采用 [MIT License](LICENSE)；迁移自 `ZhuYe` 与 `ZhuYe-Desktop` 的 Rust 插件 crate 与插件内容保留各自声明的 `Apache-2.0` 许可。
