---
name: edit-lens
description: 改完文件想知道有没有引入新问题、需要判断某条诊断是否值得修，或要配置 / 排查项目 linter 时，使用 edit-lens 的即时诊断、工具探测与基线历史。
---

# 编辑后即时诊断规范

- **钩子已经替你跑过**：`write` / `edit` 之后若注入了 `[edit-lens]` 提示，那里面列出的就是这次新出现的诊断；没有提示说明没有新问题，不必再主动重跑 lint。
- **先修错误再清理格式**：`json-syntax`、`toml-syntax`、`merge-conflict-marker` 和 linter 的 error 会直接导致失败，优先处理；行尾空白、缩进风格这类交给格式化器。
- **诊断只针对工作区内的文本文件**：锁文件、压缩生成物、二进制、超过 2 MiB 或单行超过 1 MiB 的文件会被跳过，这是有意的，不要为此放宽限制。
- **外部工具只用项目已装的**：工具是否参与取决于项目里有没有对应配置（如 `eslint.config.js`、`.prettierrc`、`pyproject.toml` 的 `[tool.ruff]`），可执行文件只从 `node_modules/.bin` 或 PATH 查找。用 `lens_tools` 看探测结果，不要假设某个工具一定存在。
- **共享时间预算**：全部外部工具共用 `timeout_secs`，超时的工具会被终止并记为跳过。需要完整结果时用 `lens_check` 手动跑，而不是把预算调得很大。
- **自动写回只限格式化器**：`auto_fix` 与 `fix=true` 只会运行 prettier / ruff format / rustfmt；linter 的自动修复会改动语义，一律不跑。
- **同一问题只提醒一次**：基线记录了已报告过的诊断，修掉后再次出现才会重新提醒。想重新看到全部问题用 `lens_baseline(action="forget", path=…)`。
