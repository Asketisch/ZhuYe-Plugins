# dev-flow —— 对标 grill-me / grill-with-docs / handoff 的开发流程插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

对标高下载量的 `grill-me`、`grill-with-docs` 与 `handoff`：动手之前先把需求访谈记成**台账**——按任务类型列出必须问到的维度，逐条问答、拦下含糊的回答、给引文留底，问透之后才出需求简报；上下文快用完时，用带证据的进度记录生成交接文档。规则全部是确定性的，不调用模型、不联网。纯 Rust，不依赖任何语言运行时。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `dev-flow-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/dev-flow-v0.1.0/zhuye-plugin-dev-flow-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/dev-flow-v0.1.0/zhuye-plugin-dev-flow-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/dev-flow-v0.1.0/zhuye-plugin-dev-flow-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/dev-flow-v0.1.0/zhuye-plugin-dev-flow-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/dev-flow-v0.1.0/zhuye-plugin-dev-flow-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/dev-flow-v0.1.0/zhuye-plugin-dev-flow-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/dev-flow-v0.1.0/zhuye-plugin-dev-flow-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/dev-flow-v0.1.0/zhuye-plugin-dev-flow-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_dev_flow_plugin.sh
zhuye plugin install plugins/dev-flow --scope user
zhuye plugin enable dev-flow@inline
```

## 它做什么

- **按任务类型的访谈清单**：`flow_start` 按 `kind` 给出必须问到的维度与每个维度的第一个问题——`feature` 11 个（谁来用、入口、输入输出、边界、权限、数据、失败、可观测、发布、不做什么）、`bugfix` 7 个、`refactor` 6 个、`spike` 5 个。
- **台账**：每个问答经 `flow_record` 记进工作区的 `.zhuye/flow/<id>.json`。问了没答的记成 `open` 并挡住就绪，之后凭 `question_id` 补答；修订过的回答留在历史里。长对话被压缩之后，`flow_status` 仍然知道哪些问过、哪些还悬着。
- **含糊回答会被拒绝**：「随便」「都行」「TBD」「up to you」这类回答过不了——判的是剔除含糊词之后还剩多少实质内容，所以「不确定要不要加开关；先只给买家」能过。确实现在定不了的，用 `assumption` + `reason` 推迟，假设会进简报。
- **引文留底**：回答带 `sources: ["docs/spec.md:12"]` 时，那一行原文会被记进台账；文件必须在工作区内、真实存在、且真有这一行。
- **就绪闸门**：每个维度都碰过、且没有没回答的阻塞性问题，`flow_brief` 才会出需求简报（目标、带来源的决定、假设、未闭合的问题、覆盖情况）；否则拒绝并列出差什么。
- **带证据的进度记录**：`flow_note` 的 `done` 必须带证据——退出码为 0 的命令，或指向真实代码的 `path:line`；做了没验证的只能记 `progress`。
- **交接文档**：`flow_handoff` 从台账拼出目标、有证据的完成项、进行中、受阻、决定与假设、下一步、未闭合的问题，并指出交接本身缺了什么（例如没有记录下一步）。
- **有界输出**：状态视图与简报里的清单最多列 200 条，其余只报数。

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `flow_start` | 写 | 开一个主题，拿到这类任务的维度清单与每个维度的第一个问题 |
| `flow_record` | 写 | 记一个问答：新问题、给已有问题补答、或带着默认假设推迟 |
| `flow_status` | 是 | 访谈状态（覆盖的维度、未答的阻塞问题、假设）；不带主题时列出全部主题 |
| `flow_brief` | 是 | 需求简报；默认只在就绪后生成 |
| `flow_note` | 写 | 进度记录：`context` / `progress` / `done` / `blocked` / `decision` / `next` |
| `flow_handoff` | 是 | 交接文档与它的完整性问题清单 |

## 已知限制

- **只记录与校验，不判断需求对不对**：没有模型参与，也不会替用户做决定。问答必须由调用方逐条用 `flow_record` 记录，插件不会从对话里自动抽取。
- **含糊判定是启发式**：一张中英文口头语的词表加上「剩余有效字符数」；答非所问的长回答不会被拦。
- **证据与来源只做存在性校验**：文件存在、行号存在、退出码为 0。引文是否真的支撑结论、命令是否真的覆盖了声明的内容，插件看不出来。
- **就绪只看两件事**：维度碰过、阻塞性问题已答。`blocking: false` 的开放问题与推迟的假设不挡就绪，但会列在简报和交接里。
- **台账按工作区存放**：每个主题一个 JSON 文件，每次保存都做原子写并 fsync，单次调用在几十毫秒量级。
