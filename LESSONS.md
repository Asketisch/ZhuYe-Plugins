<!-- reviewed-through: a83bfdd (2026-12-18 10:01 +0800) -->
# 合并工作错题本

改代码前先读本文件：近期工作踩过什么坑、哪条规则本可拦住它。每条教训是**加粗可执行规则**，附真实证据（commit/事故）、防呆/验证动作与 `Seen N× (日期)`。同类教训在 **≥3 个不同日期** 复现即晋升 `docs/code-standards.md` 并移入「已晋升」节；能机器判定的优先固化为守卫测试。

## 问题定性与复现

**被 `workflow_call` 调用的可复用 workflow，发布/解析分支判定必须以 `inputs.*` 是否为空为准，不得用 `github.event_name` / `github.ref_name`。**
- a83bfdd：`release-plugin.yml` 原以 `event_name = "push"` 区分 tag 发布，但被 `auto-release-plugins.yml` 以 `workflow_call` 调用时 `event_name` 继承为 `"push"`、`ref_name` 继承为 `"main"`，误走 `--tag main` 直接失败（3c09e46 引入，同日返工修复）。
- 防呆：`tests/test_workflows.py` 断言脚本内存在 `if [ -n "${{ inputs.plugin }}" ]` 且旧判定已移除；新增可复用 workflow 的分支判定时先补一条「模拟 workflow_call 上下文」的用例再实现。
- Seen 1× (2026-12-18)。

**`wasm32-wasip2` 等交叉编译目标必须写在 `dtolnay/rust-toolchain` 的 `targets` 里，不得误写进 `components`。**
- a83bfdd：`ci.yml` rust-toolchain step 把 `wasm32-wasip2` 放进 `components`，目标从未安装，workspace 侧 wasm 构建失败。
- 防呆：`tests/test_workflows.py` 断言 `wasm32-wasip2` 在 `with.targets` 且不在 `components`。
- Seen 1× (2026-12-18)。

## 验证与测试

**矩阵并发发版时，刷新同一外部资源（浮动 `catalog` Release）的步骤必须收口为单个作业串行执行。**
- a83bfdd：每个插件发布作业各自刷新 catalog Release 会并发写同一个 GitHub Release 产生竞态；修复为 `skip_catalog_refresh: true` 透传给 `release-plugin.yml`，由 `refresh-catalog` 作业在全部发布结束后统一刷新一次。
- 防呆：`tests/test_workflows.py` 断言 `auto-release-plugins.yml` 的 release job 带 `skip_catalog_refresh`；新增矩阵作业里“每实例各写一份共享资源”的步骤时先评估收口。
- Seen 1× (2026-12-18)。

## 已晋升

- （暂无：尚无 Seen ≥ 3× 教训）

## 已归档

- （暂无）
