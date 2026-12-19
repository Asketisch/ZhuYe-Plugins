---
name: visual-reporting
description: 数据可视化图表、系统分层架构 SVG 与 Mermaid 语法预检技能。当需要用精确柱状/折线/饼环/热力/甘特图展示定量指标或绘制稳定无语法错误的架构图时使用。
triggers:
  - chart
  - svg
  - mermaid
  - diagram
  - 架构图
  - 图表
---

# Diagram Studio 可视化规范

1. **定量指标优先 SVG**：精确数值对比（如延迟 P50/P95/P99、模块耗时占比、甘特排期）优先用 `diagram_chart_svg` 输出精确 SVG，不要手拼粗糙 ASCII 图。
2. **输出 Mermaid 前先过校验**：复杂 `flowchart` / `sequenceDiagram` 可调用 `diagram_validate_mermaid` 消除未加引号 `()` / HTML `<br>` / 漏 `end` 等常见光栅化报错。
3. **自动出项目架构图**：探索新 Cargo 仓库时，用 `diagram_repo_graph` 一键输出 crate 依赖图。
