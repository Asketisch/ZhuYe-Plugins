---
name: remote-connect
description: 协助诊断和使用烛夜 Remote Connect 扩展的 Tailscale P2P 同账号共享工作区与 SSH 远程会话接入。
triggers:
  - tailscale
  - remote-connect
  - ssh remote
  - 远程连接
  - 共享工作区
---

# Remote Connect 远程协同扩展

你可以通过 `remote-connect` 扩展提供的 MCP 工具检查本机 Tailscale 状态、手动探测 `IP[:port]` 对端以及列出已配置的 SSH 主机：

1. **本机 Tailscale 状态**：调用 `tailscale_status` 获取 CGNAT IPv4/IPv6、登录账号与发现的同账户节点。
2. **手动节点直连探测**：调用 `tailscale_probe_peer(target="100.107.6.115:4732")` 直接探测指定对端 `/status` 与共享工作区清单（不依赖系统 CLI 广播）。
3. **SSH 主机清单**：调用 `remote_list_ssh_hosts` 查看已保存的 SSH 别名、地址、端口及默认目录（不包含任何明文密码）。
