# infra-ops —— 系统健康、端口映射、流式日志与 Docker/K8s 诊断插件

<p align="center">  <b>中文</b> · <a href="README.en.md">English</a>  </p>

跨平台系统诊断与运维排障工作台：一键采集 OS/工具链健康、映射监听端口到 PID 进程、流式聚类 `.log`/`.gz` 高频报错指纹，并提供带安全门控与 Env 脱敏的 Docker / Kubernetes 诊断工具。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `infra-ops-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/infra-ops-v0.1.0/zhuye-plugin-infra-ops-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/infra-ops-v0.1.0/zhuye-plugin-infra-ops-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/infra-ops-v0.1.0/zhuye-plugin-infra-ops-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/infra-ops-v0.1.0/zhuye-plugin-infra-ops-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/infra-ops-v0.1.0/zhuye-plugin-infra-ops-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/infra-ops-v0.1.0/zhuye-plugin-infra-ops-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/infra-ops-v0.1.0/zhuye-plugin-infra-ops-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/infra-ops-v0.1.0/zhuye-plugin-infra-ops-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_infra_ops_plugin.sh
zhuye plugin install plugins/infra-ops --scope user
zhuye plugin enable infra-ops@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `infra_system_health` | 是 | OS/CPU/内存/磁盘快照与本地开发运维工具链探测 |
| `infra_port_probe` | 是 | TCP 端口探测与监听端口 PID/进程映射（`lsof`/`ss`/`netstat`） |
| `infra_log_analyze` | 是 | 流式解析 `.log`/`.gz` 日志、统计等级分布并聚类报错指纹 |
| `infra_docker_inspect` | 是 | Docker 容器 `ps` / `compose_ps` / `logs` / Env 脱敏 `inspect` |
| `infra_docker_action` | 否 | 容器/Compose 启停（默认关闭，需 `allow_container_mutations = true`） |
| `infra_k8s_inspect` | 是 | `kubectl` 只读诊断（受 `allowed_k8s_contexts` 白名单保护） |
