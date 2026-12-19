#!/usr/bin/env python3
"""Standalone E2E test for `code-search` (degraded local mode + loopback coidx HTTP mock)."""

from __future__ import annotations

import json
from pathlib import Path
import sys
from urllib.parse import parse_qs, urlsplit

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, LocalHttpMock, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    admin_tok = "coidx-admin-e2e-token-789"

    # 1. Degraded mode when no base_url and no local coidx binary
    def check_degraded_mode() -> str:
        with ctx.open_mcp(config_overrides={"mode": "remote"}) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-code-search", init
            tools = {t["name"] for t in client.list_tools()}
            assert "code_search" in tools and "code_status" in tools, tools
            err = client.call_text("code_status", {}, expect_error=True)
            assert "degraded" in err, err
            client.assert_unknown_method_rejected()
        return "degraded mode answers initialize/tools/list/clear error"

    ctx.checks.run("degraded_mode", check_degraded_mode)

    # 2. Remote mode against loopback coidx mock
    def handler(method: str, path: str, headers: dict[str, str], body: bytes) -> tuple[int, dict[str, str], bytes]:
        parts = urlsplit(path)
        route = parts.path
        qs = parse_qs(parts.query)
        ct = {"Content-Type": "application/json"}
        if route == "/healthz":
            return 200, ct, b"ok"
        if route == "/about":
            return 200, ct, json.dumps({"shards": 2, "docs": 42}).encode()
        if route == "/api/repos":
            return 200, ct, json.dumps({"repos": [{"name": "demo/repo", "commits": ["abc"]}]}).encode()
        if route == "/api/admin/branches":
            if headers.get("authorization") != f"Bearer {admin_tok}":
                return 401, ct, b'{"error":"unauthorized"}'
            return 200, ct, json.dumps({"branches": [{"repo_name": "demo/repo", "name": "main"}]}).encode()
        if route == "/api/search":
            return 200, ct, json.dumps({
                "Result": {
                    "FileCount": 1,
                    "Files": [{
                        "FileName": "src/lib.rs",
                        "Repository": "demo/repo",
                        "Language": "Rust",
                        "Branches": ["main"],
                        "LineMatches": [{"LineNumber": 3, "Line": "pub fn search_hit() {}", "FileName": False}],
                    }],
                },
                "Page": {"offset": 0, "total": 1, "partial": False},
            }).encode()
        if route == "/api/file":
            return 200, ct, json.dumps({
                "Content": "pub fn search_hit() {}\n",
                "Repo": qs.get("repo", [""])[0],
                "Path": qs.get("path", [""])[0],
                "Commit": "abc123",
                "Size": 23,
                "Offset": 0,
                "Truncated": False,
            }).encode()
        if route == "/api/dir":
            return 200, ct, json.dumps({"Dirs": ["src"], "Files": ["Cargo.toml"], "Total": 2, "Truncated": False}).encode()
        return 404, ct, b'{"error":"not found"}'

    with LocalHttpMock(handler) as http:
        def check_remote_mode() -> str:
            cfg = {
                "mode": "remote",
                "base_url": http.url,
                "admin_token": admin_tok,
                "default_repo": "demo/repo",
                "default_branch": "main",
            }
            with ctx.open_mcp(config_overrides=cfg, secrets=(admin_tok,)) as client:
                init = client.initialize()
                assert init["serverInfo"]["name"] == "zhuye-code-search", init
                tools = {t["name"] for t in client.list_tools()}
                assert "code_index_repo" not in tools, "remote mode should omit code_index_repo"

                st = client.call_json("code_status", {})
                assert st["mode"] == "remote" and st["docs"] == 42 and st["has_admin_token"] is True, st

                repos = client.call_text("code_list_repos", {})
                assert "demo/repo" in repos, repos

                branches = client.call_text("code_list_branches", {"repo": "demo/repo"})
                assert "main" in branches, branches

                srch = client.call_text("code_search", {"query": "search_hit"})
                assert "src/lib.rs" in srch, srch

                rd = client.call_text("code_read_file", {"path": "src/lib.rs"})
                assert "pub fn search_hit()" in rd, rd

                ls = client.call_text("code_list_files", {"dir": ""})
                assert "Cargo.toml" in ls and "src" in ls, ls

                # Ensure admin_token was sent ONLY to /api/admin/branches
                non_admin_leaks = [
                    r["path"] for r in http.requests
                    if not r["path"].startswith("/api/admin/") and admin_tok in str(r["headers"])
                ]
                assert not non_admin_leaks, f"admin_token leaked to non-admin endpoints: {non_admin_leaks}"
                client.assert_unknown_method_rejected()
            return "remote status/repos/branches(auth)/search/read/list_files + token scoping"

        ctx.checks.run("remote_coidx_mock", check_remote_mode)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("code-search", run_e2e, tier="loopback"))
