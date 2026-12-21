# change-sandbox —— 对标 pi-deltabox 的变更沙箱插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

对标高下载量的 `pi-deltabox`：每次 `write` / `edit` / `delete` **之前**先把目标现存的原字节留影，会话内的每次改动进入一条时间线。不依赖 git 也能 diff、undo、导出补丁；需要时再把本轮改动单独提交。纯 Rust，不依赖任何语言运行时。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `change-sandbox-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/change-sandbox-v0.1.0/zhuye-plugin-change-sandbox-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/change-sandbox-v0.1.0/zhuye-plugin-change-sandbox-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/change-sandbox-v0.1.0/zhuye-plugin-change-sandbox-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/change-sandbox-v0.1.0/zhuye-plugin-change-sandbox-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/change-sandbox-v0.1.0/zhuye-plugin-change-sandbox-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/change-sandbox-v0.1.0/zhuye-plugin-change-sandbox-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/change-sandbox-v0.1.0/zhuye-plugin-change-sandbox-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/change-sandbox-v0.1.0/zhuye-plugin-change-sandbox-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_change_sandbox_plugin.sh
zhuye plugin install plugins/change-sandbox --scope user
zhuye plugin enable change-sandbox@inline
```

## 它做什么

- **写前留影**：PreToolUse 钩子在写 / 删之前把文件的原字节存进 `.zhuye/shadow/<变更集>/objects/`（按内容寻址，同一变更集里后续编辑不重复存）。钩子自身从不拒绝，也不会因为崩溃或超时阻断写操作：宿主对命令型钩子是 fail-closed 的（超时或非零退出会被判成拒绝），所以钩子自设 3 秒留影预算、留影逻辑有 panic 兜底，超出预算的文件只记事件。
- **会话时间线**：每个会话写进自己的变更集；`shadow_list` 列出 created / modified / deleted、编辑次数与首末时间。提交或放弃之后，同一会话的下一次写入开启新的变更集。
- **不依赖 git 的 diff 与还原**：`shadow_diff` 给出与影子原文的行级 unified diff，`shadow_undo` 用原子写回还原（新建的文件则删除）。还原后的文件离开时间线，再次改动时以当时的内容重新留影。
- **导出补丁**：`shadow_export` 产出多文件 unified diff，可直接交给 `patch-apply` 复现本轮改动。
- **只提交本轮改动**：`shadow_commit` 以固定参数调用 git，只提交变更集记录的路径，不带上工作区里的其它改动。
- **有界存储**：单个文件超过 `max_shadow_mb`（默认 16 MiB）只记事件；单个变更集超过 `max_store_mb`（默认 256 MiB）后新文件只记事件；默认保留最近 5 个变更集。
- **有界输出**：`shadow_diff` 每行最多展示 500 个字符、默认 400 行；`shadow_list` 按字节预算分页；各类清单最多列 200 条，其余以 `omitted` 报数。

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `shadow_status` | 是 | 当前变更集、改动文件分类计数、编辑次数、未能留影的文件数、占用空间与 git 仓库信息 |
| `shadow_list` | 是 | 列出变更集里的文件：created / modified / deleted、编辑次数、首末时间、能否还原；按路径分页，`next_offset` 非空时继续翻页 |
| `shadow_diff` | 是 | 与影子原文的行级 unified diff；新建文件以 `/dev/null` 为原文，已删除文件以 `/dev/null` 为现状 |
| `shadow_export` | 写 | 整个变更集导出为多文件 unified diff 补丁，可直接交给 `patch-apply` 或 `git apply`；超过 96 KiB 时用 `output_path` 写到文件 |
| `shadow_undo` | 写（破坏性） | 用影子原文还原；`path` 指定单个文件，`all=true` 还原整个变更集 |
| `shadow_commit` | 写 | git 仓库内只提交变更集里的文件 |
| `shadow_snapshot` | 写 | 为文件显式拍还原点；git 仓库里可用 `from_git=true` 取 HEAD 版本补拍 |
| `shadow_abandon` | 写（破坏性） | 放弃跟踪并释放影子对象，工作区文件保持现状 |

## 已知限制

- **经 `bash` 的改动不会自动留影**：`sed -i`、`mv`、格式化器、代码生成这类不经文件工具的改动钩子看不到。执行之前先 `shadow_snapshot(paths=[…])` 拍一个还原点；git 仓库里已经改过的文件可用 `from_git=true` 补拍 HEAD 版本。
- **影子原文是本变更集第一次改动之前的版本**（还原之后从下一次改动重新算起），不是上一次保存的结果；逐次保存的历史不在时间线里。
- **只记了事件的文件不能还原**：超过 `max_shadow_mb`、存储达到 `max_store_mb`，或对象已被 `shadow_abandon` 释放。这类文件会带 `skipped` 原因列出。
- **一次删除目录最多留影 500 个文件、读取不超过 64 MiB、用时不超过 3 秒**：超出的文件仍在时间线里，但标记为无法还原（带原因）。
- **被别的插件拦下的写入也会留下一条记录**：所有插件的 PreToolUse 钩子都会执行，本插件无法知道 `security-guard` 等是否拒绝了这次写入。这类记录的 diff 为空，导出与提交都会跳过它。
- **二进制文件可以逐字节还原，但不进补丁**：导出的 unified diff 只包含 UTF-8 文本文件。
- **`exclude_globs` 命中的路径与工作区外的文件不留影**（`workspace_only` 默认开启）。
