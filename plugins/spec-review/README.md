# spec-review —— 规格驱动开发、交互式计划批注与极简代码审计插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

融合 `pi.dev` 生态中 `@opengsd/gsd-core`、`@plannotator/pi-extension`、`pi-simplify` 与 `@dietrichgebert/ponytail` 的核心实践，为 **ZhuYe CLI 与 ZhuYe-Desktop** 提供持久化的 SDD 规格包、ADR 记录、行锚点批注（Markdown 修订指令 + 离线 HTML 审阅报告）及 `git diff` 去膨胀审计。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `spec-review-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/spec-review-v0.1.0/zhuye-plugin-spec-review-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/spec-review-v0.1.0/zhuye-plugin-spec-review-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/spec-review-v0.1.0/zhuye-plugin-spec-review-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/spec-review-v0.1.0/zhuye-plugin-spec-review-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/spec-review-v0.1.0/zhuye-plugin-spec-review-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/spec-review-v0.1.0/zhuye-plugin-spec-review-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/spec-review-v0.1.0/zhuye-plugin-spec-review-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/spec-review-v0.1.0/zhuye-plugin-spec-review-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_spec_review_plugin.sh
zhuye plugin install plugins/spec-review --scope user
zhuye plugin enable spec-review@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `spec_create` / `spec_list` / `spec_status` | 写/读/读 | 管理 `.zhuye/specs/<slug>/` 规格包并检测 `REQ-*` ↔ `T-*` 覆盖缺口 |
| `spec_update_task` / `spec_add_adr` | 否 | 更新任务状态与追加 ADR 架构决策记录 |
| `review_annotate` / `review_list_annotations` / `review_resolve_annotation` | 写/读/写 | 添加、查询与关闭计划/Diff 行锚点批注 |
| `review_export_feedback` | 是 | 将未处理批注导出为回喂 Agent 的结构化修订指令 Markdown |
| `review_export_html` | 否 | 导出零外部 CDN、自适应明暗主题的离线 HTML 审阅报告 |
| `review_simplify_audit` | 是 | 审计 `git diff` 中的长函数、深嵌套、调试残留、吞错、重复行与缺失测试 |
