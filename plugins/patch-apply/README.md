# patch-apply —— 原子多文件 Unified Diff 补丁引擎

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

对标 `dshmarket.com` 热门插件 `drscrewdriver/dsh-patch-edit-plus`（8.4 万/30d），在单文件 `edit` 之上提供**全有或全无（all-or-nothing）**多文件 unified diff 补丁应用、模糊行号偏移匹配、路径越界拦截与 `.bak` 备份。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `patch-apply-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/patch-apply-v0.1.0/zhuye-plugin-patch-apply-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/patch-apply-v0.1.0/zhuye-plugin-patch-apply-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/patch-apply-v0.1.0/zhuye-plugin-patch-apply-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/patch-apply-v0.1.0/zhuye-plugin-patch-apply-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/patch-apply-v0.1.0/zhuye-plugin-patch-apply-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/patch-apply-v0.1.0/zhuye-plugin-patch-apply-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/patch-apply-v0.1.0/zhuye-plugin-patch-apply-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/patch-apply-v0.1.0/zhuye-plugin-patch-apply-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_patch_apply_plugin.sh
zhuye plugin install plugins/patch-apply --scope user
zhuye plugin enable patch-apply@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `patch_validate` | 是 | 仅校验 diff 语法与文件/hunk 统计 |
| `patch_preview` | 是 | Dry-Run 全量校验（含模糊匹配）而不改动任何文件 |
| `patch_apply` | 否 | 任一 hunk 冲突则全盘不落盘，默认保留 `.bak` 备份 |
