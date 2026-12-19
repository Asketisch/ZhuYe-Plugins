---
description: 按极简工程纪律审计当前 git diff（长函数、嵌套、调试残留、吞错、缺失测试）。参数：[仓库路径] [base_ref]
---

请调用 `review_simplify_audit` 扫描当前 diff，按严重程度汇总最值得删减或简化的改动点，遵循“最小必要改动、不引入投机抽象”原则给出具体修改建议：

$ARGUMENTS
