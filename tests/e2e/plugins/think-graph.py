#!/usr/bin/env python3
"""Standalone E2E test for `think-graph` (steps, branches, revise lineage, restart persistence)."""

from __future__ import annotations

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    sid = "e2e-reasoning-01"

    def check_reasoning_lifecycle() -> str:
        with ctx.open_mcp(config_overrides={"allow_writes": True}) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-think-graph", init

            s1 = client.call_json(
                "think_step",
                {
                    "session_id": sid,
                    "title": "Design cache",
                    "thought": "Compare LRU vs FIFO",
                    "hypothesis": "LRU fits bursty reads",
                    "confidence": 0.6,
                },
            )
            t1_id = s1["node"]["id"]

            br = client.call_json(
                "think_branch",
                {
                    "session_id": sid,
                    "from_thought_id": t1_id,
                    "branch": "alt-fifo",
                    "thought": "FIFO has lower lock overhead",
                },
            )
            assert "alt-fifo" in br["branches"]

            rev = client.call_json(
                "think_revise",
                {
                    "session_id": sid,
                    "revises_id": t1_id,
                    "thought": "Benchmark confirms segmented LRU wins",
                    "evidence": "p99 dropped 30%",
                    "confidence": 0.9,
                    "next_thought_needed": False,
                },
            )
            assert rev["revises_id"] == t1_id

            mermaid = client.call_text("think_tree", {"session_id": sid, "format": "mermaid"})
            assert mermaid.startswith("flowchart TD"), mermaid

            # Invalid session_id rejected
            bad = client.call_text("think_tree", {"session_id": "../bad"}, expect_error=True)
            assert "session_id" in bad, bad
            client.assert_unknown_method_rejected()

        # Re-open fresh MCP process to verify persistence across restarts
        with ctx.open_mcp(config_overrides={"allow_writes": True}) as client2:
            client2.initialize()
            summ = client2.call_json("think_summarize", {"session_id": sid})
            assert summ["total_thoughts"] == 3 and summ["superseded_thoughts"] >= 1, summ
            cleared = client2.call_json("think_clear", {"session_id": sid})
            assert cleared["cleared"] is True
        return "step/branch/revise/mermaid + cross-restart persistence + clear"

    ctx.checks.run("think_graph_lifecycle_and_persistence", check_reasoning_lifecycle)

    def check_allow_writes_false() -> str:
        with ctx.open_mcp(config_overrides={"allow_writes": False}) as client:
            client.initialize()
            err = client.call_text(
                "think_step",
                {"session_id": "ro-sess", "thought": "nope"},
                expect_error=True,
            )
            assert "allow_writes" in err, err
        return "allow_writes=false blocks writes"

    ctx.checks.run("allow_writes_gate", check_allow_writes_false)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("think-graph", run_e2e, tier="offline"))
