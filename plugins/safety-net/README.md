# safety-net —— 高危命令与敏感凭据读取 PreToolUse 防护网

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

灵感源自 `pi.dev` 生态高下载安全护栏 `cc-safety-net`，专为 **ZhuYe CLI 与 ZhuYe-Desktop** 打造的结构化 Shell `PreToolUse` 防护网插件，与 `security-guard`（写侧密钥防泄露）互补，守住 `bash`、`delete` 与 `read` 三道执行关口。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `safety-net-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/safety-net-v0.1.0/zhuye-plugin-safety-net-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/safety-net-v0.1.0/zhuye-plugin-safety-net-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/safety-net-v0.1.0/zhuye-plugin-safety-net-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/safety-net-v0.1.0/zhuye-plugin-safety-net-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/safety-net-v0.1.0/zhuye-plugin-safety-net-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/safety-net-v0.1.0/zhuye-plugin-safety-net-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/safety-net-v0.1.0/zhuye-plugin-safety-net-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/safety-net-v0.1.0/zhuye-plugin-safety-net-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_safety_net_plugin.sh
zhuye plugin install plugins/safety-net --scope user
zhuye plugin enable safety-net@inline
```

## 暴露的 MCP 工具与 Hook

| 工具 / Hook | 只读 | 说明 |
|---|---|---|
| `safety_check_command` | 是 | 结构化解析命令链、剥离 `sudo`/`env`/`sh -c`/`$(...)` 并返回命中规则与安全替代方案 |
| `safety_check_path` | 是 | 检查路径是否属于 `.env`、SSH 私钥、云凭据等敏感文件或受保护路径 |
| `safety_list_rules` | 是 | 列出全部内置规则、级别与当前生效配置 |
| `safety_audit_summary` | 是 | 汇总 `$ZHUYE_HOME/safety-net/audit.jsonl` 中的近期拦截与警告统计 |
| `PreToolUse` (`zhuye-safety-hook`) | — | 在 `bash` / `delete` / `read` 执行前拦截破坏性操作（支持 `standard` / `strict` / `warn` / `off` 四档） |

## 项目级自定义策略

可在工作区放置 `.zhuye/safety-net.json`：

```json
{
  "disabled_rules": ["git.branch-delete-force"],
  "extra_block_patterns": ["prod-migrate"],
  "allow_command_substrings": []
}
```
