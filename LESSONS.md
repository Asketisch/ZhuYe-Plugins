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

**外部进程超时路径必须 `kill` + `wait` 后直接 `drop` 排空线程（不 `join`）；排空要读到 EOF 只保留头部，不得用 `take(cap)` 截断读取。**
- 2026-12-20：`bin-recon` 的 `recon_disasm` 遇到留下孙进程（仍持有 stdout/stderr 管道）的外部工具时，超时后 `join` 排空线程要等到管道全部关闭才返回——名义超时 15 秒，实测 E2E 客户端 20 秒仍挂、单测阻塞 60.6 秒；同一函数里 `pipe.take(cap).read_to_end()` 在子进程输出超过 cap 时不再读管道，子进程写满管道缓冲后永远退不出，超时被变成必然。`edit-lens` 与 `change-sandbox` 的 git / 外部工具调用沿用同一写法。
- 防呆：`crates/bin-recon/tests/bridge.rs::timeout_does_not_wait_for_pipes_inherited_by_grandchildren`（超时 1 秒、断言 4 秒内返回）与 `tests/e2e/plugins/bin-recon.py` 的 `spawn-sleep` 假工具；新增 spawn 外部进程的代码一律照此写。
- Seen 1× (2026-12-20)。

**返回大清单或大文本的 MCP 工具必须自己做字节预算（分页、清单上限、改写文件），不能依赖 `plugin-mcp` 的输出截断。**
- 2026-12-20：`change-sandbox` 的 `shadow_list` 遇到 502 个文件的变更集、`shadow_export` 内联 2 MiB 补丁时，响应超过 `MAX_OUTPUT_BYTES`（128 KiB）被 `ok_text` 从中间截断并追加提示，产出非法 JSON——单测与 E2E 都在解析处报 `expected ':'`，而工具本身「执行成功」。内联补丁上限原本还大于输出上限，等于必然触发。
- 防呆：`shadow_list` 按 `offset` / `next_offset` 分页并按紧凑 JSON 字节数收窄，各清单最多 200 条、其余以 `omitted` 报数，内联补丁上限降到 96 KiB；`crates/change-sandbox/tests/shadow.rs` 与 `tests/e2e/plugins/change-sandbox.py::large_change_set_stays_within_the_output_limit` 固化。新增会嵌入列表 / 正文（diff、补丁、目录清单）的工具时先问「最大能有多大」。
- Seen 1× (2026-12-20)。

**批量落盘不要逐条调用带 fsync 的 `atomic_write_bytes`：状态在一次操作结束时保存一次；内容寻址对象可以不 fsync，但读取时必须校验指纹。**
- 2026-12-20：`change-sandbox` 每追加一条时间线事件就保存一次 `state.json`，而 `atomic_write_bytes` 每次都 `sync_all()`。删除一个 500 文件的目录要做上千次 fsync，实测 29 秒——钩子超时只有 5 秒，必然被杀在半路；同一处还逐文件重解析整条时间线（O(n²)）。
- 防呆：`Store::append` 不再落盘状态、由调用方在整次操作末尾 `save` 一次；对象写入改为「临时文件 + 改名」不 fsync，`get_object` 校验 SHA-256，内容不符（写入中断）时拒绝还原（`a_corrupted_shadow_object_is_reported_not_restored`）；批量路径只解析一次时间线。
- Seen 1× (2026-12-20)。

**声明「永远放行」的命令型钩子，必须在宿主 fail-closed 语义下兑现：自设时间预算 + panic 兜底 + 输出失败不抛出。**
- 2026-12-21：`change-sandbox` 的 PreToolUse 钩子在 README 里承诺「从不阻断写操作」，但宿主 `zhuye-hooks` 对命令型钩子 fail-closed（`ZhuYe/crates/abilities/hooks/src/shell.rs`：spawn 失败、超时、非零退出都返回 `Deny`）——删除大目录一旦超过 5 秒、或钩子 panic，宿主就会拒绝用户这次写操作；`edit-lens` 的 `timeout_secs` 上限 60 秒也高过钩子自身的 10 秒超时。这条语义是核实「bash 后置钩子叠加」时读宿主源码才发现的：E2E harness 只逐插件单跑，既不模拟多插件合并，也不模拟 fail-closed。
- 防呆：`plugin_mcp::run_fail_open`（panic → allow，含单测）；`change-sandbox` 的 `HOOK_BUDGET`（3 秒）与 `edit-lens` 的 `HOOK_BUDGET_CAP_SECS`（8 秒）各有单测读取 `hooks.json` 断言预算低于超时；根 AGENTS.md 不变量 2 写入钩子契约，根 README 的钩子矩阵由 `sync_catalog.py` 生成。给宿主行为下结论前先读宿主源码，不以 harness 的行为代替。
- Seen 1× (2026-12-21)。

## 验证与测试

**矩阵作业写入共享命名空间的产物（artifact 名、tag 名、Release 名）时，名称必须全局唯一，(target, leg) 这类局部编号在跨维度时会撞名。**
- 2026-12-18：`release-batch.yml` artifact 名用 `batch-<target>-leg<N>`，computer-use 在 x86_64-linux 的 ubuntu-24.04 隔离腿与 ubuntu-22.04 组的 leg1 撞出同名 `batch-x86_64-unknown-linux-gnu-leg1`；download-artifact 按 pattern 合并时同名只取其一，ubuntu-22.04 组 4 个插件（kms/shell/git-tools/memory-distill）的 linux 归档静默缺失 → publish 校验 FileNotFoundError。构建腿全绿，故障只暴露在下游，且「失败插件 = 某一条腿的全体成员」是定位关键。
- 防呆：`plan_batch_release.py` 为每腿生成含 runner 的全局唯一 `id`，artifact 名用 `batch-${{ matrix.id }}`；`tests/test_plan_batch_release.py` 断言 id 全局唯一，`tests/test_workflows.py` 断言 artifact 命名引用 `matrix.id`。
- Seen 1× (2026-12-18)。

**矩阵并发发版时，刷新同一外部资源（浮动 `catalog` Release）的步骤必须收口为单个作业串行执行。**
- a83bfdd：每个插件发布作业各自刷新 catalog Release 会并发写同一个 GitHub Release 产生竞态；修复为 `skip_catalog_refresh: true` 透传给 `release-plugin.yml`，由 `refresh-catalog` 作业在全部发布结束后统一刷新一次。
- 防呆：`tests/test_workflows.py` 断言发布 workflow 不监听分支 `push`（已下线 `auto-release-plugins.yml`，收敛为仅 Tag 触发 + `release-batch.yml` 单点 `refresh-catalog`）；新增矩阵作业里“每实例各写一份共享资源”的步骤时先评估收口。
- Seen 1× (2026-12-18)。

**独立 E2E 的沙箱位于本仓库的 `.test-results/` 之下：任何工作区都「在一个 git 仓库里」，在仓库子目录里跑 `git apply` 会被静默跳过并以 0 退出。**
- 2026-12-20：`change-sandbox` 的 E2E 先把 `shadow_status.git.repo` 断言为 `false`（实际指向宿主仓库 `/Users/…/ZhuYe-Plugins`），随后在沙箱子目录里 `git apply` 导出的补丁：退出码 0 但一个文件都没改——git 只应用带当前目录前缀的路径，其余全部「Skipped patch」。更危险的是在沙箱里对非独立仓库目录调用 `shadow_commit` 会提到开发者自己的仓库（仅因 `.test-results/` 被 gitignore 才未酿成）。
- 防呆：E2E 只在显式 `git init` 的嵌套仓库里提交；需要「非仓库」语境的 git 操作放进系统临时目录（`tempfile.TemporaryDirectory`）；「在不在仓库里」的断言不得假设沙箱独立于宿主仓库。
- Seen 1× (2026-12-20)。

**导出的 unified diff 对新建 / 删除文件必须带 `new file mode 100644` / `deleted file mode 100644` 行，只写 `--- /dev/null` 时 `git apply` 会把它当成字面路径。**
- 2026-12-20：`shadow_export` 最初只输出 `diff --git` + `--- /dev/null` / `+++ b/x`，`patch-apply` 能正常解析，但 `git apply` 新建出字面名为 `dev/null` 的文件、留下删空的目录；补上 mode 行后两者都正确（`patch-apply` 的解析器会跳过这两种行）。
- 防呆：`crates/change-sandbox/tests/shadow.rs` 断言两类 mode 行存在且补丁可被 `parse_unified_diff` 解析；`tests/e2e/plugins/change-sandbox.py` 用真实 `git apply` 做往返并核对文件内容。
- Seen 1× (2026-12-20)。

**线性空间 Myers 的对角线必须钳制在盒子 `[-m, n]` 内、x 钳制到该对角线的合法范围；重叠判定读对方数组的下标是 `delta - k`；空的中间蛇仍是有效切分点。**
- 2026-12-20：`change-sandbox` 的 `middle_snake` 让对角线沿 `[-d, d]` 走出盒子，2000×2000 全不同输入在 `a_hi - x` 处下溢 panic；重叠判定误写成 `k ± delta`（delta 为 0 时碰巧正确，小用例全绿）；把空蛇当成「没有匹配」会让 18×5 的用例丢掉唯一一行 LCS。另外「超过 12,000 行走退化分支」的原实现把同一区间原样压回栈，是死循环。
- 防呆：对角线与 x 钳制、步数上限 `MAX_DIFF_STEPS`、超大输入改用「两侧都唯一的行」做锚点切分；`diff_script_is_consistent_and_minimal_on_generated_inputs` 用 800 组确定性伪随机输入对照动态规划 LCS，断言编辑脚本可重放且最小。调试时把它逐行移植到 Python 并 fuzz 2 万例与 LCS 比对，比在 Rust 里加打印快得多。
- Seen 1× (2026-12-20)。

**批量路径上最贵的两件事：在逐文件循环里反复编译同一条规则，以及多模式匹配只按首字节预筛；E2E 门禁跑的是 debug 构建，会把这类开销放大到超时。**
- 2026-12-21：机器高负载时全量门禁只过了 38/41。逐个计时后发现两个真问题：`bin-recon` 的 `recon_identify` 处理 17 MiB 的 Python 解释器要 11.1 秒（`recon_native` 解析同一文件只要 0.1 秒）——`scan_embedded` 只按首字节查提示表，而 `\0`、`b`、`h`、`d` 这些首字节在二进制里遍地都是，每个都要再比对 20 条签名；`change-sandbox` 的 `excluded()` 每次调用都把排除规则从字符串重新编译成 GlobSet，目录删除时每个文件调一次。
- 防呆：扫描改成两字节预筛后，18 MB 的扫描 debug 6.43 → 0.48 秒、release 0.34 → 0.09 秒，命中数不变（`scan_embedded_finds_each_signature_exactly_once_across_the_chunk_boundary` 钉住分块边界语义）；排除规则按配置字符串缓存后，502 个文件的目录留影 release 0.88 → 0.44 秒。真实大样本的 E2E 调用给显式宽超时（未优化的 SHA-256 在 debug 构建里处理十几 MB 本来就要几秒）。门禁里「别的插件都 3–5 秒、某一个要十几秒」就是信号，先逐项计时再下结论。
- Seen 1× (2026-12-21)。

**验证「数量上限」这类路径的测试不得同时受时间预算约束：上限路径与时间路径要在不同的测试里各自确定性地触发。**
- 2026-12-21：`deleting_a_big_directory_records_the_overflow_as_unshadowed` 用默认 3 秒预算留影 502 个文件，本意是验证 500 的文件数上限；当时留影要 1.1 秒（debug），机器一忙就先撞上时间预算，`restorable == 500` 的断言失败。同一次运行里 E2E 还挂了 safety-net / notify-bridge（钩子 15 秒超时）与 bin-recon，单独重跑全绿——「整批挂、单跑过」不能直接归为偶发，要量实际耗时。
- 防呆：上限路径的测试用 `evaluate_pre_tool_hook_with_deadline` 显式给充裕预算（`fire_generously`）；时间预算路径用「已经耗尽的 deadline」确定性地触发（`hook_stops_shadowing_once_its_time_budget_is_spent`）。
- Seen 1× (2026-12-21).

**新增的守卫测试要逐条用违规夹具确认会红——包括存量补强时顺手加的「小守卫」；拿重新读一遍的文件内容做 `is` 比较，结果恒为真。**
- 2026-12-21：提交前过 diff 时发现 `test_skill_directory_matches_its_frontmatter_name` 判断 frontmatter 结束符用的是 `line is not skill.read_text(...).splitlines()[0]`：两次 `read_text()` 返回的是不同对象，循环在第一行的 `---` 就 `break`，`declared` 恒为 `None`，断言恒真。把目录名与 frontmatter 不一致的 `SKILL.md` 放进临时目录实测，照样 `PASS`。同批的 `test_hooks_table_is_generated_from_hooks_json` 只钉住了 `change-sandbox` 的超时，把 `edit-lens` 的超时改成 99 也不报错。当时的变异检查只覆盖了两个新 crate 的测试，没覆盖顺手加的 Python 守卫。
- 防呆：frontmatter 只读一次，只看首行 `---` 到下一个 `---` 之间的内容；钩子矩阵断言整表等于 `render_hooks_table(rows, lang)`。验证办法：把用例的 `ROOT` 指向只含一处违规的临时目录，或 monkeypatch 被测函数返回变异后的数据，必须看到断言 `FAIL`（编译错、`ERROR`、`PASS` 都不算）。
- Seen 1× (2026-12-21)。

## 已晋升

- （暂无：尚无 Seen ≥ 3× 教训）

## 已归档

- （暂无）
