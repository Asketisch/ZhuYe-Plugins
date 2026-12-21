# bin-recon — REA-Style Read-Only Binary & Package Reconnaissance

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Inspired by the popular reverse-engineering skill pack `morluto/rea` (Reverse Engineer Anything), `bin-recon` performs read-only static reconnaissance on deliverables without source code: it never executes the target, never decompiles, and calls no external tool unless explicitly enabled.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `bin-recon-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/bin-recon-v0.1.0/zhuye-plugin-bin-recon-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/bin-recon-v0.1.0/zhuye-plugin-bin-recon-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/bin-recon-v0.1.0/zhuye-plugin-bin-recon-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/bin-recon-v0.1.0/zhuye-plugin-bin-recon-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/bin-recon-v0.1.0/zhuye-plugin-bin-recon-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/bin-recon-v0.1.0/zhuye-plugin-bin-recon-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/bin-recon-v0.1.0/zhuye-plugin-bin-recon-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/bin-recon-v0.1.0/zhuye-plugin-bin-recon-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_bin_recon_plugin.sh
zhuye plugin install plugins/bin-recon --scope user
zhuye plugin enable bin-recon@inline
```

## MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `recon_identify` | Yes | Magic-based kind, size, SHA-256, chunked entropy & embedded signature offsets |
| `recon_native` | Yes | ELF / PE / Mach-O / WASM sections, needed libs, imports/exports, build-id, signatures & hardening flags |
| `recon_strings` | Yes | Streaming ASCII / UTF-16 / UTF-8 string extraction with classification, `grep` & paging |
| `recon_container` | Yes | ZIP-family & Electron ASAR entry listing (no extraction), framework fingerprints, native ABIs & risk flags |
| `recon_manifest` | Yes | Android / Apple / .NET / Java / Electron application manifests |
| `recon_js_app` | Yes | JS app bundles, source maps, endpoints, Electron security posture & masked secret hits |
| `recon_har` | Yes | Collapses HAR captures into an API surface (hosts, endpoint templates, auth, third-party hosts) |
| `recon_extract` | Write | Extracts a few entries into the workspace `.zhuye/recon/extract/`, rejecting traversal & encrypted entries |
| `recon_note_add` / `recon_note_list` | Write / Yes | Evidence ledger `.zhuye/recon/ledger.jsonl` (unknown / annotation / finding) |
| `recon_providers` / `recon_disasm` | Yes | Detects local disassemblers; bridges to one only when `allow_external_tools=true` |

## Safety Boundaries

- All reconnaissance tools are read-only; the only writers are `recon_extract` (workspace-bound) and `recon_note_add`.
- External tool bridging is off by default. When enabled, `recon_disasm` launches a PATH-resolved tool with fixed arguments, never through a shell, with a restricted target charset, timeout and output caps.
