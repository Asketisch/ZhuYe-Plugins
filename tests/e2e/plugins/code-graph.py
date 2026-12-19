#!/usr/bin/env python3
"""Standalone E2E test for `code-graph` (incremental SQLite call graph, impact, path, hotspots)."""

from __future__ import annotations

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    repo = ctx.sandbox.init_git_repo(
        files={
            "src/lib.rs": (
                "pub fn entry_fn() {\n    middle_fn();\n}\n\n"
                "pub fn middle_fn() {\n    leaf_fn();\n}\n\n"
                "pub fn leaf_fn() {}\n\n"
                "pub fn orphan_fn() {}\n"
            ),
        }
    )

    def check_graph_and_incremental() -> str:
        with ctx.open_mcp() as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-code-graph", init
            tools = {t["name"] for t in client.list_tools()}
            assert {"cg_index", "cg_query_symbol", "cg_impact", "cg_trace_path", "cg_hotspots", "cg_stats"} <= tools

            idx1 = client.call_json("cg_index", {"repo_path": str(repo)})
            assert idx1["files"] >= 1 and idx1["symbols"] >= 4 and idx1["edges"] >= 2, idx1

            # Second run with no changes skips unchanged files
            idx2 = client.call_json("cg_index", {"repo_path": str(repo)})
            assert idx2["skipped_unchanged"] >= 1 and idx2["indexed_files_this_run"] == 0, idx2

            sym = client.call_json("cg_query_symbol", {"repo_path": str(repo), "symbol": "middle_fn"})
            assert any(c["symbol"] == "entry_fn" for c in sym["callers"]), sym
            assert any(c["symbol"] == "leaf_fn" for c in sym["callees"]), sym

            impact = client.call_json("cg_impact", {"repo_path": str(repo), "symbol": "leaf_fn", "depth": 3})
            impacted_syms = {i["symbol"] for i in impact["impacted"]}
            assert "middle_fn" in impacted_syms and "entry_fn" in impacted_syms, impact

            trace = client.call_json(
                "cg_trace_path",
                {"repo_path": str(repo), "from_symbol": "entry_fn", "to_symbol": "leaf_fn"},
            )
            assert trace["found"] is True and trace["path"] == ["entry_fn", "middle_fn", "leaf_fn"], trace

            hs = client.call_json("cg_hotspots", {"repo_path": str(repo)})
            assert any(u["name"] == "orphan_fn" for u in hs["unreferenced_candidates"]), hs

            stats = client.call_json("cg_stats", {"repo_path": str(repo)})
            assert stats["files"] == idx1["files"]

            # Incremental edit introduces new edge
            (repo / "src" / "lib.rs").write_text(
                "pub fn entry_fn() { middle_fn(); orphan_fn(); }\n"
                "pub fn middle_fn() { leaf_fn(); }\n"
                "pub fn leaf_fn() {}\n"
                "pub fn orphan_fn() {}\n",
                encoding="utf-8",
            )
            idx3 = client.call_json("cg_index", {"repo_path": str(repo)})
            assert idx3["indexed_files_this_run"] == 1, idx3
            sym_after = client.call_json("cg_query_symbol", {"repo_path": str(repo), "symbol": "orphan_fn"})
            assert any(c["symbol"] == "entry_fn" for c in sym_after["callers"]), sym_after
            client.assert_unknown_method_rejected()
        return "index/skip-unchanged/callers/BFS impact/path trace/hotspots/incremental update"

    ctx.checks.run("code_graph_lifecycle", check_graph_and_incremental)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("code-graph", run_e2e, tier="offline"))
