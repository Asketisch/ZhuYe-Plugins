# task-board — Persistent Project Kanban Task Board

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by `dsh-task-board` (96K/30d), `task-board` persists a six-column Kanban board in `.zhuye/board/board.json` with dependency gating, WIP limit warnings, ready-task queues, and offline HTML/Markdown exports.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `task-board-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/task-board-v0.1.0/zhuye-plugin-task-board-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/task-board-v0.1.0/zhuye-plugin-task-board-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/task-board-v0.1.0/zhuye-plugin-task-board-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/task-board-v0.1.0/zhuye-plugin-task-board-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/task-board-v0.1.0/zhuye-plugin-task-board-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/task-board-v0.1.0/zhuye-plugin-task-board-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/task-board-v0.1.0/zhuye-plugin-task-board-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/task-board-v0.1.0/zhuye-plugin-task-board-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_task_board_plugin.sh
zhuye plugin install plugins/task-board --scope user
zhuye plugin enable task-board@inline
```

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `board_add_card` / `board_move_card` | No | Creates and transitions cards with dependency & WIP checks |
| `board_list` / `board_ready` / `board_export_markdown` | Yes | Queries columns, unblocked ready cards & Markdown view |
| `board_export_html` | No | Exports a self-contained offline Kanban HTML page |
