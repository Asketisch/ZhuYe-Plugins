---
name: docs-lookup
description: 对标 Context7 的实时文档查证规范：使用不熟悉的 Rust/npm/Python 库或 Web API 前先查最新文档，避免调用已废弃接口。
triggers:
  - context7
  - docs
  - mdn
  - docs.rs
  - llms.txt
  - 查文档
  - 最新文档
---

# Docs Lookup 查证规范

1. **先查最新版本**：写依赖调用代码前用 `docs_fetch_library(library=..., topic=...)` 或 `docs_search_mdn` 核对当前最新 API 签名。
2. **优先 `llms.txt`**：对于现代框架文档站，优先使用 `docs_fetch_llms_txt` 节省 Token。
