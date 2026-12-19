#!/usr/bin/env python3
"""Standalone E2E test for `task-board` (Kanban 6-column flow, dependency gating, WIP, exports)."""

from __future__ import annotations

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace

    def check_kanban_flow() -> str:
        with ctx.open_mcp(config_overrides={"allow_writes": True, "wip_limit": 1}) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-task-board", init

            c1 = client.call_json("board_add_card", {"repo_path": str(ws), "title": "Foundation", "priority": "p0"})["card"]
            c2 = client.call_json(
                "board_add_card",
                {"repo_path": str(ws), "title": "Feature", "priority": "p1", "depends_on": [c1["id"]]},
            )["card"]
            c3 = client.call_json("board_add_card", {"repo_path": str(ws), "title": "Parallel", "priority": "p2"})["card"]

            ready = client.call_json("board_ready", {"repo_path": str(ws)})
            ready_ids = [c["id"] for c in ready["ready_cards"]]
            assert c1["id"] in ready_ids and c2["id"] not in ready_ids, ready

            # Dependency blocker prevents moving c2 before c1 is done
            blk = client.call_text(
                "board_move_card",
                {"repo_path": str(ws), "id": c2["id"], "column": "in_progress"},
                expect_error=True,
            )
            assert "未完成前置依赖" in blk, blk

            # WIP warning triggered when moving second card into in_progress with wip_limit=1
            client.call_json("board_move_card", {"repo_path": str(ws), "id": c1["id"], "column": "in_progress"})
            m_wip = client.call_json("board_move_card", {"repo_path": str(ws), "id": c3["id"], "column": "in_progress"})
            assert m_wip["wip_warning"], m_wip

            # Completing c1 unblocks c2
            client.call_json("board_move_card", {"repo_path": str(ws), "id": c1["id"], "column": "done"})
            client.call_json("board_move_card", {"repo_path": str(ws), "id": c2["id"], "column": "in_progress"})

            md = client.call_text("board_export_markdown", {"repo_path": str(ws)})
            assert "Foundation" in md and "Feature" in md, md

            html = client.call_json("board_export_html", {"repo_path": str(ws)})
            assert Path(html["output_path"]).is_file() and html["cards"] == 3, html
            client.assert_unknown_method_rejected()
        return "add/ready/dependency gate/WIP warning/MD & HTML export"

    ctx.checks.run("kanban_flow_and_gates", check_kanban_flow)

    def check_allow_writes_false() -> str:
        with ctx.open_mcp(config_overrides={"allow_writes": False}) as client:
            client.initialize()
            err = client.call_text(
                "board_add_card",
                {"repo_path": str(ws), "title": "blocked"},
                expect_error=True,
            )
            assert "allow_writes" in err, err
        return "allow_writes=false blocks mutations"

    ctx.checks.run("allow_writes_gate", check_allow_writes_false)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("task-board", run_e2e, tier="offline"))
