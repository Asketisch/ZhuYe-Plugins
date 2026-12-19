#!/usr/bin/env python3
"""Standalone E2E test for `openwiki` (sync, preserve NOTES, verify, query, agents block)."""

from __future__ import annotations

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    repo = ctx.sandbox.init_git_repo(
        files={
            "Cargo.toml": '[package]\nname = "mini"\nversion = "0.1.0"\n',
            "src/lib.rs": 'pub fn greet_user() -> &\'static str { std::env::var("DEMO_FLAG").ok(); "hi" }\n',
        }
    )

    def check_wiki_lifecycle() -> str:
        with ctx.open_mcp(config_overrides={"allow_write": True}) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-openwiki", init

            sync = client.call_json("openwiki_sync", {"repo_path": str(repo)})
            assert sync["total_files"] >= 1 and len(sync["updated_pages"]) >= 1, sync

            status = client.call_json("openwiki_status", {"repo_path": str(repo)})
            assert status["manifest_exists"] is True and status["needs_sync"] is False, status

            note_marker = "HUMAN_NOTE_PERSISTS_E2E"
            upd = client.call_json(
                "openwiki_update_notes",
                {"repo_path": str(repo), "page": "index.md", "notes": note_marker},
            )
            assert upd["updated"] is True

            # Force re-sync must preserve BEGIN:NOTES .. END:NOTES
            client.call_json("openwiki_sync", {"repo_path": str(repo), "force": True})
            index_md = client.call_text("openwiki_read_page", {"repo_path": str(repo), "page": "index.md"})
            assert note_marker in index_md, "manual NOTES block was clobbered by force re-sync"

            verify = client.call_json("openwiki_verify", {"repo_path": str(repo)})
            assert verify["ok"] is True and not verify["dead_links"], verify

            q = client.call_json("openwiki_query", {"repo_path": str(repo), "query": "greet_user"})
            assert q["count"] >= 1, q

            block = client.call_text("openwiki_export_agents_block", {"repo_path": str(repo)})
            assert "index.md" in block or "wiki" in block.lower(), block

            # Path traversal guard
            esc = client.call_text(
                "openwiki_read_page",
                {"repo_path": str(repo), "page": "../Cargo.toml"},
                expect_error=True,
            )
            assert ".." in esc or "安全限制" in esc, esc
            client.assert_unknown_method_rejected()
        return "sync/NOTES preservation/verify/BM25 query/traversal guard"

    ctx.checks.run("wiki_lifecycle", check_wiki_lifecycle)

    def check_allow_write_false() -> str:
        with ctx.open_mcp(config_overrides={"allow_write": False}) as client:
            client.initialize()
            err = client.call_text("openwiki_sync", {"repo_path": str(repo)}, expect_error=True)
            assert "allow_write" in err, err
        return "allow_write=false blocks sync"

    ctx.checks.run("allow_write_gate", check_allow_write_false)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("openwiki", run_e2e, tier="offline"))
