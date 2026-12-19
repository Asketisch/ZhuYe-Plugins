# error-procedures —— 按工具报错按需注入的经验卡记忆插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

灵感源自 `dsh.so` 生态高频更新项目 `@fubai-fenzhi/dsh-procedures`，为 **ZhuYe CLI 与 ZhuYe-Desktop** 提供平时零 Token 占用、仅在 `PostToolUseFailure` 或 `bash` 报错时单行注入的排障经验卡系统（内置 20 张常见开发排障卡 + 项目/全局 Markdown 卡库）。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `error-procedures-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/error-procedures-v0.1.0/zhuye-plugin-error-procedures-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/error-procedures-v0.1.0/zhuye-plugin-error-procedures-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/error-procedures-v0.1.0/zhuye-plugin-error-procedures-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/error-procedures-v0.1.0/zhuye-plugin-error-procedures-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/error-procedures-v0.1.0/zhuye-plugin-error-procedures-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/error-procedures-v0.1.0/zhuye-plugin-error-procedures-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/error-procedures-v0.1.0/zhuye-plugin-error-procedures-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/error-procedures-v0.1.0/zhuye-plugin-error-procedures-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_error_procedures_plugin.sh
zhuye plugin install plugins/error-procedures --scope user
zhuye plugin enable error-procedures@inline
```

## 暴露的 MCP 工具与 Hook

| 工具 / Hook | 只读 | 说明 |
|---|---|---|
| `PostToolUseFailure` / `PostToolUse(bash)` (`zhuye-proc-hook`) | — | 报错时按工具与正则匹配经验卡，返回单行 `inject` 提示；正常执行零噪声零开销 |
| `proc_list` / `proc_search` / `proc_export` | 是 | 浏览、检索与导出全部生效经验卡（项目级 > 全局级 > 内置） |
| `proc_add` / `proc_record_feedback` / `proc_delete` | 否 | 沉淀、加权与清理自定义经验卡 |
