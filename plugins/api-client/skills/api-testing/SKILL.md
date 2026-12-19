---
name: api-testing
description: REST / GraphQL 接口调试、OpenAPI 探索、双环境对比与本地 Webhook 联调技能。当需要发送 POST/PUT/PATCH/DELETE、解析 OpenAPI JSON、校验鉴权签名或捕获本地回调时优先使用。
triggers:
  - openapi
  - swagger
  - graphql
  - webhook
  - curl
  - api-client
  - 接口调试
---

# API Client 联调工作流

1. **先读规格再调接口**：若有 OpenAPI 文件，先用 `api_openapi_inspect` 查明方法、路径与必填字段。
2. **复用环境模板**：跨环境测试优先用 `api_env_manage` 保存 `base_url`，请求中使用 `{{base_url}}/path` 并通过 `extract` 只抽取所需字段。
3. **本地服务门禁**：默认禁用私网/localhost；若需调用本机 `127.0.0.1` 测试服务而报错，提示用户在扩展配置中开启 `allow_private_networks`。
4. **本地回调调试**：联调 OAuth/Webhook 时，先用 `api_webhook_listen` 拿到 `http://127.0.0.1:<port>`，再用 `api_webhook_inspect` 检查真实载荷，结束后及时 `api_webhook_stop`。
