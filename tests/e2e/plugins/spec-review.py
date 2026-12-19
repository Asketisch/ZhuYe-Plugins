#!/usr/bin/env python3
"""Standalone E2E test for `spec-review` (SDD specs, ADR, annotations, HTML/MD export, diff audit)."""

from __future__ import annotations

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    repo = ctx.sandbox.init_git_repo(files={"src/main.rs": "fn main() {}\n"})

    def check_spec_and_review() -> str:
        with ctx.open_mcp(config_overrides={"allow_writes": True}) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-spec-review", init

            created = client.call_json(
                "spec_create",
                {
                    "repo_path": str(repo),
                    "slug": "auth-flow",
                    "title": "Auth Flow",
                    "summary": "Session token refresh",
                    "requirements": ["Refresh token before expiry"],
                },
            )
            assert created["slug"] == "auth-flow" and created["requirements_count"] == 1

            specs = client.call_json("spec_list", {"repo_path": str(repo)})
            assert specs["count"] == 1

            status = client.call_json("spec_status", {"repo_path": str(repo), "slug": "auth-flow"})
            if status["tasks"]:
                tid = status["tasks"][0]["id"]
                upd = client.call_json(
                    "spec_update_task",
                    {"repo_path": str(repo), "slug": "auth-flow", "task_id": tid, "status": "done"},
                )
                assert upd["status"] == "done"

            adr = client.call_json(
                "spec_add_adr",
                {
                    "repo_path": str(repo),
                    "slug": "auth-flow",
                    "title": "Use opaque refresh tokens",
                    "context": "Need instant revocation",
                    "decision": "Store hash server-side",
                    "consequences": "One DB lookup per refresh",
                },
            )
            assert adr["adr_id"].startswith("ADR-"), adr

            ann = client.call_json(
                "review_annotate",
                {
                    "repo_path": str(repo),
                    "slug": "auth-flow",
                    "target_file": "src/main.rs",
                    "line_start": 1,
                    "kind": "request_changes",
                    "body": "Add error handling here",
                },
            )
            ann_id = ann["id"]
            listed = client.call_json("review_list_annotations", {"repo_path": str(repo), "slug": "auth-flow"})
            assert listed["count"] == 1

            fb = client.call_text("review_export_feedback", {"repo_path": str(repo), "slug": "auth-flow"})
            assert "Add error handling here" in fb

            html = client.call_json("review_export_html", {"repo_path": str(repo), "slug": "auth-flow"})
            assert Path(html["output_path"]).is_file() and html["bytes"] > 0

            res = client.call_json(
                "review_resolve_annotation",
                {"repo_path": str(repo), "slug": "auth-flow", "id": ann_id, "resolved": True},
            )
            assert res["status"] == "resolved"

            # Add dirty line for simplify audit
            (repo / "src" / "main.rs").write_text("fn main() {\n    let x = 1;\n}\n", encoding="utf-8")
            audit = client.call_json("review_simplify_audit", {"repo_path": str(repo)})
            assert audit["added_lines"] >= 1, audit

            # Invalid slug rejected
            bad = client.call_text(
                "spec_create",
                {"repo_path": str(repo), "slug": "../bad!", "title": "x", "summary": "y"},
                expect_error=True,
            )
            assert "slug" in bad, bad
            client.assert_unknown_method_rejected()
        return "spec CRUD + ADR + annotations + HTML/MD export + diff audit"

    ctx.checks.run("spec_and_review_lifecycle", check_spec_and_review)

    def check_allow_writes_false() -> str:
        with ctx.open_mcp(config_overrides={"allow_writes": False}) as client:
            client.initialize()
            err = client.call_text(
                "spec_create",
                {"repo_path": str(repo), "slug": "blocked", "title": "t", "summary": "s"},
                expect_error=True,
            )
            assert "allow_writes" in err, err
        return "allow_writes=false blocks writes"

    ctx.checks.run("allow_writes_gate", check_allow_writes_false)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("spec-review", run_e2e, tier="offline"))
