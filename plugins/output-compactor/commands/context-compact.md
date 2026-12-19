---
description: 查看 Output Compactor 压缩节省账本与近期已归档的 FTS5 文档列表。
---

请并行调用 `ctx_stats` 与 `ctx_list_docs`，汇报：
1. 累计压缩事件数、总节省字节数、总体压缩率与估算节省 Token 数；
2. 按命令分类（test_runner / git_diff / build_lint / grep_search 等）的节省排名；
3. 近期可检索的 `doc_id` 列表及清理建议。
