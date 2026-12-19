---
description: 为指定仓库增量同步 OpenWiki 并汇报新鲜度、循环依赖与链接校验结果。参数：[仓库绝对路径]
---

请先调用 `openwiki_sync` 同步目标仓库的 OpenWiki，再并行调用 `openwiki_verify` 与 `openwiki_export_agents_block`，总结模块结构、循环依赖告警（如有）与建议写入 `AGENTS.md` 的导航段：

仓库：$ARGUMENTS
