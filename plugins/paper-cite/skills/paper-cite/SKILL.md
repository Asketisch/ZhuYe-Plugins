---
name: paper-cite
description: 收集论文/技术文章至 Reading Inbox、校验 BibTeX 文件、解析 DOI 并输出 APA/IEEE/MLA/GB/T 7714 标准引用与文献综述对比表。
triggers:
  - bibtex
  - citation
  - doi
  - reading inbox
  - 文献
  - 引用格式
  - gb/t 7714
---

# Paper Cite 文献与引用规范

1. **先查重再入库**：新增论文前若仅知 DOI，先调 `cite_lookup_doi` 获取规范元数据，再调 `cite_add`（会自动去重）。
2. **输出严谨**：导出论文列表或撰写综述前先运行 `cite_parse_bibtex` 校验字段完整性与括号平衡。
