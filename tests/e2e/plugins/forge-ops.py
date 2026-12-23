#!/usr/bin/env python3
"""Standalone E2E test for `forge-ops` (git detect, offline changelog, loopback GitHub/GitLab mock)."""

from __future__ import annotations

import json
from pathlib import Path
import sys
from urllib.parse import urlsplit

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, LocalHttpMock, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    repo = ctx.sandbox.init_git_repo(
        remote_url="https://github.com/acme/demo-repo.git",
        files={"README.md": "# demo\n"},
        commit_message="feat: add initial e2e scaffold",
    )
    gh_tok = "ghp_e2eForgeTestToken12345"

    def handler(method: str, path: str, headers: dict[str, str], body: bytes) -> tuple[int, dict[str, str], bytes]:
        route = urlsplit(path).path
        ct = {"Content-Type": "application/json"}
        if route == "/repos/acme/demo-repo/pulls":
            return 200, ct, json.dumps([{
                "number": 7,
                "title": "Add E2E harness",
                "state": "open",
                "user": {"login": "alice"},
                "head": {"ref": "feat/e2e"},
                "base": {"ref": "main"},
                "draft": False,
                "html_url": "https://github.com/acme/demo-repo/pull/7",
            }]).encode()
        if route == "/repos/acme/demo-repo/pulls/7":
            return 200, ct, json.dumps({
                "title": "Add E2E harness",
                "state": "open",
                "user": {"login": "alice"},
                "mergeable": True,
                "additions": 100,
                "deletions": 5,
                "changed_files": 2,
                "body": "PR body",
                "html_url": "https://github.com/acme/demo-repo/pull/7",
            }).encode()
        if route == "/repos/acme/demo-repo/pulls/7/files":
            return 200, ct, json.dumps([{"filename": "tests/e2e.py", "status": "added", "additions": 100, "deletions": 0}]).encode()
        if route == "/repos/acme/demo-repo/issues":
            return 200, ct, json.dumps([
                {"number": 3, "title": "Bug report", "state": "open", "user": {"login": "bob"}, "labels": [{"name": "bug"}], "html_url": "u3"},
                {"number": 7, "title": "PR duplicate", "state": "open", "user": {"login": "alice"}, "pull_request": {}, "labels": [], "html_url": "u7"},
            ]).encode()
        if route == "/repos/acme/demo-repo/actions/runs":
            return 200, ct, json.dumps({
                "workflow_runs": [{"id": 99, "name": "ci", "status": "completed", "conclusion": "failure", "head_branch": "main", "event": "push", "created_at": "2026-12-01T00:00:00Z", "html_url": "u99"}]
            }).encode()
        return 404, ct, b'{"message":"not found"}'

    with LocalHttpMock(handler) as http:
        def check_forge_ops() -> str:
            with ctx.open_mcp(
                config_overrides={
                    "github_api_base": http.url,
                    "github_token": gh_tok,
                    "allow_custom_api_base": True,
                    "allow_private_networks": True,
                },
                secrets=(gh_tok,),
            ) as client:
                init = client.initialize()
                assert init["serverInfo"]["name"] == "zhuye-forge-ops-server", init

                det = client.call_json("forge_repo_detect", {"root_path": str(repo)})
                assert det["provider"] == "github" and det["repoSlug"] == "acme/demo-repo", det

                prs = client.call_json("forge_pr_list", {"root_path": str(repo)})
                assert prs["count"] == 1 and prs["items"][0]["number"] == 7, prs

                pr = client.call_json("forge_pr_inspect", {"root_path": str(repo), "number": 7})
                assert pr["changedFilesCount"] == 2 and pr["files"][0]["filename"] == "tests/e2e.py", pr

                issues = client.call_json("forge_issue_list", {"root_path": str(repo)})
                assert issues["count"] == 1 and issues["items"][0]["number"] == 3, issues

                ci = client.call_json("forge_ci_runs", {"root_path": str(repo)})
                assert ci["count"] == 1 and ci["runs"][0]["conclusion"] == "failure", ci

                notes = client.call_json("forge_release_notes", {"root_path": str(repo)})
                assert notes["totalCommits"] >= 1 and "initial e2e scaffold" in notes["markdown"], notes
                assert any(r["headers"].get("authorization") == f"Bearer {gh_tok}" for r in http.requests)
                client.assert_unknown_method_rejected()
            return "repo detect + PR list/inspect + filtered issues + CI runs + offline release notes"

        ctx.checks.run("forge_ops_github_mock_and_changelog", check_forge_ops)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("forge-ops", run_e2e, tier="loopback"))
