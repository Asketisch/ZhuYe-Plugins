# paper-cite — Reading Inbox, BibTeX Validator & Citation Manager

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by `dsh-cite`, `dsh-reading-inbox`, and `dsh-paper-workbench` on `dshmarket.com`, this pure-Rust plugin manages a deduplicated reading inbox, validates BibTeX, resolves DOIs via CrossRef, formats APA/IEEE/MLA/GB/T 7714/BibTeX citations, and exports Markdown literature matrices.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `paper-cite-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/paper-cite-v0.1.0/zhuye-plugin-paper-cite-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/paper-cite-v0.1.0/zhuye-plugin-paper-cite-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/paper-cite-v0.1.0/zhuye-plugin-paper-cite-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/paper-cite-v0.1.0/zhuye-plugin-paper-cite-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/paper-cite-v0.1.0/zhuye-plugin-paper-cite-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/paper-cite-v0.1.0/zhuye-plugin-paper-cite-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/paper-cite-v0.1.0/zhuye-plugin-paper-cite-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/paper-cite-v0.1.0/zhuye-plugin-paper-cite-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_paper_cite_plugin.sh
zhuye plugin install plugins/paper-cite --scope user
zhuye plugin enable paper-cite@inline
```

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `cite_add` / `cite_update` | No | Adds (with dedup) and updates status, ratings, tags, and notes |
| `cite_list` / `cite_format` / `cite_export_matrix` | Yes | Filters inbox, formats APA/IEEE/MLA/GB/T 7714/BibTeX, exports matrix |
| `cite_parse_bibtex` | No | Validates BibTeX braces, required fields, duplicate keys & optional import |
| `cite_lookup_doi` | Yes | Keyless DOI metadata lookup via CrossRef |
