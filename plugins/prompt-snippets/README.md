# prompt-snippets

面向 **ZhuYe-Desktop** 的 Tier 1 WASM 桌面端插件：跨工作区工程 Prompt 模板库、分类筛选、一键预填 Composer 与使用统计芯片。

## 能力与权限

- 视图：`snippets-dock`（Dock）、`snippets-sidebar`（侧栏）
- 命令（`⌘K`）：`open-snippets`、`prefill-review`、`prefill-debug`、`prefill-tests`
- 权限：`ui_contribute`、`storage_kv`、`agent_submit`（仅用于预填输入框，不主动提交回合）
- 自定义扩展：在 `UiNode::Input` 交互控件开放前，可通过插件设置 `custom_snippets`（JSON 数组）追加个人模板。

## 构建

```bash
bash scripts/build_plugin.sh --plugin prompt-snippets --package
```
