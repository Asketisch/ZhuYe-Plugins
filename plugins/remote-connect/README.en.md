# remote-connect Plugin (ZhuYe-Desktop only)

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

Standalone **Sidecar + MCP** extension for [ZhuYe-Desktop](https://github.com/Asketisch/ZhuYe-Desktop) (`remote-host` / `zhuye-remote-host`): provides Tailscale P2P same-account workspace/session sharing, a **zero-build Mobile Web PWA (with QR code)**, and SSH remote host provisioning. Clean Desktop installs ship zero listening sockets or network probes until installed and enabled.

## Mobile Web Control (Tailscale)

When `remote-connect` is enabled, it serves a built-in zero-dependency mobile web UI on the same port (`http://<tailscale-ip-or-dns>:4732/mobile`, gated by `enable_mobile_web`, enabled by default):

- **Live Desktop sessions**: Attaches to foreground/background Desktop sessions (disconnect or `Op::Shutdown` never cancels the host session), with bounded in-flight streaming preview, messaging, mid-turn `Steer`, interrupt, compact, and rename.
- **Approvals & prompts**: Tool/Hook/Plan approvals, `AskUserQuestion`, `AskUserInput`, and MCP elicitation cards.
- **Workspace & PTY**: File browser/editor, search, Git status/diff/stage/commit, and interactive PTY terminal (all mutations and PTY dynamically gated by `allow_remote_write`).
- **Security**: `same-user-auto` blocks non-Tailnet clients even on static assets (`403`); direct loopback requests require a configured `auth_token` (`401` when missing), and proxied loopback requests (e.g. `tailscale serve --bg 4732` forwarding to `127.0.0.1`) return `403` without `auth_token` and are rejected under `same-user-plus-token` because WHOIS cannot verify the forwarded peer. Token modes exchange tokens for `HttpOnly; SameSite=Strict` cookies with same-origin CSRF/CSWSH checks. For HTTPS PWA install & voice input, configure `auth_token` first before running: `tailscale serve --bg 4732`.

## Download & Install

- **In ZhuYe-Desktop**: Open **Extensions Center** and click **Download & Install** on the `remote-connect` card; Desktop downloads the matching archive and `SHA256SUMS.txt` directly from `Asketisch/ZhuYe-Plugins`.
- **Manual**: Grab `zhuye-plugin-remote-connect-<version>-<triple>.tar.gz` (or `.zip` on Windows) from [remote-connect Releases](https://github.com/Asketisch/ZhuYe-Plugins/releases?q=remote-connect-v).

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `remote-connect-v0.1.5`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.5/zhuye-plugin-remote-connect-0.1.5-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.5/zhuye-plugin-remote-connect-0.1.5-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.5/zhuye-plugin-remote-connect-0.1.5-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.5/zhuye-plugin-remote-connect-0.1.5-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.5/zhuye-plugin-remote-connect-0.1.5-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.5/zhuye-plugin-remote-connect-0.1.5-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.5/zhuye-plugin-remote-connect-0.1.5-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/remote-connect-v0.1.5/zhuye-plugin-remote-connect-0.1.5-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_remote_connect_plugin.sh --package
```
