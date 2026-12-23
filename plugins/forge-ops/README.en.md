# forge-ops — GitHub / GitLab PR, CI & Release Notes Workbench

<p align="center">  <a href="README.md">中文</a> · <b>English</b>  </p>

Equips ZhuYe CLI and ZhuYe-Desktop with native GitHub/GitLab integration: auto-detect git remotes, inspect Pull Requests / Merge Requests, filter issues, check GitHub Actions / GitLab CI pipeline runs, and generate grouped Conventional Commits release notes completely offline.

## Download & Install

<!-- BEGIN:PLUGIN_DOWNLOADS_EN -->
| OS | Arch | Format | Download (tag `forge-ops-v0.1.0`) |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/forge-ops-v0.1.0/zhuye-plugin-forge-ops-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/forge-ops-v0.1.0/zhuye-plugin-forge-ops-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/forge-ops-v0.1.0/zhuye-plugin-forge-ops-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 Download](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/forge-ops-v0.1.0/zhuye-plugin-forge-ops-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/forge-ops-v0.1.0/zhuye-plugin-forge-ops-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/forge-ops-v0.1.0/zhuye-plugin-forge-ops-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/forge-ops-v0.1.0/zhuye-plugin-forge-ops-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/forge-ops-v0.1.0/zhuye-plugin-forge-ops-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_EN -->

## Build From Source

```bash
./scripts/build_forge_ops_plugin.sh
zhuye plugin install plugins/forge-ops --scope user
zhuye plugin enable forge-ops@inline
```

## Exposed MCP Tools

| Tool | Read-Only | Description |
|---|---|---|
| `forge_repo_detect` | Yes | Detect provider (`github`/`gitlab`), repo slug, and current branch |
| `forge_pr_list` | Yes | List Pull Requests / Merge Requests by state |
| `forge_pr_inspect` | Yes | Inspect PR/MR metadata and changed files |
| `forge_issue_list` | Yes | Search Issues filtered by state and labels |
| `forge_ci_runs` | Yes | Query recent GitHub Actions runs or GitLab CI pipelines |
| `forge_release_notes` | Yes | Generate offline Markdown release notes from Conventional Commits |

## Authentication & Configuration

- `ZhuYe` hosts spawn stdio MCP servers after `env_clear()` and block `.mcp.json` from expanding host secret env vars. Set `github_token` / `gitlab_token` under `[plugins.config.forge-ops]` (or in your own `[mcp_servers.forge-ops].env`). The `GITHUB_TOKEN` / `GH_TOKEN` / `GITLAB_TOKEN` env fallback only applies when running the binary standalone.
- By default, tokens are sent only to `https://api.github.com` and `https://gitlab.com/api/v4` with redirects disabled. Self-hosted instances require `allow_custom_api_base = true` (HTTPS only; `allow_private_networks = true` is required for private/loopback or plain HTTP test stubs).
