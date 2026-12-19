---
name: openwiki-maintainer
description: 增量生成、检索、校验并补充代码库 OpenWiki 文档（保留 `BEGIN:NOTES` 人工/Agent 叙述区块）。在接手陌生仓库、架构重构后同步文档或导出 AGENTS.md 导航时使用。
triggers:
  - openwiki
  - wiki
  - codebase docs
  - architecture graph
  - 模块依赖图
  - 代码库百科
---

# OpenWiki 代码库文档维护规范

1. **先读状态再同步**：优先 `openwiki_status` 检查是否过期；执行 `openwiki_sync` 时仅重写源码哈希变化的模块页，绝不触碰源代码。
2. **结构事实与叙述分离**：需要沉淀模块设计背景、不变量或排障心得时，一律通过 `openwiki_update_notes` 写入 `<!-- BEGIN:NOTES -->` 区块，确保下次同步零丢失。
3. **收尾必校验**：更新完毕运行 `openwiki_verify` 确认零死链、零孤儿页且 Mermaid 标签合规。
4. **AGENTS.md 渐进导航**：使用 `openwiki_export_agents_block` 输出精简导航块，交由用户确认后再合并入 `AGENTS.md`。
