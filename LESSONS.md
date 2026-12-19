<!-- reviewed-through: a83bfdd (2026-12-18 10:01 +0800) -->
# 合并工作错题本

改代码前先读本文件：近期工作踩过什么坑、哪条规则本可拦住它。每条教训是**加粗可执行规则**，附真实证据（commit/事故）、防呆/验证动作与 `Seen N× (日期)`。同类教训在 **≥3 个不同日期** 复现即晋升 `docs/code-standards.md` 并移入「已晋升」节；能机器判定的优先固化为守卫测试。

## 问题定性与复现

**单次 push 超过 3 个 tag 时 GitHub Actions 的 workflow 触发不可靠（实测大量丢失），批量发版必须走单个大版本 tag。**
- 2026-12-18：单次 push 7 个 `*-v0.1.0` tag（kms/shell/git-tools/computer-use/memory-distill/code-search/plugin-demo）后仅 kms/shell 两个延迟约 7 分钟触发，其余 5 个的触发彻底丢失（workflow 为 active、tag 均已在远端、main 分支 push 触发正常）。且延迟触发的 run 在其 tag 被删除后，对应 Release 从公开 API 消失（或转为不可见草稿），「绿 run」不等于「Release 存活」。
- 防呆：`tests/test_workflows.py` 断言 `release-batch.yml` 的触发模式为单个 `v[0-9]*.*.*` 大版本 tag；AGENTS.md 不变量 3 注明单次 push ≤ 3 个 tag。
- Seen 1× (2026-12-18)。

**批量发版入口必须是单个仓库级大版本 tag（`v*.*.*`），不得手动逐插件打 tag；批量构建必须按「目标三元组 + runner」分组合机并限制单腿长度。**
- 2026-12-18：用户纠错——逐插件手动推 7 个 tag 的发版方式被否决；改为 `release-batch.yml` 由 CI 派生 `<dir>-v<version>` tag 与 Release（下游经浮动 catalog 索引取最新版不受影响），构建按 `(target, runner)` 分组（computer-use 的 ubuntu-24.04 特例自动隔离出 ubuntu-22.04 老 glibc 组）、每腿 ≤ 4 个插件串行（55 job → 14 job，避开公共仓库 20 并发 / macOS 5 并发额度；托管 runner 排队不取消、执行中不抢占，唯一硬限是单 job 6 小时）。
- 防呆：`tests/test_plan_batch_release.py` 固化按 `runner` 分组/切片/特例隔离语义；`tests/test_workflows.py` 断言批量 workflow 仅 Tag 触发与 catalog 刷新单作业收口。
- Seen 1× (2026-12-18)。

**被 `workflow_call` 调用的可复用 workflow，发布/解析分支判定必须以 `inputs.*` 是否为空为准，不得用 `github.event_name` / `github.ref_name`。**
- a83bfdd：`release-plugin.yml` 原以 `event_name = "push"` 区分 tag 发布，但被 `auto-release-plugins.yml` 以 `workflow_call` 调用时 `event_name` 继承为 `"push"`、`ref_name` 继承为 `"main"`，误走 `--tag main` 直接失败（3c09e46 引入，同日返工修复）。
- 防呆：`tests/test_workflows.py` 断言脚本内存在 `if [ -n "${{ inputs.plugin }}" ]` 且旧判定已移除；新增可复用 workflow 的分支判定时先补一条「模拟 workflow_call 上下文」的用例再实现。
- Seen 1× (2026-12-18)。

**`wasm32-wasip2` 等交叉编译目标必须写在 `dtolnay/rust-toolchain` 的 `targets` 里，不得误写进 `components`。**
- a83bfdd：`ci.yml` rust-toolchain step 把 `wasm32-wasip2` 放进 `components`，目标从未安装，workspace 侧 wasm 构建失败。
- 防呆：`tests/test_workflows.py` 断言 `wasm32-wasip2` 在 `with.targets` 且不在 `components`。
- Seen 1× (2026-12-18)。

**`.mcp.json` / `hooks.json` 只能使用宿主真实支持的占位符集合，禁止发明 `${PLATFORM_TRIPLE}` 或 `${EXE_EXT}`。**
- 2026-12-20：`forge-ops`、`qa-bench`、`repo-insights`、`session-insights` 四个插件的 `.mcp.json` 误用 `${PLUGIN_ROOT}/bin/${PLATFORM_TRIPLE}/...${EXE_EXT}`，但 `ZhuYe` / `ZhuYe-CLI` / `ZhuYe-Desktop` 的 `expand_plugin_root` 仅支持 `${PLUGIN_ROOT}` / `${CLAUDE_PLUGIN_ROOT}` / `${PLUGIN_TARGET}` / `${PLUGIN_PLATFORM}` / `${PLUGIN_OS}` / `${PLUGIN_ARCH}` / `${PLUGIN_EXE}`，导致真实宿主无法解析命令。统一改为 `${PLUGIN_ROOT}/bin/zhuye-<dir>-server`（由宿主 `resolve_plugin_bin_command` 自动探测 `bin/<triple>/` 与 `EXE_SUFFIX`）。
- 防呆：`tests/e2e/harness.py::ManifestLoader.validate_placeholders` 严格拦截未知占位符，`tests/e2e/test_harness.py` 全仓扫描全部 `plugins/*/plugin.toml` 的 `.mcp.json` 与 `hooks/hooks.json`。
- Seen 1× (2026-12-20)。

**新落地独立插件 E2E 首跑即捕获 3 处真实生产缺陷（计数口径、安全配置绕过、停机死锁）。**
- 2026-12-20：① `crates/notify-bridge/src/lib.rs` 的 `notify_send` 用 `results.len()` 作为 `sent_count`，把 SSRF 拦截的失败记录也算作发送成功（改为统计 `ok == true`）；② `crates/session-insights/src/lib.rs` 用 `cfg.redact_before_export && opt_bool(args, "redact", true)`，导致工具参数 `redact=false` 可绕过 `plugin.toml` 声明的「强制脱敏」（改为 `||`）；③ `crates/remote-host/src/ipc_client.rs` 在 `Shutdown` 后仅 `drop(out_tx)` 就 `write_task.await`，但 `SidecarState.inner.outbound`（`Arc` 共享）仍持有 sender 克隆导致进程永不退出（新增 `clear_outbound()` 释放）。
- 防呆：已分别固化在 `tests/e2e/plugins/{notify-bridge,session-insights,remote-connect}.py` 并纳入 `ci.yml` / `release-*.yml` 的 `GATE_STRICT=1` 门禁。
- Seen 1× (2026-12-20)。

## 验证与测试

**矩阵作业写入共享命名空间的产物（artifact 名、tag 名、Release 名）时，名称必须全局唯一，(target, leg) 这类局部编号在跨维度时会撞名。**
- 2026-12-18：`release-batch.yml` artifact 名用 `batch-<target>-leg<N>`，computer-use 在 x86_64-linux 的 ubuntu-24.04 隔离腿与 ubuntu-22.04 组的 leg1 撞出同名 `batch-x86_64-unknown-linux-gnu-leg1`；download-artifact 按 pattern 合并时同名只取其一，ubuntu-22.04 组 4 个插件（kms/shell/git-tools/memory-distill）的 linux 归档静默缺失 → publish 校验 FileNotFoundError。构建腿全绿，故障只暴露在下游，且「失败插件 = 某一条腿的全体成员」是定位关键。
- 防呆：`plan_batch_release.py` 为每腿生成含 runner 的全局唯一 `id`，artifact 名用 `batch-${{ matrix.id }}`；`tests/test_plan_batch_release.py` 断言 id 全局唯一，`tests/test_workflows.py` 断言 artifact 命名引用 `matrix.id`。
- Seen 1× (2026-12-18)。

**矩阵并发发版时，刷新同一外部资源（浮动 `catalog` Release）的步骤必须收口为单个作业串行执行。**
- a83bfdd：每个插件发布作业各自刷新 catalog Release 会并发写同一个 GitHub Release 产生竞态；修复为 `skip_catalog_refresh: true` 透传给 `release-plugin.yml`，由 `refresh-catalog` 作业在全部发布结束后统一刷新一次。
- 防呆：`tests/test_workflows.py` 断言发布 workflow 不监听分支 `push`（已下线 `auto-release-plugins.yml`，收敛为仅 Tag 触发 + `release-batch.yml` 单点 `refresh-catalog`）；新增矩阵作业里“每实例各写一份共享资源”的步骤时先评估收口。
- Seen 1× (2026-12-18)。

## 已晋升

- （暂无：尚无 Seen ≥ 3× 教训）

## 已归档

- （暂无）
