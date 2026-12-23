# forge-ops —— GitHub / GitLab 协作与 Release Notes 工作台

<p align="center">  <b>中文</b> · <a href="README.en.md">English</a>  </p>

为 ZhuYe CLI 与 ZhuYe-Desktop 提供 GitHub/GitLab PR/MR 检索与详情检视、Issue 标签过滤、CI Actions / GitLab Pipelines 失败排查，以及纯离线 Conventional Commits Release Notes 生成能力。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `forge-ops-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/forge-ops-v0.1.0/zhuye-plugin-forge-ops-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/forge-ops-v0.1.0/zhuye-plugin-forge-ops-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/forge-ops-v0.1.0/zhuye-plugin-forge-ops-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/forge-ops-v0.1.0/zhuye-plugin-forge-ops-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/forge-ops-v0.1.0/zhuye-plugin-forge-ops-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/forge-ops-v0.1.0/zhuye-plugin-forge-ops-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/forge-ops-v0.1.0/zhuye-plugin-forge-ops-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/forge-ops-v0.1.0/zhuye-plugin-forge-ops-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_forge_ops_plugin.sh
zhuye plugin install plugins/forge-ops --scope user
zhuye plugin enable forge-ops@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `forge_repo_detect` | 是 | 自动识别当前 Git 仓库的平台、Slug 与当前分支 |
| `forge_pr_list` | 是 | 分页列举 GitHub PR / GitLab MR |
| `forge_pr_inspect` | 是 | 获取指定 PR/MR 的正文字段与变更文件明细 |
| `forge_issue_list` | 是 | 按状态与标签过滤 GitHub / GitLab Issues |
| `forge_ci_runs` | 是 | 查看 GitHub Actions Workflow Runs / GitLab Pipelines 状态 |
| `forge_release_notes` | 是 | 离线解析 `from_ref..to_ref` 提交生成分组 Release Notes |

## 认证与配置说明

- `ZhuYe` 宿主托管 MCP 进程默认执行 `env_clear()` 并拦截 `.mcp.json` 对宿主机凭据变量的展开。访问私有仓库或提高配额时，请在 `[plugins.config.forge-ops]` 中配置 `github_token` / `gitlab_token`（或由用户自行配置 `[mcp_servers.forge-ops].env`）；`GITHUB_TOKEN` / `GH_TOKEN` / `GITLAB_TOKEN` 环境变量回退**仅在独立运行二进制时生效**。
- 默认仅允许向官方 `https://api.github.com` 与 `https://gitlab.com/api/v4` 发送令牌，且拒绝跟随重定向；接入自建实例需显式设置 `allow_custom_api_base = true`（强制 HTTPS；仅内网测试/明文 HTTP 才同时设置 `allow_private_networks = true`）。
