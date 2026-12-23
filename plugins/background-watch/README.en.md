# background-watch — Event-Driven Background Process Watcher

<p align="center"><a href="README.md">中文</a> · <b>English</b></p>

An in-process `RuntimePlugin` compiled directly into `ZhuYe` and `ZhuYe-Desktop` (**no separate download required**). **Enabled by default** and hot-reloadable.

## Capabilities & Toggle

- When enabled: registers `background_wait` and `background_kill`, adds a `PostToolUse` anti-polling hint hook when `bash` spawns a background job, and wakes the model automatically when background tasks finish while idle.
- When disabled: add `"background-watch"` to `[plugins].disabled_plugins` or run `zhuye plugin disable background-watch` to unload both tools and auto-wake with zero prompt overhead.

## Configuration (`plugin.toml`)

| Key | Default | Description |
|---|---|---|
| `auto_wake_on_finish` | `true` | Automatically wake the model when a background job finishes while idle |
| `include_failed` | `true` | Deliver notifications/wakes on non-zero exit codes |
| `default_wait_timeout_ms` | `120000` | Default timeout for `background_wait` (`1000..=600000` ms) |
| `kill_tool_enabled` | `true` | Expose the `background_kill` termination tool |
