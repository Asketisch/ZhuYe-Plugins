# doc-studio — Pure-Rust Office Documents, PDF & Image Workbench

<p align="center">  <a href="README.md">中文</a> · <b>English</b>  </p>

Pure-Rust Office suite (`.docx`, `.xlsx`, `.pptx`), PDF inspector, and image workbench with zero external LibreOffice/Pandoc/Python dependencies.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `doc-studio-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/doc-studio-v0.1.0/zhuye-plugin-doc-studio-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/doc-studio-v0.1.0/zhuye-plugin-doc-studio-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/doc-studio-v0.1.0/zhuye-plugin-doc-studio-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/doc-studio-v0.1.0/zhuye-plugin-doc-studio-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/doc-studio-v0.1.0/zhuye-plugin-doc-studio-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/doc-studio-v0.1.0/zhuye-plugin-doc-studio-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/doc-studio-v0.1.0/zhuye-plugin-doc-studio-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/doc-studio-v0.1.0/zhuye-plugin-doc-studio-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_doc_studio_plugin.sh
zhuye plugin install plugins/doc-studio --scope user
zhuye plugin enable doc-studio@inline
```

## Exposed MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `doc_xlsx_inspect` | Yes | Inspect `.xlsx` sheets, formulas, dimensions, and table rows |
| `doc_xlsx_create` | No | Generate styled multi-sheet `.xlsx` workbooks with Excel formulas |
| `doc_docx_inspect` | Yes | Extract `.docx` headings outline, paragraphs, and 2D tables |
| `doc_docx_create` | No | Compile Markdown directly into styled `.docx` documents |
| `doc_pptx_inspect` | Yes | Extract `.pptx` slides, speaker notes, and embedded media list |
| `doc_pptx_create` | No | Create 16:9 `.pptx` slide decks with speaker notes and theme colors |
| `doc_pdf_inspect` | Yes | Inspect PDF version, page count, metadata, and extracted text preview |
| `doc_image_process` | No | Resize, crop, rotate, convert, strip EXIF, or stitch multi-image grids |
