---
name: modern-web-guidance
description: 编写或评审 HTML/CSS/JavaScript/Web UI 代码时，优先查阅离线现代 Web 平台标准指南（Baseline 特性、原生 UI 组件、INP 性能、无障碍与安全基线），避免引入过时 workaround 与冗余 JS 依赖。
triggers:
  - html
  - css
  - dialog
  - popover
  - subgrid
  - container query
  - view transition
  - oklch
  - inp
  - modern web
  - 网页研究
  - youtube 字幕
  - arxiv
---

# Modern Web Guidance & Research 规范

1. **优先原生平台原语**：实现模态框、气泡菜单、手风琴、容器自适应、父级状态选择器与表单校验时，先调用 `web_guidance_search` / `web_guidance_get` 查阅 Baseline 原生方案。
2. **结构化研究省 Token**：查论文/百科/依赖包/仓库时优先用 `research_lookup_entity`，查站内文档目录优先抓 `llms.txt` 或 Sitemap（`research_feed`），抓文章正文用 `research_fetch_clean` 并可传 `focus_keyword`。
3. **离线降级透明**：若 YouTube 无公开字幕或 PDF 为纯扫描图片，如实说明限制，不臆造内容。
