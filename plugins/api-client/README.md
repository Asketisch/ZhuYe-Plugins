# api-client —— HTTP / REST / GraphQL / OpenAPI / Webhook 调试插件

<p align="center">  <b>中文</b> · <a href="README.en.md">English</a>  </p>

专为 ZhuYe CLI 与 ZhuYe-Desktop 打造的纯 Rust API 调试工作台：内置 SSRF 防护、Bearer/Basic/HMAC-SHA256 签名、环境变量模板、OpenAPI 3.x `$ref` 解析、双环境 JSON 结构 Diff 与本地临时 Webhook 回调捕获器。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `api-client-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/api-client-v0.1.0/zhuye-plugin-api-client-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/api-client-v0.1.0/zhuye-plugin-api-client-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/api-client-v0.1.0/zhuye-plugin-api-client-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/api-client-v0.1.0/zhuye-plugin-api-client-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/api-client-v0.1.0/zhuye-plugin-api-client-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/api-client-v0.1.0/zhuye-plugin-api-client-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/api-client-v0.1.0/zhuye-plugin-api-client-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/api-client-v0.1.0/zhuye-plugin-api-client-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_api_client_plugin.sh
zhuye plugin install plugins/api-client --scope user
zhuye plugin enable api-client@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `api_request` | 否 | 发送 HTTP/REST/GraphQL 请求，支持鉴权、环境模板与 JSON 路径抽取 |
| `api_batch_compare` | 否 | 并发对比两个端点的状态码、耗时与深层 JSON Diff |
| `api_openapi_inspect` | 是 | 解析 OpenAPI 3.x/Swagger 2.0 JSON 与 `$ref` 参数/响应 Schema |
| `api_env_manage` | 否 | 管理 `$ZHUYE_HOME/api-client/envs.json` 环境变量档案 |
| `api_webhook_listen` | 否 | 启动仅监听 `127.0.0.1` 的临时 HTTP Webhook 捕获器 |
| `api_webhook_inspect` | 是 | 查询活跃监听器与已捕获的回调请求 |
| `api_webhook_stop` | 否 | 停止指定或全部本地 Webhook 监听器 |
