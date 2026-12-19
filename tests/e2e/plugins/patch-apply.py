#!/usr/bin/env python3
"""Standalone E2E test for `patch-apply` (atomic rollback, fuzzy match, backups, delete/escape guards)."""

from __future__ import annotations

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    f1 = ws / "a.txt"
    f2 = ws / "b.txt"
    f1.write_text("line1\nline2\nline3\n", encoding="utf-8")
    f2.write_text("alpha\nbeta\ngamma\n", encoding="utf-8")

    # 1. All-or-nothing rollback when hunk 2 fails, plus delete & escape guards
    def check_rollback_and_guards() -> str:
        with ctx.open_mcp(config_overrides={"allow_write": True, "allow_delete": False, "create_backup": True}) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-patch-apply", init

            conflict_diff = (
                "--- a/a.txt\n+++ b/a.txt\n"
                "@@ -1,3 +1,3 @@\n"
                " line1\n-line2\n+LINE2_MOD\n line3\n"
                "--- a/b.txt\n+++ b/b.txt\n"
                "@@ -1,3 +1,3 @@\n"
                " alpha\n-DOES_NOT_EXIST\n+BETA\n gamma\n"
            )
            valid = client.call_json("patch_validate", {"diff": conflict_diff})
            assert valid["valid"] is True and valid["file_count"] == 2

            err = client.call_text("patch_apply", {"repo_path": str(ws), "diff": conflict_diff}, expect_error=True)
            assert "回滚" in err or "匹配失败" in err, err
            assert f1.read_text(encoding="utf-8") == "line1\nline2\nline3\n", "file 1 was mutated despite hunk 2 failure!"

            # Delete guard
            del_diff = "--- a/a.txt\n+++ /dev/null\n@@ -1,3 +0,0 @@\n-line1\n-line2\n-line3\n"
            del_err = client.call_text("patch_apply", {"repo_path": str(ws), "diff": del_diff}, expect_error=True)
            assert "allow_delete" in del_err, del_err

            # Escape guard
            esc_diff = "--- a/../outside.txt\n+++ b/../outside.txt\n@@ -0,0 +1,1 @@\n+nope\n"
            esc_err = client.call_text("patch_preview", {"repo_path": str(ws), "diff": esc_diff}, expect_error=True)
            assert "越出工作区" in esc_err, esc_err

            # Successful fuzzy-offset apply creates .bak
            ok_diff = (
                "--- a/a.txt\n+++ b/a.txt\n"
                "@@ -10,3 +10,3 @@\n"
                " line1\n-line2\n+LINE2_OK\n line3\n"
            )
            prev = client.call_json("patch_preview", {"repo_path": str(ws), "diff": ok_diff})
            assert prev["dry_run"] is True and "line2" in f1.read_text(encoding="utf-8")

            applied = client.call_json("patch_apply", {"repo_path": str(ws), "diff": ok_diff})
            assert applied["dry_run"] is False and "LINE2_OK" in f1.read_text(encoding="utf-8")
            assert (ws / "a.txt.bak").is_file(), "expected .bak backup file"
            client.assert_unknown_method_rejected()
        return "atomic rollback + delete/escape guards + fuzzy offset + .bak backup"

    ctx.checks.run("atomic_rollback_and_guards", check_rollback_and_guards)

    # 2. allow_write=false blocks patch_apply
    def check_allow_write_false() -> str:
        with ctx.open_mcp(config_overrides={"allow_write": False}) as client:
            client.initialize()
            diff = "--- a/b.txt\n+++ b/b.txt\n@@ -1,3 +1,3 @@\n alpha\n-beta\n+BETA\n gamma\n"
            err = client.call_text("patch_apply", {"repo_path": str(ws), "diff": diff}, expect_error=True)
            assert "allow_write" in err, err
        return "allow_write=false blocks patch_apply"

    ctx.checks.run("allow_write_gate", check_allow_write_false)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("patch-apply", run_e2e, tier="offline"))
