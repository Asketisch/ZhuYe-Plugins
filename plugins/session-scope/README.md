# session-scope —— 会话级最小权限文件系统边界守卫

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

灵感源自 `dsh.so` 上的 `@xarleyn/dsh-session-scope`，在 `PreToolUse` 层锁死会话读写范围于工作区与显式白名单，并保护 `vendor/`、`third_party/` 与只读 submodule 免遭误改。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `session-scope-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-scope-v0.1.0/zhuye-plugin-session-scope-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-scope-v0.1.0/zhuye-plugin-session-scope-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-scope-v0.1.0/zhuye-plugin-session-scope-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-scope-v0.1.0/zhuye-plugin-session-scope-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-scope-v0.1.0/zhuye-plugin-session-scope-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-scope-v0.1.0/zhuye-plugin-session-scope-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-scope-v0.1.0/zhuye-plugin-session-scope-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/session-scope-v0.1.0/zhuye-plugin-session-scope-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_session_scope_plugin.sh
zhuye plugin install plugins/session-scope --scope user
zhuye plugin enable session-scope@inline
```

## 暴露的 MCP 工具与 Hook

| 工具 / Hook | 只读 | 说明 |
|---|---|---|
| `PreToolUse` (`zhuye-scope-hook`) | — | 守卫 `read` / `write` / `edit` / `delete` / `notebook_edit` / `grep` / `glob` |
| `scope_status` / `scope_check_path` | 是 | 查看生效边界规则并预检任意路径 |
| `scope_init_policy` | 否 | 生成 `.zhuye/scope.json` 项目策略模板 |
| `scope_audit_summary` | 是 | 汇总 `$ZHUYE_HOME/session-scope/audit.jsonl` 越界拦截统计 |

## 安全边界说明

- 默认 `mode = "enforce"` 下采用**失败关闭**：畸形/空事件载荷、缺少路径参数、缺少或非法 `/ctx/workspace`、损坏的 `ZHUYE_PLUGIN_CONFIG_JSON` 以及无效 glob 规则均返回 `deny`。
- 本插件仅拦截 `hooks.json` 声明的文件工具（`read` / `write` / `edit` / `delete` / `notebook_edit` / `grep` / `glob`），**不拦截内置 `bash`、独立 `shell` MCP 插件及其他未匹配的外部 MCP 工具**；高权限执行面需依赖宿主审批与 `env_clear` 沙箱。
