# bin-recon —— 对标 morluto/rea 的只读二进制与安装包静态侦查器

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

对标高星逆向技能包 `morluto/rea`（Reverse Engineer Anything），纯 Rust 对没有源码的交付物做只读静态侦查：不执行目标、不反编译，默认也不调用任何外部工具。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `bin-recon-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/bin-recon-v0.1.0/zhuye-plugin-bin-recon-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/bin-recon-v0.1.0/zhuye-plugin-bin-recon-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/bin-recon-v0.1.0/zhuye-plugin-bin-recon-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/bin-recon-v0.1.0/zhuye-plugin-bin-recon-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/bin-recon-v0.1.0/zhuye-plugin-bin-recon-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/bin-recon-v0.1.0/zhuye-plugin-bin-recon-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/bin-recon-v0.1.0/zhuye-plugin-bin-recon-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/bin-recon-v0.1.0/zhuye-plugin-bin-recon-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_bin_recon_plugin.sh
zhuye plugin install plugins/bin-recon --scope user
zhuye plugin enable bin-recon@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `recon_identify` | 是 | magic 判型、体积、SHA-256、分块熵与内嵌签名偏移 |
| `recon_native` | 是 | ELF / PE / Mach-O / WASM 的段节、依赖库、导入导出、build-id、签名与加固标志 |
| `recon_strings` | 是 | 流式提取 ASCII / UTF-16 / UTF-8 字符串并归类，支持 `grep` 与分页 |
| `recon_container` | 是 | ZIP 族与 Electron ASAR 的条目清单（不解压）、框架指纹、原生 ABI 与风险标记 |
| `recon_manifest` | 是 | Android / Apple / .NET / Java / Electron 应用清单 |
| `recon_js_app` | 是 | JS 应用的 bundle、source map、端点、Electron 安全姿态与疑似密钥（脱敏） |
| `recon_har` | 是 | HAR 抓包归并为 API 面（host、端点模板、鉴权、第三方域） |
| `recon_extract` | 写 | 把少量条目解到工作区 `.zhuye/recon/extract/`，拒绝路径穿越与加密条目 |
| `recon_note_add` / `recon_note_list` | 写 / 是 | 证据账本 `.zhuye/recon/ledger.jsonl`（unknown / annotation / finding） |
| `recon_providers` / `recon_disasm` | 是 | 探测本机反汇编工具；仅 `allow_external_tools=true` 时桥接调用 |

## 安全边界

- 侦查类工具全部只读；唯一写盘的是 `recon_extract`（限定工作区内）与 `recon_note_add`。
- 外部工具桥接默认关闭。开启后 `recon_disasm` 也只以固定参数启动 PATH 上的工具，不经 shell，目标名限定字符集，带超时与输出上限。
