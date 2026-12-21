#!/usr/bin/env python3
"""Standalone E2E test for `change-sandbox` (PreToolUse shadow hook, timeline tools, diff / undo / export, git commit)."""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, HookRunner, run_plugin_e2e_main  # noqa: E402

ALL_TOOLS = {
    "shadow_abandon",
    "shadow_commit",
    "shadow_diff",
    "shadow_export",
    "shadow_list",
    "shadow_snapshot",
    "shadow_status",
    "shadow_undo",
}
READONLY = {"shadow_diff", "shadow_list", "shadow_status"}
DESTRUCTIVE = {"shadow_abandon", "shadow_undo"}
SESSION = "e2e-session-1"


def sha256(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def git(cwd: Path, *args: str) -> str:
    res = subprocess.run(
        ["git", *args],
        cwd=cwd,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    assert res.returncode == 0, f"git {' '.join(args)} failed: {res.stderr.strip()}"
    return res.stdout


def init_repo(path: Path, files: dict[str, bytes]) -> None:
    path.mkdir(parents=True)
    git(path, "init", "-q")
    git(path, "config", "user.name", "ZhuYe E2E")
    git(path, "config", "user.email", "e2e@zhuye.local")
    git(path, "config", "commit.gpgsign", "false")
    git(path, "config", "core.autocrlf", "false")
    for rel, body in files.items():
        (path / rel).write_bytes(body)
    git(path, "add", "-A")
    git(path, "commit", "-q", "-m", "init")


def pre(tool: str, path: Path | None, workspace: Path, session: str = SESSION) -> dict[str, object]:
    args = {} if path is None else {"path": str(path)}
    event = HookRunner.pre_tool_event(tool, args, workspace)
    ctx = event["ctx"]
    assert isinstance(ctx, dict)
    ctx["session_id"] = session  # 同一会话的多次写进入同一个变更集
    return event


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    shadow = ws / ".zhuye" / "shadow"

    def check_hook_shadows_before_the_write() -> str:
        hr = ctx.hook_runner()
        original = b"one\ntwo\nthree\n"
        a = ws / "a.txt"
        a.write_bytes(original)
        first = hr.run_event("PreToolUse", pre("write", a, ws), match_text="write")
        assert len(first) == 1 and first[0].returncode == 0, first
        assert first[0].decision_json == {"decision": "allow"}, first[0].decision_json
        assert a.read_bytes() == original, "the hook must not touch the file"
        cs = shadow / "c-001"
        digest = sha256(original)
        assert (cs / "objects" / digest).read_bytes() == original
        timeline = [json.loads(line) for line in (cs / "timeline.jsonl").read_text(encoding="utf-8").splitlines()]
        assert [(e["kind"], e["path"], e["sha256"]) for e in timeline] == [("snapshot", "a.txt", digest)], timeline

        # 之后的编辑只记事件，不重复存原文
        a.write_bytes(b"ONE\ntwo\nthree\n")
        edit = hr.run_event("PreToolUse", pre("edit", a, ws), match_text="edit")[0]
        assert edit.decision_json == {"decision": "allow"}, edit.decision_json
        created = ws / "new.txt"
        assert hr.run_event("PreToolUse", pre("write", created, ws), match_text="write")[0].decision_json == {
            "decision": "allow"
        }
        created.write_bytes(b"fresh\n")
        gone = ws / "gone.txt"
        gone.write_bytes(b"bye\n")
        assert hr.run_event("PreToolUse", pre("delete", gone, ws), match_text="delete")[0].decision_json == {
            "decision": "allow"
        }
        gone.unlink()
        # 删除目录：里面每个文件都留影
        (ws / "dir").mkdir()
        (ws / "dir" / "x.txt").write_bytes(b"x\n")
        (ws / "dir" / "y.txt").write_bytes(b"y\n")
        assert hr.run_event("PreToolUse", pre("delete", ws / "dir", ws), match_text="delete")[0].decision_json == {
            "decision": "allow"
        }
        shutil.rmtree(ws / "dir")
        objects = sorted(p.name for p in (cs / "objects").iterdir())
        assert objects == sorted([digest, sha256(b"bye\n"), sha256(b"x\n"), sha256(b"y\n")]), objects

        # 非写工具没有匹配的钩子；缺路径一律放行
        assert hr.run_event("PreToolUse", pre("bash", a, ws), match_text="bash") == []
        assert hr.run_event("PreToolUse", pre("Read", a, ws), match_text="Read") == []
        no_path = hr.run_event("PreToolUse", pre("write", None, ws), match_text="write")[0]
        assert no_path.decision_json == {"decision": "allow"}, no_path.decision_json

        # 工作区外与被排除的目录：放行，且不开新的变更集
        before = sorted(p.name for p in shadow.iterdir() if p.is_dir())
        outside = ctx.sandbox.home / "outside.txt"
        outside.write_bytes(b"x\n")
        assert hr.run_event("PreToolUse", pre("write", outside, ws), match_text="write")[0].decision_json == {
            "decision": "allow"
        }
        dep = ws / "node_modules" / "dep" / "index.js"
        dep.parent.mkdir(parents=True)
        dep.write_bytes(b"x\n")
        excluded = hr.run_event("PreToolUse", pre("write", dep, ws, "excluded-session"), match_text="write")[0]
        assert excluded.decision_json == {"decision": "allow"}, excluded.decision_json
        after = sorted(p.name for p in shadow.iterdir() if p.is_dir())
        assert after == before, (before, after)
        assert not (outside.parent / ".zhuye").exists(), "the hook never writes next to the target"

        # 关闭 workspace_only 后，工作区外的文件也会留影
        relaxed = ctx.hook_runner(config_overrides={"workspace_only": False})
        outside2 = ctx.sandbox.home / "out2.txt"
        outside2.write_bytes(b"y\n")
        assert relaxed.run_event("PreToolUse", pre("write", outside2, ws), match_text="write")[0].decision_json == {
            "decision": "allow"
        }
        return "hook always allows, shadows before the write, dedups objects, skips outside / excluded paths"

    ctx.checks.run("hook_shadows_before_the_write", check_hook_shadows_before_the_write)

    def check_timeline_tools() -> str:
        # 只读工具不创建状态
        empty = ws / "empty-ws"
        empty.mkdir()
        with ctx.open_mcp(cwd=empty) as client:
            client.initialize()
            st = client.call_json("shadow_status", {})
            assert st["change_set"] is None and isinstance(st["git"]["repo"], bool), st
            # E2E 沙箱位于本仓库的 .test-results/ 之下：在不在 git 工作区里取决于运行环境
            assert (st["git"]["toplevel"] is None) == (st["git"]["repo"] is False), st
            assert st["files"] == {"modified": 0, "created": 0, "deleted": 0}, st
            assert not (empty / ".zhuye").exists(), "a read-only tool must not create state"

        with ctx.open_mcp() as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-change-sandbox", init
            tools = {t["name"]: t for t in client.list_tools()}
            assert set(tools) == ALL_TOOLS, sorted(tools)
            assert {n for n, t in tools.items() if t["annotations"]["readOnlyHint"] is True} == READONLY
            assert {n for n, t in tools.items() if t["annotations"]["destructiveHint"] is True} == DESTRUCTIVE

            st = client.call_json("shadow_status", {})
            assert st["change_set"] == "c-001" and st["status"] == "active", st
            assert st["files"] == {"modified": 2, "created": 1, "deleted": 3}, st
            # 工作区外的 out2.txt 与 dir/y.txt 内容相同（"y\n"）：内容寻址只存一份
            assert (st["edits"], st["unshadowed"], st["objects"], st["bytes"]) == (7, 0, 4, 22), st

            files = client.call_json("shadow_list", {})["files"]
            by_path = {f["path"]: f for f in files}
            assert {p for p, f in by_path.items() if not f["outside"]} == {
                "a.txt",
                "dir/x.txt",
                "dir/y.txt",
                "gone.txt",
                "new.txt",
            }, files
            outside_entries = [f for f in files if f["outside"]]
            assert len(outside_entries) == 1 and outside_entries[0]["path"].endswith("out2.txt"), files
            a_entry = by_path["a.txt"]
            assert (a_entry["status"], a_entry["edits"], a_entry["undo"], a_entry["restorable"]) == (
                "modified",
                2,
                "restore",
                True,
            ), a_entry
            assert a_entry["sha256"] == sha256(b"one\ntwo\nthree\n"), a_entry
            assert (by_path["new.txt"]["status"], by_path["new.txt"]["undo"]) == ("created", "delete")
            assert by_path["gone.txt"]["status"] == "deleted" and by_path["dir/y.txt"]["restorable"] is True
            deleted = client.call_json("shadow_list", {"kind": "deleted"})
            assert deleted["total"] == 3 and len(deleted["files"]) == 3, deleted
            assert client.call_json("shadow_list", {"limit": 2})["total"] == 6
            assert "kind" in client.call_text("shadow_list", {"kind": "bogus"}, expect_error=True)

            d = client.call_json("shadow_diff", {"path": "a.txt"})
            assert d["diff"] == "--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,3 @@\n-one\n+ONE\n two\n three", d
            assert (d["added"], d["removed"], d["truncated"]) == (1, 1, False), d
            tight = client.call_json("shadow_diff", {"path": "a.txt", "context": 0})
            assert "@@ -1 +1 @@\n-one\n+ONE" in tight["diff"], tight
            created = client.call_json("shadow_diff", {"path": "new.txt"})
            assert created["diff"] == "--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1 @@\n+fresh", created
            removed = client.call_json("shadow_diff", {"path": "gone.txt"})
            assert removed["diff"] == "--- a/gone.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-bye", removed
            assert "工作区" in client.call_text("shadow_diff", {"path": "../escape.txt"}, expect_error=True)
            assert "missing.txt" in client.call_text("shadow_diff", {"path": "missing.txt"}, expect_error=True)

            exported = client.call_json("shadow_export", {})
            patch = exported["patch"]
            assert exported["files"] == 5 and exported["outside"] == [outside_entries[0]["path"]], exported
            # 补丁应用到一份原始副本上，应得到与当前工作区完全一致的结果。
            # 副本放在系统临时目录：沙箱位于本仓库内，在仓库子目录里跑 git apply 会被静默跳过
            with tempfile.TemporaryDirectory(prefix="zhuye-shadow-e2e-") as tmp:
                pristine = Path(tmp)
                for rel, body in {
                    "a.txt": b"one\ntwo\nthree\n",
                    "gone.txt": b"bye\n",
                    "dir/x.txt": b"x\n",
                    "dir/y.txt": b"y\n",
                }.items():
                    (pristine / rel).parent.mkdir(parents=True, exist_ok=True)
                    (pristine / rel).write_bytes(body)
                (pristine / "change.patch").write_bytes(patch.encode("utf-8"))
                git(pristine, "-c", "core.autocrlf=false", "apply", "--verbose", "--whitespace=nowarn", "change.patch")
                a_after = (pristine / "a.txt").read_bytes()
                assert a_after == b"ONE\ntwo\nthree\n", repr(a_after)
                new_after = (pristine / "new.txt").read_bytes()
                assert new_after == b"fresh\n", repr(new_after)
                assert not (pristine / "gone.txt").exists(), "the patch deletes removed files"
                assert not (pristine / "dir").exists(), "git apply removes an emptied directory"
            written = client.call_json("shadow_export", {"output_path": "review.patch"})
            assert (ws / "review.patch").read_bytes() == patch.encode("utf-8"), written
            assert "工作区" in client.call_text("shadow_export", {"output_path": "../escape.patch"}, expect_error=True)

            single = client.call_json("shadow_undo", {"path": "a.txt"})
            assert single["restored"] == 1 and single["skipped"] == [], single
            assert (ws / "a.txt").read_bytes() == b"one\ntwo\nthree\n"
            everything = client.call_json("shadow_undo", {"all": True})
            assert (everything["restored"], everything["deleted"], everything["skipped"]) == (4, 1, []), everything
            assert not (ws / "new.txt").exists(), "a created file is removed by undo"
            assert (ws / "gone.txt").read_bytes() == b"bye\n" and (ws / "dir" / "y.txt").read_bytes() == b"y\n"
            assert client.call_json("shadow_list", {})["total"] == 0, "restored files leave the timeline"

            assert "all" in client.call_text("shadow_undo", {}, expect_error=True)
            assert "shadow_nope" in client.call_text("shadow_nope", {}, expect_error=True)
            assert "change_set" in client.call_text("shadow_status", {"change_set": "../c-001"}, expect_error=True)
            assert "c-999" in client.call_text("shadow_status", {"change_set": "c-999"}, expect_error=True)
            client.assert_unknown_method_rejected()

            # 放弃：释放对象，之后不能再还原
            abandoned = client.call_json("shadow_abandon", {})
            assert abandoned["status"] == "abandoned" and abandoned["freed_bytes"] > 0, abandoned
            assert not (shadow / "c-001" / "objects").exists()
            assert client.call_json("shadow_status", {})["status"] == "abandoned"
            assert "abandoned" in client.call_text("shadow_undo", {"path": "gone.txt"}, expect_error=True)
        return "status / list / diff / export (git apply round trip) / undo / abandon with error paths"

    ctx.checks.run("timeline_tools", check_timeline_tools)

    def check_git_commit_and_explicit_snapshot() -> str:
        hr = ctx.hook_runner()
        repo = ws / "repo"
        init_repo(repo, {"a.txt": b"one\n", "bash.txt": b"head\n", "tracked.txt": b"t\n"})
        a = repo / "a.txt"
        assert hr.run_event("PreToolUse", pre("write", a, repo, "git-session"), match_text="write")[0].decision_json == {
            "decision": "allow"
        }
        a.write_bytes(b"TWO\n")
        c = repo / "c.txt"
        assert hr.run_event("PreToolUse", pre("write", c, repo, "git-session"), match_text="write")[0].decision_json == {
            "decision": "allow"
        }
        c.write_bytes(b"fresh\n")
        # 经 bash 的改动钩子看不到
        (repo / "bash.txt").write_bytes(b"working\n")
        (repo / "tracked.txt").write_bytes(b"dirty\n")

        with ctx.open_mcp(cwd=repo) as client:
            client.initialize()
            st = client.call_json("shadow_status", {})
            assert st["git"]["repo"] is True and Path(st["git"]["toplevel"]).resolve() == repo.resolve(), st
            assert st["change_set"] == "c-001", st
            snap = client.call_json("shadow_snapshot", {"paths": ["bash.txt", "missing.txt"]})
            assert [s["sha256"] for s in snap["snapshotted"]] == [sha256(b"working\n")], snap
            assert [s["path"] for s in snap["skipped"]] == ["missing.txt"], snap
            again = client.call_json("shadow_snapshot", {"paths": ["bash.txt"]})
            assert again["snapshotted"] == [] and "已在本变更集留影" in again["skipped"][0]["reason"], again
            from_head = client.call_json("shadow_snapshot", {"paths": ["tracked.txt"], "from_git": True})
            assert from_head["snapshotted"][0]["sha256"] == sha256(b"t\n"), from_head
            (repo / "uncommitted.txt").write_bytes(b"n\n")
            absent = client.call_json("shadow_snapshot", {"paths": ["uncommitted.txt"], "from_git": True})
            assert absent["snapshotted"] == [] and absent["skipped"][0]["path"] == "uncommitted.txt", absent
            # 补拍的还原点就是当时的内容：经 bash 再改之后可以还原回去
            (repo / "bash.txt").write_bytes(b"later\n")
            later = client.call_json("shadow_diff", {"path": "bash.txt"})
            assert later["diff"] == "--- a/bash.txt\n+++ b/bash.txt\n@@ -1 +1 @@\n-working\n+later", later
            assert client.call_json("shadow_undo", {"path": "bash.txt"})["restored"] == 1
            assert (repo / "bash.txt").read_bytes() == b"working\n"
            # 还原后文件离开时间线：再补拍一次才会进入提交
            listed = [f["path"] for f in client.call_json("shadow_list", {})["files"]]
            assert "bash.txt" not in listed, listed
            resnap = client.call_json("shadow_snapshot", {"paths": ["bash.txt"]})
            assert [s["sha256"] for s in resnap["snapshotted"]] == [sha256(b"working\n")], resnap

            # 只提交变更集里的路径：钩子外改动的 uncommitted.txt 不进提交
            committed = client.call_json("shadow_commit", {"message": "feat: e2e"})
            commit = committed["commit"]
            assert committed["paths"] == 4, committed
            assert git(repo, "log", "-1", "--format=%s").strip() == "feat: e2e"
            assert git(repo, "show", "HEAD:a.txt") == "TWO\n"
            assert git(repo, "show", "HEAD:bash.txt") == "working\n"
            assert git(repo, "show", "HEAD:tracked.txt") == "dirty\n"
            porcelain = git(repo, "status", "--porcelain")
            assert "uncommitted.txt" in porcelain and "a.txt" not in porcelain, porcelain
            st = client.call_json("shadow_status", {})
            assert st["status"] == "committed" and st["commit"] == commit, st

            # 提交之后同一会话再写：进入新的变更集
            assert hr.run_event("PreToolUse", pre("edit", a, repo, "git-session"), match_text="edit")[0].decision_json == {
                "decision": "allow"
            }
            fresh = client.call_json("shadow_status", {})
            assert (fresh["change_set"], fresh["status"]) == ("c-002", "active"), fresh

        # 不在 git 仓库里的目录无法在这里可靠构造（沙箱本身位于仓库内），提交报错的分支由单测覆盖
        return "explicit snapshot (current / from HEAD), single change-set commit, new set after commit"
        return "explicit snapshot (current / from HEAD), single change-set commit, new set after commit"

    ctx.checks.run("git_commit_and_explicit_snapshot", check_git_commit_and_explicit_snapshot)

    def check_large_change_set_stays_within_the_output_limit() -> str:
        # 单次工具输出有 128 KiB 硬上限：超出会被截成非法 JSON。大变更集必须靠分页与清单上限留在上限之内
        bulk = ws / "bulk"
        bulk.mkdir()
        names = [f"f{i:03}.txt" for i in range(260)]
        for name in names:
            (bulk / name).write_bytes(b"x\n")
        with ctx.open_mcp(cwd=bulk) as client:
            client.initialize()
            snap = client.call_json("shadow_snapshot", {"paths": names})
            assert len(snap["snapshotted"]) == 200 and snap["omitted"] == 60, (len(snap["snapshotted"]), snap.get("omitted"))
            listed: dict[str, object] = {}
            offset = 0
            pages = 0
            while True:
                page = client.call_json("shadow_list", {"limit": 2000, "offset": offset})
                listed.update({f["path"]: f for f in page["files"]})
                pages += 1
                if page["next_offset"] is None:
                    break
                offset = page["next_offset"]
            assert pages >= 1 and len(listed) == 260, (pages, len(listed))
            assert all(f["restorable"] is True for f in listed.values())

            # 超过内联上限的补丁只能写到文件
            big = bulk / "big.txt"
            big.write_bytes(b"a" * 150_000)
            client.call_json("shadow_snapshot", {"paths": ["big.txt"]})
            big.write_bytes(b"b" * 150_000)
            err = client.call_text("shadow_export", {"paths": ["big.txt"]}, expect_error=True)
            assert "96 KiB" in err and "output_path" in err, err
            written = client.call_json("shadow_export", {"paths": ["big.txt"], "output_path": "big.patch"})
            assert written["bytes"] == (bulk / "big.patch").stat().st_size > 96 * 1024, written
            # 压缩成单行的大文件：diff 只保留每行开头
            diff = client.call_json("shadow_diff", {"path": "big.txt"})["diff"]
            assert "已省略" in diff and len(diff) < 2000, len(diff)
        return "lists are capped and paged, oversized patches go to output_path, long diff lines are clipped"

    ctx.checks.run("large_change_set_stays_within_the_output_limit", check_large_change_set_stays_within_the_output_limit)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("change-sandbox", run_e2e, tier="offline"))
