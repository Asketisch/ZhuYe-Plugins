# think-graph —— 结构化推理暂存区与审计修订图谱插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

对标 `@modelcontextprotocol/server-sequential-thinking` 参考服务器，提供持久化分步推理记录、假设/证据标注、备选分支探索、不可变修订链与 Mermaid 流程图 / 摘要导出。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `think-graph-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/think-graph-v0.1.0/zhuye-plugin-think-graph-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/think-graph-v0.1.0/zhuye-plugin-think-graph-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/think-graph-v0.1.0/zhuye-plugin-think-graph-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/think-graph-v0.1.0/zhuye-plugin-think-graph-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/think-graph-v0.1.0/zhuye-plugin-think-graph-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/think-graph-v0.1.0/zhuye-plugin-think-graph-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/think-graph-v0.1.0/zhuye-plugin-think-graph-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/think-graph-v0.1.0/zhuye-plugin-think-graph-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_think_graph_plugin.sh
zhuye plugin install plugins/think-graph --scope user
zhuye plugin enable think-graph@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `think_step` / `think_branch` / `think_revise` | 否 | 追加步骤、分叉备选路径、记录保留谱系的修订节点 |
| `think_tree` / `think_summarize` | 是 | 导出 Markdown/Mermaid/JSON 推理树与收敛摘要 |
| `think_clear` | 否（破坏性） | 清空指定会话持久化记录 |
