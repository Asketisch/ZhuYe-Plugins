# agent-swarm —— 对标 pi-subagents 家族的子代理协作层

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

对标高下载量的 `pi-subagents` / `pi-dynamic-workflows` / `pi-goal-x` 家族，在宿主原生子代理之上补三件事：可直接交给子代理的角色简报、带校验的报告账本、把多份评审合并成一份共识摘要并核验证据。状态以 JSON 存在工作区，不依赖模型 API。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `agent-swarm-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/agent-swarm-v0.1.0/zhuye-plugin-agent-swarm-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/agent-swarm-v0.1.0/zhuye-plugin-agent-swarm-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/agent-swarm-v0.1.0/zhuye-plugin-agent-swarm-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/agent-swarm-v0.1.0/zhuye-plugin-agent-swarm-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/agent-swarm-v0.1.0/zhuye-plugin-agent-swarm-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/agent-swarm-v0.1.0/zhuye-plugin-agent-swarm-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/agent-swarm-v0.1.0/zhuye-plugin-agent-swarm-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/agent-swarm-v0.1.0/zhuye-plugin-agent-swarm-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_agent_swarm_plugin.sh
zhuye plugin install plugins/agent-swarm --scope user
zhuye plugin enable agent-swarm@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `swarm_run_create` | 写 | 创建协作运行：`review` 多评审 / `fanout` 并行分工 / `pipeline` 分阶段；同一 id 幂等 |
| `swarm_brief_add` | 写 | 为 `scout` / `reviewer` / `researcher` / `oracle` / `implementer` / `advisor` 写简报，返回完整提示与报告路径 |
| `swarm_report_submit` | 写 | 校验报告表头（`status`、`findings[]`）后归档；内联或按文件路径提交 |
| `swarm_merge` | 写 | 跨报告去重：共识（N/M 位提出）、分歧保留双方、单一来源、未完成报告，附有界 Markdown 摘要 |
| `swarm_verify` | 写 | 逐条核验 claim 的证据（命令 + 退出码，或存在的文件 + 行号），列出未证实项 |
| `swarm_status` / `swarm_list` | 是 | 单次运行进度与全部运行列表 |

## 约定

- 状态目录：`.zhuye/swarm/runs/<run_id>/`（`run.json`、`reports/<id>.json`、`merge.json`、`verification.json`）。
- 并发：待完成的简报数受 `max_parallel` 约束，提交报告才释放名额；`pipeline` 模式下一阶段要等上一阶段收齐。
- 合并只按 `path` + 行号邻近 + 标题用词重合度归并；「单一来源」的问题需要复核，「分歧」不会被抹平。
- `swarm_verify` 只检查证据是否齐全、文件是否真实存在，不执行任何命令。
