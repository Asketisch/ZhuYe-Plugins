#!/usr/bin/env python3
"""Standalone E2E test for `git-tools` (MCP branch/checkpoint tools + `zhuye-cp-hook`)."""

from __future__ import annotations

from pathlib import Path
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, HookRunner, run_plugin_e2e_main  # noqa: E402


def _git_tags(repo: Path) -> str:
    return subprocess.run(
        ["git", "tag", "--list"],
        cwd=repo,
        capture_output=True,
        text=True,
        check=True,
    ).stdout


def run_e2e(ctx: E2EContext) -> None:
    repo = ctx.sandbox.init_git_repo(files={"a.txt": "v1\n"})
    # Keep non_repo outside the outer ZhuYe-Plugins git checkout so `git` does not walk up to develop.
    non_repo_ctx = tempfile.TemporaryDirectory(prefix="zhuye-non-repo-")
    non_repo = Path(non_repo_ctx.name).resolve()
    try:
        _run_git_e2e(ctx, repo, non_repo)
    finally:
        non_repo_ctx.cleanup()


def _run_git_e2e(ctx: E2EContext, repo: Path, non_repo: Path) -> None:

    # 1. MCP branch summary & checkpoint creation
    def check_mcp_tools() -> str:
        with ctx.open_mcp() as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-git-tools", init
            tools = {t["name"] for t in client.list_tools()}
            assert {"git_branch_summary", "git_checkpoint_create"} <= tools

            summary = client.call_text("git_branch_summary", {"cwd": str(repo)})
            assert "branch:" in summary, summary

            clean_cp = client.call_text("git_checkpoint_create", {"cwd": str(repo), "label": "clean"})
            if "no-changes" not in clean_cp:
                log_stat = subprocess.run(
                    ["git", "log", "-n", "2", "--stat", "--name-status"],
                    cwd=repo,
                    capture_output=True,
                    text=True,
                    check=False,
                ).stdout
                cfg = subprocess.run(
                    ["git", "config", "--list", "--show-origin"],
                    cwd=repo,
                    capture_output=True,
                    text=True,
                    check=False,
                ).stdout
                raise AssertionError(f"{clean_cp}\n--- log ---\n{log_stat}\n--- cfg ---\n{cfg}")

            (repo / "a.txt").write_text("v2\n", encoding="utf-8")
            dirty_cp = client.call_text("git_checkpoint_create", {"cwd": str(repo), "label": "e2e-snap"})
            assert "created @" in dirty_cp, dirty_cp
            assert "zhuye-cp/" in _git_tags(repo)

            # Non-repo returns clear error
            err = client.call_text("git_branch_summary", {"cwd": str(non_repo)}, expect_error=True)
            assert "git 仓库" in err, err
            client.assert_unknown_method_rejected()
        return "branch_summary + clean/dirty checkpoint + non-repo error"

    ctx.checks.run("git_mcp_tools", check_mcp_tools)

    # 2. zhuye-cp-hook must ALWAYS exit 0 (Stop hook fail-closed guard)
    def check_stop_hook() -> str:
        hr = ctx.hook_runner()

        # Garbage stdin
        r_bad = hr.run_event("Stop", "not json {{{", cwd=repo)[0]
        assert r_bad.returncode == 0, r_bad

        # Missing workspace must skip without tagging
        (repo / "a.txt").write_text("v3\n", encoding="utf-8")
        tags_before = _git_tags(repo)
        r_no_ws = hr.run_event("Stop", {}, cwd=repo)[0]
        assert r_no_ws.returncode == 0 and "skip" in r_no_ws.stderr, r_no_ws
        assert _git_tags(repo) == tags_before

        # Non-repo
        r_plain = hr.run_event("Stop", HookRunner.stop_event(non_repo), cwd=non_repo)[0]
        assert r_plain.returncode == 0 and "checkpoint failed" in r_plain.stderr, r_plain

        # Dirty repo creates checkpoint tag
        r_dirty = hr.run_event("Stop", HookRunner.stop_event(repo), cwd=repo)[0]
        assert r_dirty.returncode == 0 and "checkpoint created" in r_dirty.stderr, r_dirty
        assert _git_tags(repo) != tags_before

        # Clean repo exits 0 with no changes
        r_clean = hr.run_event("Stop", HookRunner.stop_event(repo), cwd=repo)[0]
        assert r_clean.returncode == 0 and ("no changes" in r_clean.stderr or "no snapshot" in r_clean.stderr), r_clean
        return "all 5 Stop hook paths exited 0 with exact stderr markers"

    ctx.checks.run("stop_hook_always_exit_zero", check_stop_hook)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("git-tools", run_e2e, tier="offline"))
