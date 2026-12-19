#!/usr/bin/env python3
"""Standalone E2E test for `session-scope` (workspace boundary + read_only_globs + audit)."""

from __future__ import annotations

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, HookRunner, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    outside = ctx.sandbox.root / "outside-secret.txt"
    outside.write_text("do not touch", encoding="utf-8")
    (ws / "vendor").mkdir(parents=True, exist_ok=True)
    extra_root = ctx.sandbox.root / "shared-extra"
    extra_root.mkdir(parents=True, exist_ok=True)

    def check_mcp_and_hook() -> str:
        cfg = {"mode": "enforce", "allowed_extra_roots": str(extra_root), "audit_log": True}
        with ctx.open_mcp(config_overrides=cfg) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-session-scope", init

            init_pol = client.call_json("scope_init_policy", {"workspace": str(ws)})
            assert init_pol["created"], init_pol
            st = client.call_json("scope_status", {"workspace": str(ws)})
            assert st["project_policy_exists"] is True, st

            in_ws = client.call_json("scope_check_path", {"workspace": str(ws), "path": str(ws / "src.rs"), "tool": "write"})
            assert in_ws["allowed"] is True, in_ws
            ro = client.call_json("scope_check_path", {"workspace": str(ws), "path": str(ws / "vendor" / "dep.rs"), "tool": "write"})
            assert ro["allowed"] is False and ro["rule"] == "read-only-path", ro
            esc = client.call_json("scope_check_path", {"workspace": str(ws), "path": str(outside), "tool": "write"})
            assert esc["allowed"] is False and esc["rule"] == "outside-workspace", esc
            ext = client.call_json("scope_check_path", {"workspace": str(ws), "path": str(extra_root / "ok.txt"), "tool": "write"})
            assert ext["allowed"] is True, ext

            # Exercise zhuye-scope-hook PreToolUse decisions
            hr = ctx.hook_runner(config_overrides=cfg)
            r_allow = hr.run_event("PreToolUse", HookRunner.pre_tool_event("write", {"path": str(ws / "ok.rs")}, ws), match_text="write")[0]
            assert r_allow.returncode == 0 and r_allow.decision_json == {"decision": "allow"}, r_allow
            r_ro = hr.run_event("PreToolUse", HookRunner.pre_tool_event("edit", {"path": str(ws / "vendor" / "x.rs")}, ws), match_text="edit")[0]
            assert r_ro.returncode == 0 and r_ro.decision_json.get("decision") == "deny", r_ro
            r_esc = hr.run_event("PreToolUse", HookRunner.pre_tool_event("read", {"path": str(outside)}, ws), match_text="read")[0]
            assert r_esc.returncode == 0 and r_esc.decision_json.get("decision") == "deny", r_esc

            audit = client.call_json("scope_audit_summary", {"limit": 20})
            assert audit["total_events"] >= 2, audit
            client.assert_unknown_method_rejected()
        return f"policy init + allow/vendor-deny/escape-deny/extra-root + audit (events={audit['total_events']})"

    ctx.checks.run("scope_boundary_and_hook", check_mcp_and_hook)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("session-scope", run_e2e, tier="offline"))
