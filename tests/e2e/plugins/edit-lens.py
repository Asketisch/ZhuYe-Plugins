#!/usr/bin/env python3
"""Standalone E2E test for `edit-lens` (PostToolUse hook, baseline dedup, MCP tools, external tool stub)."""

from __future__ import annotations

import json
import os
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, HookRunner, run_plugin_e2e_main  # noqa: E402

ALL_TOOLS = {"lens_check", "lens_tools", "lens_baseline", "lens_history"}
SHELLCHECK_STUB = (
    "#!/bin/sh\n"
    "# fake shellcheck for the edit-lens E2E\n"
    "printf '%s:4:12: warning: SC2086: Double quote to prevent globbing [SC2086]\\n' \"$1\"\n"
    "exit 1\n"
)


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    state = ws / ".zhuye" / "lens"

    def post(tool: str, path: Path, *, is_error: bool = False) -> dict[str, object]:
        return HookRunner.post_tool_event(tool, {"path": str(path)}, "ok", ws, is_error=is_error)

    def check_hook_injects_only_new_diagnostics() -> str:
        hr = ctx.hook_runner()
        clean = ws / "clean.rs"
        clean.write_text("fn main() {}\n", encoding="utf-8")
        quiet = hr.run_event("PostToolUse", post("write", clean), match_text="write")
        assert len(quiet) == 1 and quiet[0].returncode == 0, quiet
        assert quiet[0].decision_json == {"decision": "allow"}, quiet[0].decision_json
        assert not state.exists(), "a clean file must not create state"

        messy = ws / "src" / "app.rs"
        messy.parent.mkdir(parents=True)
        messy.write_text("fn main() {}   \n<<<<<<< HEAD\n", encoding="utf-8")
        first = hr.run_event("PostToolUse", post("write", messy), match_text="write")[0]
        assert first.decision_json["decision"] == "inject", first.decision_json
        content = first.decision_json["content"]
        assert content.startswith("[edit-lens] src/app.rs"), content
        assert "trailing-whitespace" in content and "merge-conflict-marker" in content, content

        # 同样的内容再保存：已经报告过的问题不再注入
        again = hr.run_event("PostToolUse", post("edit", messy), match_text="edit")[0]
        assert again.decision_json == {"decision": "allow"}, again.decision_json

        # 新问题只报告新增的那一条
        messy.write_text("fn main() {}   \n<<<<<<< HEAD\n=======\n", encoding="utf-8")
        third = hr.run_event("PostToolUse", post("edit", messy), match_text="edit")[0]
        content = third.decision_json["content"]
        assert "1 条新诊断" in content and "L3" in content, content
        assert "trailing-whitespace" not in content, content

        # 非写工具、失败的工具调用、工作区外的文件都不检查
        assert hr.run_event("PostToolUse", post("bash", messy), match_text="bash") == []
        failed = hr.run_event("PostToolUse", post("edit", messy, is_error=True), match_text="edit")[0]
        assert failed.decision_json == {"decision": "allow"}, failed.decision_json
        outside = ctx.sandbox.home / "outside.rs"
        outside.write_text("fn main() {}   \n", encoding="utf-8")
        external = hr.run_event("PostToolUse", post("write", outside), match_text="write")[0]
        assert external.decision_json == {"decision": "allow"}, external.decision_json

        lock = ws / "package-lock.json"
        lock.write_text('{\n  "a": 1,\n}   \n', encoding="utf-8")
        skipped = hr.run_event("PostToolUse", post("write", lock), match_text="write")[0]
        assert skipped.decision_json == {"decision": "allow"}, skipped.decision_json

        assert (state / "baseline.json").is_file() and (state / "history.jsonl").is_file()
        history = [json.loads(line) for line in (state / "history.jsonl").read_text(encoding="utf-8").splitlines()]
        assert [h["path"] for h in history] == ["src/app.rs", "src/app.rs"], history
        assert history[0]["tool"] == "write" and history[1]["tool"] == "edit", history

        off = ctx.hook_runner(config_overrides={"mode": "off"})
        fresh = ws / "off.rs"
        fresh.write_text("fn main() {}   \n", encoding="utf-8")
        silent = off.run_event("PostToolUse", post("write", fresh), match_text="write")[0]
        assert silent.decision_json == {"decision": "allow"}, silent.decision_json
        return "hook injects only new diagnostics; baseline, cap, skip rules and off mode"

    ctx.checks.run("hook_injects_only_new_diagnostics", check_hook_injects_only_new_diagnostics)

    def check_mcp_tools() -> str:
        with ctx.open_mcp() as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-edit-lens", init
            tools = {t["name"]: t for t in client.list_tools()}
            assert set(tools) == ALL_TOOLS, sorted(tools)
            assert {n for n, t in tools.items() if t["annotations"]["readOnlyHint"] is True} == {
                "lens_tools",
                "lens_history",
            }
            assert all(t["annotations"]["destructiveHint"] is False for t in tools.values())

            bad = ws / "bad.json"
            bad.write_text('{\n  "a": 1,,\n}\n', encoding="utf-8")
            res = client.call_json("lens_check", {"path": str(bad)})
            assert res["relative"] == "bad.json" and res["skipped"] is None, res
            assert [d["code"] for d in res["diagnostics"]] == ["json-syntax"], res
            assert res["diagnostics"][0]["line"] == 2 and res["diagnostics"][0]["severity"] == "error", res
            assert res["new_count"] == 1 and res["fixed"] == [], res
            # 看过一次之后不再算新诊断
            assert client.call_json("lens_check", {"path": str(bad)})["new_count"] == 0

            # 相对路径按工作区解析；工作区外与缺参数都是错误
            rel = client.call_json("lens_check", {"path": "bad.json"})
            assert rel["relative"] == "bad.json", rel
            outside = ctx.sandbox.home / "outside.json"
            outside.write_text("{}\n", encoding="utf-8")
            err = client.call_text("lens_check", {"path": str(outside)}, expect_error=True)
            assert "工作区" in err, err
            assert "path" in client.call_text("lens_check", {}, expect_error=True)

            detected = client.call_json("lens_tools", {})
            assert detected["budget_secs"] == 6 and detected["typecheck"] is False, detected
            ids = [t["id"] for t in detected["tools"]]
            assert ids == [
                "prettier",
                "biome",
                "eslint",
                "ruff",
                "shellcheck",
                "actionlint",
                "taplo",
                "rustfmt",
                "tsc",
                "cargo",
            ], ids
            assert all(isinstance(t["found"], bool) and (t["found"] == (t["exe"] is not None)) for t in detected["tools"])

            shown = client.call_json("lens_baseline", {"action": "show"})
            assert shown["files"]["bad.json"] == 1 and shown["files"]["src/app.rs"] == 3, shown
            history = client.call_json("lens_history", {"limit": 1})
            assert history["total"] == 1 and history["entries"][0]["path"] == "src/app.rs", history

            forgot = client.call_json("lens_baseline", {"action": "forget", "path": "bad.json"})
            assert forgot["forgotten"] == 1, forgot
            assert client.call_json("lens_check", {"path": str(bad)})["new_count"] == 1
            cleared = client.call_json("lens_baseline", {"action": "clear"})
            assert cleared["cleared"] >= 1 and client.call_json("lens_baseline", {"action": "show"})["total"] == 0

            lock = ws / "Cargo.lock"
            lock.write_text("# This file is automatically @generated by Cargo.\n", encoding="utf-8")
            skipped = client.call_json("lens_check", {"path": str(lock)})
            assert skipped["skipped"] == "锁文件" and skipped["diagnostics"] == [], skipped
            assert "action" in client.call_text("lens_baseline", {"action": "nuke"}, expect_error=True)
            assert "lens_nope" in client.call_text("lens_nope", {}, expect_error=True)
            client.assert_unknown_method_rejected()
        return "lens_check / lens_tools / lens_baseline / lens_history with error paths"

    ctx.checks.run("mcp_tools", check_mcp_tools)

    def check_external_tool_stub() -> str:
        stub = ctx.sandbox.write_stub("shellcheck", SHELLCHECK_STUB)
        script = ws / "deploy.sh"
        script.write_text("#!/bin/sh\nrm $1\n", encoding="utf-8")
        stub_env = {"PATH": str(stub.parent)}
        # Windows 只认 .exe：PATH 上的 .cmd 垫片不会被当作工具执行（不经 shell）
        shim_ignored = os.name == "nt"

        hr = ctx.hook_runner()
        result = hr.run_event("PostToolUse", post("write", script), match_text="write", extra_env=stub_env)[0]
        if shim_ignored:
            assert result.decision_json == {"decision": "allow"}, result.decision_json
        else:
            content = result.decision_json["content"]
            assert "SC2086" in content and "L4" in content, content

        with ctx.open_mcp(extra_env=stub_env) as client:
            client.initialize()
            res = client.call_json("lens_check", {"path": str(script)})
            if shim_ignored:
                assert res["tools_ran"] == [] and any("shellcheck" in s for s in res["tools_skipped"]), res
            else:
                assert res["tools_ran"] == ["shellcheck"] and res["tools_skipped"] == [], res
                diag = res["diagnostics"][0]
                assert (diag["tool"], diag["code"], diag["line"], diag["column"]) == (
                    "shellcheck",
                    "SC2086",
                    4,
                    12,
                ), res

        # 白名单之外的配置工具不运行；预算来自插件配置
        with ctx.open_mcp(
            config_overrides={"tools": "rustfmt", "timeout_secs": 2}, extra_env=stub_env
        ) as client:
            client.initialize()
            res = client.call_json("lens_check", {"path": str(script)})
            assert res["tools_ran"] == [] and res["tools_skipped"] == [], res
            assert client.call_json("lens_tools", {})["budget_secs"] == 2
        return "shellcheck stub parsed (line/column/code) or ignored as a .cmd shim; allowlist + budget"

    ctx.checks.run("external_tool_stub", check_external_tool_stub)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("edit-lens", run_e2e, tier="offline"))
