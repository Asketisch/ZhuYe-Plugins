---
name: sre-triage
description: 基础设施、端口冲突、超大日志故障定位与 Docker/Kubernetes 只读排障技能。排查本地服务启动失败、端口被占、容器 CrashLoop 或海量日志报错聚类时使用。
triggers:
  - docker
  - kubernetes
  - k8s
  - 端口占用
  - 日志分析
  - infra
  - 排障
---

# Infra Ops 排障工作流

1. **端口冲突一步到位**：遇到 `Address already in use`，直接调 `infra_port_probe` 找出具体监听 PID/进程，不必跨平台手写 `lsof`/`netstat`。
2. **大日志不直接 read**：面对几十 MB 或 `.gz` 压缩日志，先用 `infra_log_analyze` 按指纹聚类报错与统计级别分布，再精确定位样本。
3. **安全只读隔离**：Docker 与 K8s 检查默认只读（且 Docker Env 值自动打码）；任何容器启停都受 `allow_container_mutations` 门控。
