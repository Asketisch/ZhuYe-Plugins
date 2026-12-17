---
description: 查看本机 Tailscale 连通状态或直接探测对端共享工作区。参数：可选目标 IP / IP:port
---

你在协助用户诊断或使用 `remote-connect` 扩展提供的 Tailscale 同账号协同工作区功能：

用户输入：

$ARGUMENTS

执行建议：

1. 先调用 `tailscale_status` 检查本机 Tailscale 运行态、分配到的 CGNAT `100.x` IP 以及同账户在线对端。
2. 若用户提供了对端地址（如 `100.107.6.115` 或 `100.107.6.115:4732`），调用 `tailscale_probe_peer` 获取该节点在线状态、认证方式及开放的工作区目录。
3. 将检测结果、对端延迟、认证诊断与可接入工作区路径简洁汇报给用户；若本机扩展侧 Sidecar 尚未监听或端口被防火墙拦截，给出明确的排查步骤。
