---
name: safety-guard
description: 执行高危 shell/git/数据库/基础设施命令前进行安全预检与替代方案规划；与 safety-net PreToolUse Hook 协同保护工作区与凭据文件。
triggers:
  - safety-net
  - safety check
  - reset --hard
  - force push
  - rm -rf
  - 安全防护
  - 防误删
---

# Safety Net 操作安全规范

1. **先预检后执行**：对涉及批量删除、历史改写、基础设施变更或数据库 DDL 的命令，先调用 `safety_check_command` 验证风险。
2. **尊重拦截替代建议**：遇到 `PreToolUse` 返回 `[safety-net:*]` 拦截时，优先采用提示的安全替代命令（例如 `git push --force-with-lease`、`git stash push -u`、`git clean -nd`），**禁止**通过 `eval` / `sh -c` / Base64 编码绕过规则。
3. **保护凭据读取**：排查配置请优先读取 `.env.example` / `.env.sample`，切勿直接读取 `.env`、SSH 私钥或云凭据文件。
4. **项目级定制**：可在仓库根目录放置 `.zhuye/safety-net.json` 维护 `disabled_rules` / `extra_block_patterns` / `allow_command_substrings`。
