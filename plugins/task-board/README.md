# task-board —— 项目级持久化 Kanban 任务看板插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

对标 `dshmarket.com` 热门插件 `zhu1090093659/dsh-task-board`（9.6 万/30d），跨会话持久化管理 `.zhuye/board/` 六列 Kanban 看板，支持前置依赖校验、WIP 限制提醒、就绪队列与离线 HTML/Markdown 导出。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `task-board-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/task-board-v0.1.0/zhuye-plugin-task-board-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/task-board-v0.1.0/zhuye-plugin-task-board-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/task-board-v0.1.0/zhuye-plugin-task-board-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/task-board-v0.1.0/zhuye-plugin-task-board-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/task-board-v0.1.0/zhuye-plugin-task-board-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/task-board-v0.1.0/zhuye-plugin-task-board-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/task-board-v0.1.0/zhuye-plugin-task-board-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/task-board-v0.1.0/zhuye-plugin-task-board-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_task_board_plugin.sh
zhuye plugin install plugins/task-board --scope user
zhuye plugin enable task-board@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `board_add_card` / `board_move_card` | 否 | 新建与流转任务卡片（自动校验未完成依赖与 WIP） |
| `board_list` / `board_ready` / `board_export_markdown` | 是 | 查询统计、拉取无阻塞可执行任务、导出 Markdown |
| `board_export_html` | 否 | 导出零 CDN 明暗自适应离线 HTML 看板 |
