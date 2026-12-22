# focus-companion

面向 **ZhuYe-Desktop** 的 Tier 1 WASM 专注计时伴侣：支持番茄钟（25m / 50m / 5m / 15m）、状态栏倒计时芯片、`TimerTick` 驱动、本地通知提醒与会话统计图表。

## 能力与权限

- 视图：`focus-dock`（Dock）、`focus-sidebar`（侧栏）
- 命令（`⌘K`）：`open-focus`、`start-focus-25`、`start-break-5`、`complete-session`、`reset-timer`
- 权限：`ui_contribute`、`storage_kv`、`notifications`（均为低风险权限，无网络、无工作区读写）

## 构建

```bash
bash scripts/build_plugin.sh --plugin focus-companion --package
```
