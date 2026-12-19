# free-search —— 免 API Key 多引擎聚合网页搜索插件

<p align="center"><b>中文</b> · <a href="README.en.md">English</a></p>

对标 `dshmarket.com` 下载榜前列 `dsh-free-search`（26.7 万/30d）与 `dsh-union-search`（31 万/30d），零 API Key 聚合 **DuckDuckGo、Bing、HackerNews、StackOverflow、Wikipedia** 并执行 RRF（k=60）去重融合排序。

## 下载与安装

<!-- BEGIN:PLUGIN_DOWNLOADS_ZH -->
| 平台 | 架构 | 格式 | 下载链接（当前独立 Tag `free-search-v0.1.0`） |
|---|---|---|---|
| macOS | Apple Silicon (`arm64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/free-search-v0.1.0/zhuye-plugin-free-search-0.1.0-aarch64-apple-darwin.tar.gz) |
| macOS | Intel (`x86_64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/free-search-v0.1.0/zhuye-plugin-free-search-0.1.0-x86_64-apple-darwin.tar.gz) |
| Linux | `x86_64` | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/free-search-v0.1.0/zhuye-plugin-free-search-0.1.0-x86_64-unknown-linux-gnu.tar.gz) |
| Linux | `arm64` (`aarch64`) | `.tar.gz` | [📦 下载](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/free-search-v0.1.0/zhuye-plugin-free-search-0.1.0-aarch64-unknown-linux-gnu.tar.gz) |
| Windows | `x86_64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/free-search-v0.1.0/zhuye-plugin-free-search-0.1.0-x86_64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/free-search-v0.1.0/zhuye-plugin-free-search-0.1.0-x86_64-pc-windows-msvc.zip) |
| Windows | `arm64` | `.tar.gz` / `.zip` | [📦 .tar.gz](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/free-search-v0.1.0/zhuye-plugin-free-search-0.1.0-aarch64-pc-windows-msvc.tar.gz) · [.zip](https://github.com/Asketisch/ZhuYe-Plugins/releases/download/free-search-v0.1.0/zhuye-plugin-free-search-0.1.0-aarch64-pc-windows-msvc.zip) |
<!-- END:PLUGIN_DOWNLOADS_ZH -->

## 从源码构建

```bash
./scripts/build_free_search_plugin.sh
zhuye plugin install plugins/free-search --scope user
zhuye plugin enable free-search@inline
```

## 暴露的 MCP 工具

| 工具 | 只读 | 说明 |
|---|---|---|
| `free_search` | 是 | 多引擎免 Key 检索 + RRF 融合排序 + TTL 缓存 |
| `free_search_news` | 是 | 按时间倒序检索 HackerNews 最新技术动态 |
| `free_search_engines` | 是 | 查看当前启用的引擎清单与缓存配置 |
