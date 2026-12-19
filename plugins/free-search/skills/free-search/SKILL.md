---
name: free-search
description: 在未配置 Brave Search API Key 时使用免 Key 多引擎聚合搜索（DuckDuckGo/Bing/HN/SO/Wikipedia + RRF 融合）查找最新技术信息。
triggers:
  - free search
  - web search
  - duckduckgo
  - stackoverflow
  - hackernews
  - 免费搜索
  - 聚合搜索
---

# Free Search 使用规范

1. **无 Key 默认首选**：遇到未配 `BRAVE_API_KEY` 或 `web_search` 不可用时，直接调用 `free_search`。
2. **查近期动态用 `free_search_news`**：针对最新发布、安全公告或社区热议，用 HN 按时间排序源获取最新线索。
