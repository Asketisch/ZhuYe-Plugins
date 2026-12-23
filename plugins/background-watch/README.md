# background-watch —— 事件驱动后台进程监听插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

引擎内置的进程内 `RuntimePlugin`（无需单独下载），随 `ZhuYe` / `ZhuYe-Desktop` 主程序编译提供，**默认启用**，支持运行期热插拔与参数调节。

## 能力与开关

- 启用时：挂载 `background_wait` / `background_kill` 内置工具，在 `bash` 启动后台任务时注入防轮询提示的 `PostToolUse` 钩子，并开启回合空闲期后台任务结束自动唤醒续跑。
- 禁用时：在配置中设置 `[plugins].disabled_plugins = ["background-watch"]` 或执行 `zhuye plugin disable background-watch`，工具与唤醒逻辑立即卸载，零提示开销。

## 配置项（`plugin.toml`）

| 键 | 默认值 | 说明 |
|---|---|---|
| `auto_wake_on_finish` | `true` | 回合空闲期后台命令结束时自动唤醒模型续跑汇报 |
| `include_failed` | `true` | 非零退出码结束时同样投递通知/唤醒 |
| `default_wait_timeout_ms` | `120000` | `background_wait` 默认等待超时（`1000..=600000` ms） |
| `kill_tool_enabled` | `true` | 是否启用 `background_kill` 终止工具 |
