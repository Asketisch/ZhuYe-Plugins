---
name: session-scope
description: 遵循最小权限工作区边界与只读目录保护策略，在跨仓库访问或初始化 `.zhuye/scope.json` 时使用。
triggers:
  - session-scope
  - scope.json
  - read-only dir
  - 工作区隔离
  - 只读保护
---

# Session Scope 边界规范

1. **严禁越界试探**：当 `[session-scope:*]` 拦截某路径时，先通过 `scope_status` 查看授权范围；如需合法跨目录协作，提示用户确认后再更新 `.zhuye/scope.json`。
2. **保护只读镜像**：`vendor/**`、`third_party/**` 与只读 submodule（如 `zhuye-agent/**`）默认只读，切勿试图绕过修改。
