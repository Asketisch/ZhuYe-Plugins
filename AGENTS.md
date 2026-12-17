# ZhuYe-Plugins 仓库治理与开发契约

## 目录结构

- `plugins/`：全部独立插件包目录（`plugin.toml`、`.mcp.json`、`commands/`、`skills/`、`hooks/`、`README*.md`）与单一事实源 `plugins/catalog.toml`（按 `hosts = ["cli", "desktop"]` / `["cli"]` / `["desktop"]` 区分宿主适用性）。
- `crates/`：独立插件二进制与协议支持 crate（`kms`、`shell`、`git-tools`、`computer-use`、`browser`、`code-search`、`memory-distill`、`remote-ipc`、`remote-host`）。
- `wit/`：`zhuye:plugin` WASM 组件 WIT 接口定义，供 `plugins/plugin-demo/wasm` 独立编译。
- `scripts/`：统一插件构建与多架构打包脚本（`package_plugin.sh`、`build_plugin.sh`、`build_*_plugin.sh`）、目录同步器（`sync_catalog.py`）、变更探测器（`detect_changed_plugins.py`）与校验汇总（`merge_release_checksums.py`）。
- `.claude-plugin/marketplace.json` & `plugins-index.json`：由 `scripts/sync_catalog.py` 自动生成的机器可读索引。

## 核心不变量

1. **版本单一真源**：每个可发布插件的 `plugins/<dir>/plugin.toml` 与对应 `crates/<pkg>/Cargo.toml` 版本必须严格一致；`plugins/catalog.toml` 的 `release_tag` 必须为 `<dir>-v<version>`。
2. **宿主隔离与协同**：
   - `browser` 为 CLI 专用（`hosts = ["cli"]`），Desktop 使用内置 CEF OSR `browser-host`。
   - `remote-connect` 为 Desktop 专用（`hosts = ["desktop"]`），`crates/remote-ipc` 必须与 `Asketisch/ZhuYe-Desktop/crates/remote-ipc` 保持线格式协议同步。
3. **单一发布产物规则**：每次插件发版只构建目标插件，必须同时产出各目标 `.tar.gz`、Windows `.zip`、`.sha256` sidecar 与合并且经文件内容复算的 `SHA256SUMS.txt`，且设置 `make_latest: 'false'`；目录级索引经浮动 `catalog` tag 对外提供。
4. **本地提交前自检**：
   - `python3 scripts/sync_catalog.py --check`
   - `python3 -m unittest discover -s tests -v`
   - `cargo check --workspace --all-targets` & `cargo test --workspace`
