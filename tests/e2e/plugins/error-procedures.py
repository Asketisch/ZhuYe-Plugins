#!/usr/bin/env python3
"""Standalone E2E test for `error-procedures` (builtin+custom cards, feedback, `zhuye-proc-hook`)."""

from __future__ import annotations

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace

    def check_mcp_and_hook() -> str:
        with ctx.open_mcp(config_overrides={"allow_writes": True}) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-error-procedures", init

            builtins = client.call_json("proc_list", {"workspace": str(ws)})
            assert builtins["count"] >= 20, f"expected >=20 builtin cards, got {builtins['count']}"

            added = client.call_json(
                "proc_add",
                {
                    "id": "e2e-custom-err",
                    "pattern": "MY_UNIQUE_E2E_ERR",
                    "tool": "bash",
                    "hint": "Run scripts/sync_catalog.py to regenerate index",
                    "scope": "global",
                },
            )
            assert added["id"] == "e2e-custom-err", added

            search = client.call_json("proc_search", {"query": "MY_UNIQUE_E2E_ERR", "tool": "bash"})
            assert search["count"] >= 1, search

            fb = client.call_json("proc_record_feedback", {"id": "e2e-custom-err", "helpful": True})
            assert fb["hits"] >= 1, fb

            exp = client.call_text("proc_export", {"workspace": str(ws)})
            assert "e2e-custom-err" in exp, exp

            # Hook injects matching card on PostToolUseFailure and matching bash PostToolUse
            hr = ctx.hook_runner()
            r_fail = hr.run_event(
                "PostToolUseFailure",
                {"kind": "post_tool_use_failure", "tool": "bash", "error": "MY_UNIQUE_E2E_ERR happened"},
                match_text="bash",
            )[0]
            assert r_fail.returncode == 0 and r_fail.decision_json.get("decision") == "inject", r_fail
            assert "e2e-custom-err" in r_fail.decision_json["content"], r_fail

            # Benign PostToolUse produces allow (zero noise)
            r_ok = hr.run_event(
                "PostToolUse",
                {"kind": "post_tool_use", "tool": "bash", "result": {"is_error": False, "content": [{"type": "text", "text": "all green"}]}},
                match_text="bash",
            )[0]
            assert r_ok.returncode == 0 and r_ok.decision_json == {"decision": "allow"}, r_ok

            deleted = client.call_json("proc_delete", {"id": "e2e-custom-err", "scope": "global"})
            assert deleted["deleted"] == "e2e-custom-err", deleted
            client.assert_unknown_method_rejected()
        return "20+ builtins + custom card CRUD + feedback + hook inject/quiet"

    ctx.checks.run("cards_feedback_and_hook", check_mcp_and_hook)

    def check_allow_writes_false() -> str:
        with ctx.open_mcp(config_overrides={"allow_writes": False}) as client:
            client.initialize()
            client.call_text(
                "proc_add",
                {"id": "blocked", "pattern": "x", "hint": "y", "scope": "global"},
                expect_error=True,
            )
        return "allow_writes=false blocks proc_add"

    ctx.checks.run("allow_writes_gate", check_allow_writes_false)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("error-procedures", run_e2e, tier="offline"))
