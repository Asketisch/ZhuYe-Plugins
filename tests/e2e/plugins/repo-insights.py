#!/usr/bin/env python3
"""Standalone E2E test for `repo-insights` (overview, outline, hotspots, debt, diff risk, codemod)."""

from __future__ import annotations

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    repo = ctx.sandbox.init_git_repo(
        files={
            "src/lib.rs": "pub fn alpha_calc(x: i32) -> i32 {\n    // TODO: optimize\n    let old_token = x + 1;\n    old_token\n}\n",
            "src/app.ts": "export function runApp(name: string) { return name; }\n",
            "Cargo.toml": '[package]\nname = "sample"\nversion = "0.1.0"\n',
        }
    )
    lib_rs = repo / "src" / "lib.rs"

    # 1. Read-only analytics + codemod dry-run guard
    def check_analysis_and_guard() -> str:
        with ctx.open_mcp(config_overrides={"allow_codemod_apply": False, "max_file_lines_budget": 100}) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-repo-insights", init
            ov = client.call_json("repo_overview", {"root_path": str(repo)})
            assert ov["totalSourceFiles"] >= 2, ov
            out = client.call_json("repo_outline", {"file_path": str(lib_rs)})
            assert out["symbolCount"] >= 1 and any(s.get("name") == "alpha_calc" for s in out["symbols"]), out
            hs = client.call_json("repo_hotspots", {"root_path": str(repo), "days": 30})
            assert hs["hotspotCount"] >= 1, hs
            debt = client.call_json("repo_tech_debt", {"root_path": str(repo)})
            assert debt["markerCount"] >= 1, debt

            # Modify file so diff risk sees a change
            lib_rs.write_text(lib_rs.read_text(encoding="utf-8") + "\n// extra line\n", encoding="utf-8")
            risk = client.call_json("repo_diff_risk", {"root_path": str(repo)})
            assert risk["changedFileCount"] == 1 and risk["additions"] >= 1, risk

            dry = client.call_json(
                "repo_codemod",
                {"root_path": str(repo), "find_regex": "old_token", "replace_with": "new_token", "dry_run": True},
            )
            assert dry["dryRun"] is True and dry["totalReplacements"] >= 2, dry
            assert "old_token" in lib_rs.read_text(encoding="utf-8")

            err = client.call_text(
                "repo_codemod",
                {"root_path": str(repo), "find_regex": "old_token", "replace_with": "new_token", "dry_run": False},
                expect_error=True,
            )
            assert "allow_codemod_apply" in err, err
            client.assert_unknown_method_rejected()
        return "overview/outline/hotspots/debt/diff_risk + dry_run guard"

    ctx.checks.run("analytics_and_codemod_guard", check_analysis_and_guard)

    # 2. Codemod apply with backup creation
    def check_codemod_apply() -> str:
        with ctx.open_mcp(config_overrides={"allow_codemod_apply": True}) as client:
            client.initialize()
            res = client.call_json(
                "repo_codemod",
                {"root_path": str(repo), "find_regex": "old_token", "replace_with": "new_token", "dry_run": False},
            )
            assert res["dryRun"] is False and res["totalReplacements"] >= 2 and res["backupDir"], res
            assert "new_token" in lib_rs.read_text(encoding="utf-8")
            assert Path(res["backupDir"]).is_dir(), res["backupDir"]
        return f"applied with backup at {res['backupDir']}"

    ctx.checks.run("codemod_apply_with_backup", check_codemod_apply)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("repo-insights", run_e2e, tier="offline"))
