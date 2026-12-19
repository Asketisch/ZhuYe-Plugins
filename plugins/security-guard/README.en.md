# security-guard — Secret Scanner, Dependency CVE Auditor & SAST Guard

<p align="center">  <a href="README.md">中文</a> · <b>English</b>  </p>

Proactive security plugin combining masked secret scanning, Lockfile dependency + OSV.dev CVE auditing, multi-language SAST-lite rules, JWT/hash inspection, and a `PreToolUse` secret-write guard hook.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `security-guard-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/security-guard-v0.1.0/zhuye-plugin-security-guard-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/security-guard-v0.1.0/zhuye-plugin-security-guard-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/security-guard-v0.1.0/zhuye-plugin-security-guard-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/security-guard-v0.1.0/zhuye-plugin-security-guard-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/security-guard-v0.1.0/zhuye-plugin-security-guard-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/security-guard-v0.1.0/zhuye-plugin-security-guard-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/security-guard-v0.1.0/zhuye-plugin-security-guard-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/security-guard-v0.1.0/zhuye-plugin-security-guard-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_security_guard_plugin.sh
zhuye plugin install plugins/security-guard --scope user
zhuye plugin enable security-guard@inline
```

## Exposed Tools & Hooks

| Tool / Hook | Read-Only | Description |
|---|---|---|
| `sec_scan_secrets` | Yes | Scan files/dirs/text for leaked credentials with automatic masking |
| `sec_audit_dependencies` | Yes | Parse `Cargo.lock`/`package-lock.json`/`requirements.txt`/`go.mod` + OSV CVE query |
| `sec_scan_sast` | Yes | Lightweight static security anti-pattern checks (Rust/JS/Python/Docker/GHA) |
| `sec_inspect_crypto` | Yes | Decode/verify JWTs and compute SHA-256/SHA-512/HMAC-SHA256 digests |
| `PreToolUse` (`zhuye-sec-hook`) | — | Warn (`inject`) or block (`deny`) hardcoded secrets on `write`/`edit` |
