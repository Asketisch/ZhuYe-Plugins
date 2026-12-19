# api-client — HTTP / REST / GraphQL / OpenAPI / Webhook Studio

<p align="center">  <a href="README.md">中文</a> · <b>English</b>  </p>

Pure-Rust API debugging studio for ZhuYe CLI and ZhuYe-Desktop featuring SSRF protection, Bearer/Basic/HMAC-SHA256 auth, saved environment profiles, OpenAPI `$ref` inspection, structural JSON response diffing, and an ephemeral local webhook catcher.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `api-client-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/api-client-v0.1.0/zhuye-plugin-api-client-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/api-client-v0.1.0/zhuye-plugin-api-client-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/api-client-v0.1.0/zhuye-plugin-api-client-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/api-client-v0.1.0/zhuye-plugin-api-client-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/api-client-v0.1.0/zhuye-plugin-api-client-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/api-client-v0.1.0/zhuye-plugin-api-client-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/api-client-v0.1.0/zhuye-plugin-api-client-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/api-client-v0.1.0/zhuye-plugin-api-client-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_api_client_plugin.sh
zhuye plugin install plugins/api-client --scope user
zhuye plugin enable api-client@inline
```

## Exposed MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `api_request` | No | Execute HTTP/REST/GraphQL calls with auth, env templating, and path extraction |
| `api_batch_compare` | No | Concurrently compare status, latency, and recursive JSON diff between two endpoints |
| `api_openapi_inspect` | Yes | Parse OpenAPI 3.x/Swagger 2.0 JSON specs with `$ref` schema resolution |
| `api_env_manage` | No | Manage saved environment profiles with masked secret previews |
| `api_webhook_listen` | No | Start an ephemeral `127.0.0.1` HTTP webhook/OAuth callback catcher |
| `api_webhook_inspect` | Yes | Inspect active listeners and captured webhook requests |
| `api_webhook_stop` | No | Stop one or all local webhook listeners |
