---
description: 估算仓库 Token 分布并将核心模块打包为脱敏 XML/Markdown 上下文。参数：<仓库路径> [glob]
---

请先调用 `pack_estimate_tokens` 与 `pack_tree` 了解体积分布，再按需要调用 `pack_repository`（建议开启 `compress=true`）获取高信噪比上下文：

$ARGUMENTS
