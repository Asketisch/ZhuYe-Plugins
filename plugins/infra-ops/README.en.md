# infra-ops — System Health, Ports, Streaming Log Analyzer & Docker/K8s Diagnostics

<p align="center">  <a href="README.md">中文</a> · <b>English</b>  </p>

Cross-platform SRE diagnostic plugin providing OS/toolchain health checks, TCP port-to-PID mapping, streaming `.log`/`.gz` error fingerprint clustering, and safe Docker/Kubernetes inspection.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `infra-ops-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/infra-ops-v0.1.0/zhuye-plugin-infra-ops-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/infra-ops-v0.1.0/zhuye-plugin-infra-ops-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/infra-ops-v0.1.0/zhuye-plugin-infra-ops-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/infra-ops-v0.1.0/zhuye-plugin-infra-ops-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/infra-ops-v0.1.0/zhuye-plugin-infra-ops-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/infra-ops-v0.1.0/zhuye-plugin-infra-ops-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/infra-ops-v0.1.0/zhuye-plugin-infra-ops-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/infra-ops-v0.1.0/zhuye-plugin-infra-ops-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build from Source

```bash
./scripts/build_infra_ops_plugin.sh
zhuye plugin install plugins/infra-ops --scope user
zhuye plugin enable infra-ops@inline
```

## Exposed MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `infra_system_health` | Yes | Cross-platform OS, CPU, RAM, disk, and toolchain probe |
| `infra_port_probe` | Yes | Probe TCP ports and map local listening sockets to PID/process |
| `infra_log_analyze` | Yes | Stream `.log`/`.gz` logs, count severities, and cluster normalized error patterns |
| `infra_docker_inspect` | Yes | Read-only Docker `ps`, `compose_ps`, bounded `logs`, and secret-masked `inspect` |
| `infra_docker_action` | No | Start/stop/restart containers or Compose (gated by `allow_container_mutations`) |
| `infra_k8s_inspect` | Yes | Read-only `kubectl` diagnostics guarded by `allowed_k8s_contexts` |
