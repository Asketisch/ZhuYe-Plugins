# ZhuYe-Plugins 仓库治理与开发契约

## 目录结构

- `plugins/`：全部独立插件包目录（`plugin.toml`、`.mcp.json`、`commands/`、`skills/`、`hooks/`、`README*.md`）与单一事实源 `plugins/catalog.toml`（按 `hosts = ["cli", "desktop"]` / `["cli"]` / `["desktop"]` 区分宿主适用性）。
- `crates/`：独立插件二进制、公共 MCP 运行时与协议支持 crate（`kms`、`shell`、`git-tools`、`computer-use`、`browser`、`code-search`、`memory-distill`、`remote-ipc`、`remote-host`、`plugin-mcp`、`data-workbench`、`api-client`、`doc-studio`、`diagram-studio`、`security-guard`、`infra-ops`、`repo-insights`、`session-insights`、`forge-ops`、`qa-bench`、`safety-net`、`output-compactor`、`openwiki`、`spec-review`、`web-research`、`error-procedures`、`session-scope`、`code-graph`、`notify-bridge`、`config-vault`、`paper-cite`、`free-search`、`docs-lookup`、`patch-apply`、`task-board`、`repo-pack`、`think-graph`、`bin-recon`、`agent-swarm`、`edit-lens`、`change-sandbox`、`frontend-design`、`dev-flow`）。
- `wit/`：`zhuye:plugin` WASM 组件 WIT 接口定义，供 `plugins/plugin-demo/wasm` 独立编译。
- `scripts/`：统一插件构建与多架构打包脚本（`package_plugin.sh`、`build_plugin.sh`、`build_*_plugin.sh`）、批量发布编排与单作业发布器（`plan_batch_release.py`、`publish_batch_releases.py`）、目录同步器（`sync_catalog.py`）、变更探测器（`detect_changed_plugins.py`）、校验汇总（`merge_release_checksums.py`）与本地发布预检（`release_preflight.sh`）。
- `tests/e2e/`：脱离宿主仓独立运行的插件 E2E 测试体系（零依赖宿主仿真 `harness.py`、并行编排 `run.py`、制品审计 `verify_archive.py`、双向覆盖率守卫 `check_coverage.py`、Rust ignore 审计 `check_ignored.py`、可选真实宿主冒烟 `host_smoke.py` 与 46 个逐插件脚本 `tests/e2e/plugins/<dir>.py`）。
- `plugins-index.json`：由 `scripts/sync_catalog.py` 自动生成的机器可读目录索引（已纳入 `.agents-map.json` 排除项，不参与治理发现），随浮动 `catalog` tag 对外发布。

## AGENTS.md 体系导航

本体系按渐进式披露组织：根篇常驻上下文，crate 篇按需展开。**修改任何 crate 前先读该目录的 `AGENTS.md`。**

| 想了解什么 | 读哪个入口 |
|---|---|
| KMS 本地知识库 wiki（grep 检索 / dream 固化 / 平台 I/O / MCP server） | [crates/kms/AGENTS.md](crates/kms/AGENTS.md) |
| 端侧 GGUF 记忆沉淀（两阶段整理 / 候选箱 / 本机 IPC / 双二进制） | [crates/memory-distill/AGENTS.md](crates/memory-distill/AGENTS.md) |
| `remote-host` Sidecar（远程互联能力承载进程） | [crates/remote-host/AGENTS.md](crates/remote-host/AGENTS.md) |
| 宿主 ↔ Sidecar 双向 IPC 线格式协议 | [crates/remote-ipc/AGENTS.md](crates/remote-ipc/AGENTS.md) |
| 近期踩坑与错题本 | [LESSONS.md](LESSONS.md) |

> 其余 crate（`shell` / `git-tools` / `computer-use` / `browser` / `code-search` / `plugin-mcp` 及扩展工作台插件族）与各插件目录暂无独立篇，契约集中在根篇与 `plugins/catalog.toml`；待出现真实跨边界契约或返工信号后再按需建篇。

## 核心不变量

1. **版本单一真源**：每个可发布插件的 `plugins/<dir>/plugin.toml` 与对应 `crates/<pkg>/Cargo.toml` 版本必须严格一致；`plugins/catalog.toml` 的 `release_tag` 必须为 `<dir>-v<version>`。
2. **宿主隔离与协同**：
   - `browser` 为 CLI 专用（`hosts = ["cli"]`），Desktop 使用内置 CEF OSR `browser-host`。
   - `remote-connect` 为 Desktop 专用（`hosts = ["desktop"]`），`crates/remote-ipc` 必须与 `Asketisch/ZhuYe-Desktop/crates/remote-ipc` 保持线格式协议同步。
   - **钩子契约（宿主 `zhuye-hooks`）**：同一事件下所有插件的钩子依次执行后合并，`Deny` 优先、注入全保留；命令型钩子 spawn 失败 / 超时 / 非零退出一律判 `Deny`（PostToolUse 的 `Deny` 不被消费）。只观察、不阻断的钩子必须经 `plugin_mcp::run_fail_open` 兜底 panic，并把自设用时预算压在 `hooks.json` 的 `timeout` 之下（`change-sandbox` / `edit-lens` 各有单测把预算与 `hooks.json` 对齐）。根 README 的钩子矩阵由 `scripts/sync_catalog.py` 生成，不手工编辑。
3. **单一发布产物规则**：每次插件发版只构建目标插件，必须同时产出各目标 `.tar.gz`、Windows `.zip`、`.sha256` sidecar 与合并且经文件内容复算的 `SHA256SUMS.txt`，且设置 `make_latest: 'false'`；目录级索引经浮动 `catalog` tag 对外提供。**触发口径（仅 Tag / 手动发版）**：平时 `push main` / PR 仅跑轻量 `ci.yml`，不自动构建多平台发布产物。**批量发版入口**：推送单个仓库级大版本 tag（`v<MAJOR>.<MINOR>.<PATCH>`）或 `workflow_dispatch` 触发 `release-batch.yml`，由 `scripts/plan_batch_release.py` 按 `runner` 分组合机（`macos-15` 同机可合并 `aarch64`/`x86_64`，每腿 ≤ 4 任务，防单 job 6 小时上限并接入 `Swatinem/rust-cache@v2`），经单作业 `publish`（`scripts/publish_batch_releases.py`）自动创建各 `<dir>-v<version>` tag 与 Release 后由 `refresh-catalog` 单点刷新索引；单插件热修可推送单个 `<dir>-v<version>` tag 触发 `release-plugin.yml`，但手动发版不得单次 push 超过 3 个 tag（GitHub Actions 对 >3 tag 的 push 触发不可靠，实测大量丢失，见 LESSONS.md）。
4. **独立 E2E 发布门禁（反假绿）**：每个可发布插件（`kind ∈ {"binary-release", "example", "desktop-tier0", "desktop-wasm"}`）必须在 `plugins/catalog.toml` 登记有效的 `e2e_script` 与 `e2e_tier`，且 `tests/e2e/plugins/<dir>.py` 经 `verify_archive.py` 在真实打包归档上通过后才允许发布；`sync_catalog.py --check`、`check_coverage.py --strict`、`resolve_release_matrix.py`、`plan_batch_release.py`、`publish_batch_releases.py` 与发布 workflow 均 fail-closed 阻断缺失或失败证明的插件。
5. **本地提交前自检**：
   - `python3 scripts/sync_catalog.py --check`
   - `python3 tests/e2e/check_coverage.py --strict`
   - `python3 -m unittest discover -s tests -v`
   - `cargo check --workspace --all-targets` & `cargo test --workspace`
   - `cargo build --workspace --bins && GATE_STRICT=1 python3 tests/e2e/run.py --all --from-target-dir target/debug --jobs 4 --strict`（或运行 `./scripts/release_preflight.sh --fast|--standard|--full`）

## 改动同步映射

| 代码改动 | 同步更新 |
|---|---|
| `crates/kms/**` | [crates/kms/AGENTS.md](crates/kms/AGENTS.md) |
| `crates/memory-distill/**` | [crates/memory-distill/AGENTS.md](crates/memory-distill/AGENTS.md) |
| `crates/remote-host/**` | [crates/remote-host/AGENTS.md](crates/remote-host/AGENTS.md)；改 `src/server/web/**` 或鉴权/HTTP/WS 行为时以本仓为插件发布真源并同步至 `Asketisch/ZhuYe-Desktop/crates/remote-host` |
| `crates/remote-ipc/**` | [crates/remote-ipc/AGENTS.md](crates/remote-ipc/AGENTS.md)；改协议字段时并查 remote-host 篇与不变量 2 的 Desktop 同步要求 |
| `plugins/catalog.toml` 或任一 `plugins/<dir>/plugin.toml` 版本 | 根篇「核心不变量」1/2；跑 `python3 scripts/sync_catalog.py --check` |
| `.github/workflows/**` | 根篇「单一发布产物规则」与 `tests/test_workflows.py` 守卫；踩坑见 [LESSONS.md](LESSONS.md) |
| `plugins/*/hooks/hooks.json` 或任一钩子二进制的入口 / 预算 | 根篇核心不变量 2 的钩子契约；改 `timeout` 时同步对齐钩子的自设预算（`crates/change-sandbox/tests/shadow.rs`、`crates/edit-lens/tests/lens.rs`）；跑 `python3 scripts/sync_catalog.py` 刷新钩子矩阵 |
| `plugins/*/.mcp.json`、`plugins/*/skills/**` | 统一用扁平形态、技能目录名与 frontmatter `name` 一致（`tests/test_catalog_sync.py` 守卫） |
| 新增/修改可发布插件或 `tests/e2e/**` | `plugins/catalog.toml` 同步登记 `e2e_script` / `e2e_tier`；跑 `python3 tests/e2e/check_coverage.py --strict` 与对应插件 E2E 脚本 |

其余变更先审查最近祖先篇；无法验证的变化标为待审，不自动删改。

## 自主约束与进化协议

1. **改前读图**：修改代码前先按上方导航只读命中的 crate 篇与（若存在）`LESSONS.md` / `docs/code-standards.md` / `docs/subsystems/*.md`。
2. **反假绿验收**：修复 Bug 必须先破坏/回退改动，确认新测试真实 `FAIL`（编译错或 skip 不算），再恢复跑绿；修一处 `git grep` 查兄弟点位；不以“main 上也挂”或仅跑单个 `-run` 跳过守卫测试；提交 body 写明实际跑完的命令、结果与未跑项。
3. **契约同步**：变更公开面、版本/发版契约或 crate 篇所载行为时，同轮按下表更新对应文档的最小差异并校验链接有效。
4. **错题沉淀与下沉**：发生返工、revert 或用户纠错时，将「规则 + 真实 commit/现象证据 + `Seen N× (日期)`」记入 `LESSONS.md`；同类教训在 ≥3 个不同日期复现即晋升 `docs/code-standards.md`，能机器判定的优先下沉为自动化守卫测试。
