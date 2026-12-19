---
name: context-compaction
description: 处理超大日志、测试输出与编译结果时，利用本地 SQLite FTS5 沙箱检索代替全文读入上下文，最大化延长长会话有效窗口。
triggers:
  - context
  - compact
  - fts5
  - bm25
  - token
  - ctx_search
  - 上下文压缩
  - 省 token
---

# Output Compactor 上下文节流规范

1. **大文件先索引再检索**：遇到超过数千行的日志或报告文件时，优先调用 `ctx_index_file` 入库，再用 `ctx_search` + `ctx_get_chunk` 精读命中的少量行，避免全文灌入上下文。
2. **回查被折叠的命令输出**：当工具结果末尾出现 `[output-compactor: ... doc_id=N]` 时，无需重跑耗时的测试或构建命令，直接 `ctx_search(doc_id=N, query=...)` 取回缺失细节。
3. **定期统计与清理**：通过 `/context-compact` 查看压缩收益，必要时用 `ctx_prune` 清理过期归档。
