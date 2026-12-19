#!/usr/bin/env python3
"""Standalone E2E test for `output-compactor` (PostToolUse rewrite + FTS5 BM25 + token ledger)."""

from __future__ import annotations

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    anchor = "CRITICAL_ANCHOR_NEEDLE_777"
    noisy = "\n".join(
        [f"\x1b[32mCompiling crate-{i} v0.1.0\x1b[0m" for i in range(180)]
        + [f"error[E0425]: cannot find value `{anchor}` in this scope"]
        + [f"\x1b[32mFinished step {i}\x1b[0m" for i in range(60)]
    )

    # 1. Hook compacts noisy bash output while preserving error anchor & archiving to FTS5
    def check_compact_hook_and_fts_mcp() -> str:
        cfg = {
            "mode": "compact",
            "min_compress_bytes": 256,
            "max_output_lines": 40,
            "archive_raw_to_fts": True,
            "preserve_errors": True,
        }
        hr = ctx.hook_runner(config_overrides=cfg)
        payload = {
            "kind": "post_tool_use",
            "tool": "bash",
            "args": {"command": "cargo test"},
            "result": {"is_error": False, "content": [{"type": "text", "text": noisy}]},
            "workspace": str(ws),
        }
        r = hr.run_event("PostToolUse", payload, match_text="bash")[0]
        assert r.returncode == 0, r
        dec = r.decision_json
        assert dec and dec.get("decision") == "rewrite_tool_output", f"expected rewrite_tool_output, got {r.stdout[:300]}"
        assert dec["metadata"]["bytes_after"] < dec["metadata"]["bytes_before"], dec["metadata"]
        assert anchor in dec["output"], "error anchor line was stripped during compaction!"

        # 2. Query archived raw output & ledger via MCP server
        with ctx.open_mcp(config_overrides=cfg) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-output-compactor", init

            docs = client.call_json("ctx_list_docs", {})
            assert docs["count"] >= 1, docs
            doc_id = docs["docs"][0]["doc_id"]

            hits = client.call_json("ctx_search", {"query": anchor})
            assert hits["count"] >= 1 and any(h["doc_id"] == doc_id for h in hits["hits"]), hits

            chunk = client.call_json("ctx_get_chunk", {"doc_id": doc_id, "start_line": 1, "end_line": 20})
            assert "Compiling crate-0" in chunk["content"], chunk

            stats = client.call_json("ctx_stats", {})
            assert stats["compaction_events"] >= 1 and stats["total_saved_bytes"] > 0, stats

            pruned = client.call_json("ctx_prune", {"doc_id": doc_id})
            assert pruned["removed_docs"] == 1, pruned
            client.assert_unknown_method_rejected()
        return f"compacted {dec['metadata']['bytes_before']}->{dec['metadata']['bytes_after']}B, preserved anchor, FTS5 BM25 + prune ok"

    ctx.checks.run("hook_compact_and_fts5_roundtrip", check_compact_hook_and_fts_mcp)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("output-compactor", run_e2e, tier="offline"))
