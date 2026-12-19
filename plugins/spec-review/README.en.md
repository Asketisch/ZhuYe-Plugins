# spec-review — Spec-Driven Development, Plan Annotations & Simplification Audit

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Combining patterns from `@opengsd/gsd-core`, `@plannotator/pi-extension`, `pi-simplify`, and `@dietrichgebert/ponytail` on `pi.dev`, `spec-review` gives ZhuYe CLI and ZhuYe-Desktop persistent SDD specs, ADR logs, line-anchored plan/diff annotations (Markdown feedback digest + offline self-contained HTML report), and minimalist diff audits.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `spec-review-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/spec-review-v0.1.0/zhuye-plugin-spec-review-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/spec-review-v0.1.0/zhuye-plugin-spec-review-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/spec-review-v0.1.0/zhuye-plugin-spec-review-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/spec-review-v0.1.0/zhuye-plugin-spec-review-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/spec-review-v0.1.0/zhuye-plugin-spec-review-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/spec-review-v0.1.0/zhuye-plugin-spec-review-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/spec-review-v0.1.0/zhuye-plugin-spec-review-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/spec-review-v0.1.0/zhuye-plugin-spec-review-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_spec_review_plugin.sh
zhuye plugin install plugins/spec-review --scope user
zhuye plugin enable spec-review@inline
```

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `spec_create` / `spec_list` / `spec_status` | W/R/R | Manages `.zhuye/specs/<slug>/` bundles and checks `REQ-*` ↔ `T-*` traceability |
| `spec_update_task` / `spec_add_adr` | No | Updates task checklist markers and appends ADR records |
| `review_annotate` / `review_list_annotations` / `review_resolve_annotation` | W/R/W | Adds, lists, and resolves line/quote-anchored review annotations |
| `review_export_feedback` | Yes | Exports open annotations as a structured Markdown prompt digest |
| `review_export_html` | No | Exports a self-contained offline HTML review report (light/dark) |
| `review_simplify_audit` | Yes | Audits `git diff` for long functions, deep nesting, debug leftovers, unsafe unwraps, duplication, and missing tests |
