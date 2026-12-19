---
name: notify-bridge
description: 长耗时构建、批量重构或后台目标完成后，通过飞书/企业微信/钉钉/Slack/Discord/Telegram/桌面原生弹窗向用户推送结构化进度通知。
triggers:
  - notify
  - feishu
  - wecom
  - dingtalk
  - slack
  - telegram
  - 通知
  - 飞书
  - 钉钉
---

# Notify Bridge 使用规范

1. **只推关键里程碑**：完成重大任务、遇到阻断性错误或等待人工决策时调用 `notify_send`，避免高频刷屏。
2. **绝不泄露密钥**：通知正文禁止包含明文 API Key、密码或私人 `.env` 内容。
