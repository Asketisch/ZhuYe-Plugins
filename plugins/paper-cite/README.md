# paper-cite —— Reading Inbox 与多标准引用管理插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

灵感源自 `dshmarket.com` 生态中的 `dsh-cite`、`dsh-reading-inbox` 与 `dsh-paper-workbench`，为 **ZhuYe CLI 与 ZhuYe-Desktop** 提供纯 Rust 文献收件箱、去重入库、BibTeX 解析校验、APA / IEEE / MLA / GB/T 7714 / BibTeX 格式化、免 Key CrossRef DOI 解析与文献综述矩阵导出。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `paper-cite-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/paper-cite-v0.1.0/zhuye-plugin-paper-cite-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/paper-cite-v0.1.0/zhuye-plugin-paper-cite-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/paper-cite-v0.1.0/zhuye-plugin-paper-cite-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/paper-cite-v0.1.0/zhuye-plugin-paper-cite-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/paper-cite-v0.1.0/zhuye-plugin-paper-cite-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/paper-cite-v0.1.0/zhuye-plugin-paper-cite-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/paper-cite-v0.1.0/zhuye-plugin-paper-cite-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/paper-cite-v0.1.0/zhuye-plugin-paper-cite-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_paper_cite_plugin.sh
zhuye plugin install plugins/paper-cite --scope user
zhuye plugin enable paper-cite@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `cite_add` / `cite_update` | 否 | 添加（自动去重）/ 更新状态、评分、标签与阅读笔记 |
| `cite_list` / `cite_format` / `cite_export_matrix` | 是 | 过滤阅读清单、按 APA/IEEE/MLA/GB/T 7714/BibTeX 格式化、导出综述矩阵 |
| `cite_parse_bibtex` | 否 | 校验 BibTeX 语法/缺字段/重复 key，可选一键导入 |
| `cite_lookup_doi` | 是 | 免 Key 调用 CrossRef API 解析 DOI 元数据 |
