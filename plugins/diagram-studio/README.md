# diagram-studio —— 纯 Rust 矢量图表、架构拓扑与 Mermaid 校验插件

<p align="center">  <b>中文</b> · <a href="README.en.md">English</a>  </p>

专为 ZhuYe-Desktop 与 CLI 打造的零外部依赖矢量可视化插件：内置 `zhuye-dark` / `zhuye-light` / `minimal-print` 三套主题 SVG 数据图表引擎、分层拓扑架构图排版器、仓库 crate 依赖构图与 Mermaid 严格校验自动修复器。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `diagram-studio-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/diagram-studio-v0.1.0/zhuye-plugin-diagram-studio-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/diagram-studio-v0.1.0/zhuye-plugin-diagram-studio-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/diagram-studio-v0.1.0/zhuye-plugin-diagram-studio-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/diagram-studio-v0.1.0/zhuye-plugin-diagram-studio-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/diagram-studio-v0.1.0/zhuye-plugin-diagram-studio-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/diagram-studio-v0.1.0/zhuye-plugin-diagram-studio-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/diagram-studio-v0.1.0/zhuye-plugin-diagram-studio-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/diagram-studio-v0.1.0/zhuye-plugin-diagram-studio-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_diagram_studio_plugin.sh
zhuye plugin install plugins/diagram-studio --scope user
zhuye plugin enable diagram-studio@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `diagram_validate_mermaid` | 是 | 检查 Mermaid 语法并自动修复括号引号、HTML 标签与未闭合块 |
| `diagram_chart_svg` | 否 | 渲染 `bar`/`grouped_bar`/`stacked_bar`/`line`/`area`/`scatter`/`pie`/`donut`/`heatmap`/`gantt` SVG |
| `diagram_arch_svg` | 否 | 自动拓扑分层渲染系统架构箱线图 SVG |
| `diagram_repo_graph` | 是 | 扫描 Cargo workspace 生成 Mermaid 与 SVG 依赖拓扑 |
