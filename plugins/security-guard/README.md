# security-guard —— 密钥防泄露、依赖 CVE 与 SAST 安全插件

<p align="center">  <b>中文</b> · <a href="README.en.md">English</a>  </p>

集工作区密钥扫描（严格掩码回显）、Lockfile 依赖与 OSV.dev CVE 审计、多语言轻量 SAST、JWT/哈希校验及 `PreToolUse` 写入防泄露 Hook 于一体的安全护栏插件。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `security-guard-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/security-guard-v0.1.0/zhuye-plugin-security-guard-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/security-guard-v0.1.0/zhuye-plugin-security-guard-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/security-guard-v0.1.0/zhuye-plugin-security-guard-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/security-guard-v0.1.0/zhuye-plugin-security-guard-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/security-guard-v0.1.0/zhuye-plugin-security-guard-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/security-guard-v0.1.0/zhuye-plugin-security-guard-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/security-guard-v0.1.0/zhuye-plugin-security-guard-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/security-guard-v0.1.0/zhuye-plugin-security-guard-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_security_guard_plugin.sh
zhuye plugin install plugins/security-guard --scope user
zhuye plugin enable security-guard@inline
```

## 暴露的 MCP 工具与 Hook

| 工具 / Hook | 只读 | 说明 |
|---|---|---|
| `sec_scan_secrets` | 是 | 扫描文件/目录/文本中的硬编码凭据与高熵密钥（严格打码） |
| `sec_audit_dependencies` | 是 | 解析 `Cargo.lock`/`package-lock.json`/`requirements.txt`/`go.mod` 并查 OSV CVE |
| `sec_scan_sast` | 是 | 多语言静态安全反模式扫描（Rust/JS/TS/Python/Dockerfile/GHA） |
| `sec_inspect_crypto` | 是 | JWT 解码/验签、SHA-256/SHA-512 与 HMAC-SHA256 工具 |
| `PreToolUse` (`zhuye-sec-hook`) | — | 在 `write`/`edit` 时实时预警（`warn`）或拦截（`block`）疑似明文密钥 |
