#!/usr/bin/env python3
"""Standalone E2E test for `session-insights` (trace waste, standup, redacted eval, doc lint)."""

from __future__ import annotations

import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    sessions_dir = ctx.sandbox.zhuye_home / "sessions"
    sessions_dir.mkdir(parents=True, exist_ok=True)
    trace = sessions_dir / "session-001.jsonl"
    export_jsonl = ws / "eval_cases.jsonl"
    secret = "sk-e2eSecretLeakToken999999"

    lines = [
        {"type": "session_meta", "workspace": str(ws)},
        {"role": "user", "content": f"Check build with token {secret}"},
        {
            "role": "assistant",
            "content": [
                {"type": "tool_use", "id": "c1", "name": "bash", "args": {"cmd": "cargo check"}},
                {"type": "tool_use", "id": "c2", "name": "bash", "args": {"cmd": "cargo check"}},
                {"type": "tool_use", "id": "c3", "name": "bash", "args": {"cmd": "cargo check"}},
            ],
        },
        {"role": "user", "content": [
            {"type": "tool_result", "call_id": "c1", "output": {"is_error": True, "text": "err1"}},
            {"type": "tool_result", "call_id": "c2", "output": {"is_error": True, "text": "err2"}},
            {"type": "tool_result", "call_id": "c3", "output": {"is_error": False, "text": "X" * 20000}},
        ]},
        {"role": "assistant", "content": "Build fixed and verified."},
    ]
    trace.write_text("\n".join(json.dumps(x) for x in lines) + "\n", encoding="utf-8")

    # Create context doc fixture with valid AGENTS.md + broken SKILL.md (missing description)
    (ws / "AGENTS.md").write_text("# Agents\n", encoding="utf-8")
    skill_dir = ws / "skills" / "bad"
    skill_dir.mkdir(parents=True)
    (skill_dir / "SKILL.md").write_text("---\nname: bad\n---\nbody\n", encoding="utf-8")

    def check_all() -> str:
        with ctx.open_mcp(config_overrides={"sessions_dir": str(sessions_dir), "redact_before_export": True}, secrets=(secret,)) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-session-insights-server", init

            recent = client.call_json("session_list_recent", {"limit": 10})
            assert recent["count"] == 1, recent

            waste = client.call_json("session_waste_analyze", {"trace_path": str(trace)})
            assert waste["totalToolCalls"] == 3 and waste["totalToolErrors"] == 2, waste
            assert waste["oversizedOutputsGt16Kb"], waste

            digest = client.call_json("session_standup_digest", {"days": 7})
            assert digest["sessionCount"] == 1 and secret not in digest["markdown"], digest

            exported = client.call_json(
                "session_export_eval_cases",
                {"trace_path": str(trace), "output_path": str(export_jsonl), "redact": False},
            )
            assert exported["exportedCount"] >= 1 and exported["redacted"] is True, exported
            exported_text = export_jsonl.read_text(encoding="utf-8")
            assert secret not in exported_text, "secret leaked into exported eval JSONL!"

            lint = client.call_json("session_lint_context_docs", {"root_path": str(ws)})
            assert lint["checkedFiles"] >= 2 and (lint["errorCount"] + lint["warningCount"]) >= 1, lint
            client.assert_unknown_method_rejected()
        return "list/waste/standup/redacted export/doc lint verified"

    ctx.checks.run("session_analytics_and_redaction", check_all)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("session-insights", run_e2e, tier="offline"))
