---
name: repo-pack
description: 对标 Repomix 的仓库上下文打包规范：在整体代码审查、迁移分析或跨模型交接前生成脱敏且受 Token 预算控制的代码摘要包。
triggers:
  - repomix
  - repo pack
  - pack repo
  - 打包仓库
  - 上下文打包
---

# Repo Pack 使用规范

1. **先估后打**：大型仓库务必先跑 `pack_estimate_tokens`，利用 `include_globs` 精确圈定目标子目录。
2. **默认脱敏**：始终保留 `mask_secrets = true`，避免把凭据打包发给外部模型。
