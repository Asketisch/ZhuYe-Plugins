# doc-studio —— 纯 Rust Office 文档、PDF 与图像工作台

<p align="center">  <b>中文</b> · <a href="README.en.md">English</a>  </p>

零 LibreOffice / Python / Pandoc 依赖的纯 Rust Office 文档读写生成插件，为 ZhuYe-Desktop 与 CLI 提供 `.xlsx` / `.docx` / `.pptx` 结构化解析与原生生成、PDF 元数据/文本检查、以及图像处理与多图网格拼图。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `doc-studio-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/doc-studio-v0.1.0/zhuye-plugin-doc-studio-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/doc-studio-v0.1.0/zhuye-plugin-doc-studio-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/doc-studio-v0.1.0/zhuye-plugin-doc-studio-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/doc-studio-v0.1.0/zhuye-plugin-doc-studio-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/doc-studio-v0.1.0/zhuye-plugin-doc-studio-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/doc-studio-v0.1.0/zhuye-plugin-doc-studio-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/doc-studio-v0.1.0/zhuye-plugin-doc-studio-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/doc-studio-v0.1.0/zhuye-plugin-doc-studio-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_doc_studio_plugin.sh
zhuye plugin install plugins/doc-studio --scope user
zhuye plugin enable doc-studio@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `doc_xlsx_inspect` | 是 | 解析 `.xlsx` 工作表清单、公式、维度与 Markdown/JSON 表格 |
| `doc_xlsx_create` | 否 | 生成多工作表 `.xlsx`（表头样式、冻结首行、自动列宽与公式） |
| `doc_docx_inspect` | 是 | 提取 `.docx` 标题大纲、段落与二维表格 |
| `doc_docx_create` | 否 | 从 Markdown 直接编译带样式与表格的 `.docx` 文档 |
| `doc_pptx_inspect` | 是 | 提取 `.pptx` 每页文本、演讲者备注与媒体清单 |
| `doc_pptx_create` | 否 | 生成 16:9 宽屏 `.pptx` 演示文稿（含备注与主题色） |
| `doc_pdf_inspect` | 是 | 检查 PDF 版本、页数、元数据与文本流预览 |
| `doc_image_process` | 否 | 单图裁剪/缩放/旋转/转换/去 EXIF 与多图网格拼图 |
