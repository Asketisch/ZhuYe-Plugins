---
name: office-authoring
description: 结构化读写 Word (.docx)、Excel (.xlsx)、PowerPoint (.pptx)、检查 PDF 及处理/拼图图像技能。需要生成正式交付物文件或读取多 sheet 表格/公式/幻灯片备注时优先使用。
triggers:
  - docx
  - xlsx
  - pptx
  - word
  - excel
  - ppt
  - 幻灯片
  - 拼图
---

# Doc Studio 办公文档工作流

- **读 Office 优先用结构化工具**：读 Excel 用 `doc_xlsx_inspect`（可看公式与分 sheet），读 Word 用 `doc_docx_inspect`（可看大纲与二维表），读 PPT 用 `doc_pptx_inspect`（可看备注），不要退回纯文本抓取。
- **生成 Word**：把内容整理成结构化 Markdown（含标题层级、列表、代码块与表格），调用 `doc_docx_create`。
- **生成 Excel**：数值保持 JSON 数字类型，汇总行可直接写 Excel 公式（如 `=SUM(B2:B10)`）。
- **多图对比**：使用 `doc_image_process(mode="grid")` 将多张 UI 截图或对比图拼成网格总览。
