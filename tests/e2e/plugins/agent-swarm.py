#!/usr/bin/env python3
"""Standalone E2E test for `agent-swarm` (run/brief/report lifecycle, consensus merge, evidence verify)."""

from __future__ import annotations

import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402

ALL_TOOLS = {
    "swarm_run_create",
    "swarm_brief_add",
    "swarm_report_submit",
    "swarm_merge",
    "swarm_verify",
    "swarm_status",
    "swarm_list",
}
INSTRUCTIONS = "逐行审查认证模块，定位注入、越权与令牌校验缺陷，并给出可复核的证据。"


def _finding(sev: str, title: str, path: str, line: int) -> dict[str, object]:
    return {"severity": sev, "title": title, "path": path, "line": line, "description": "d"}


def _report(status: str, findings: list[dict[str, object]], **extra: object) -> dict[str, object]:
    return {"status": status, "title": "r", "findings": findings, "summary": "s", **extra}


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    runs = ws / ".zhuye" / "swarm" / "runs"
    run_id = "e2e-review"

    def check_lifecycle() -> str:
        with ctx.open_mcp() as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-agent-swarm", init
            tools = {t["name"]: t for t in client.list_tools()}
            assert set(tools) == ALL_TOOLS, sorted(tools)
            assert {n for n, t in tools.items() if t["annotations"]["readOnlyHint"] is True} == {
                "swarm_status",
                "swarm_list",
            }
            assert all(t["annotations"]["destructiveHint"] is False for t in tools.values())

            bad = client.call_text(
                "swarm_run_create", {"run_id": "../x", "title": "t", "pattern": "review"}, expect_error=True
            )
            assert "run_id" in bad, bad
            bad = client.call_text(
                "swarm_run_create", {"run_id": run_id, "title": "t", "pattern": "storm"}, expect_error=True
            )
            assert "pattern" in bad, bad

            create = {"run_id": run_id, "title": "认证模块评审", "pattern": "review"}
            run = client.call_json("swarm_run_create", create)
            assert run["created"] is True and run["status"] == "open" and run["max_parallel"] == 4, run
            assert (runs / run_id / "run.json").is_file()
            again = client.call_json("swarm_run_create", create)
            assert again["created"] is False and again["title"] == "认证模块评审", again

            briefs = []
            for role in ("reviewer", "researcher", "reviewer", "scout"):
                briefs.append(
                    client.call_json(
                        "swarm_brief_add",
                        {
                            "run_id": run_id,
                            "role": role,
                            "title": f"审查 {role}",
                            "instructions": INSTRUCTIONS,
                            "files": ["src/auth.rs"],
                        },
                    )
                )
            assert [b["brief_id"] for b in briefs] == ["b-001", "b-002", "b-003", "b-004"], briefs
            report_path = Path(briefs[0]["report_path"])
            assert report_path.is_absolute() and report_path.is_relative_to(ws), report_path
            assert report_path.name == "b-001.json" and "reports" in report_path.parts, report_path
            prompt = briefs[0]["prompt"]
            assert INSTRUCTIONS in prompt and "src/auth.rs" in prompt, prompt
            assert str(report_path) in prompt and "不要修改任何文件" in prompt, prompt

            capped = client.call_text(
                "swarm_brief_add",
                {"run_id": run_id, "role": "scout", "title": "5th", "instructions": INSTRUCTIONS},
                expect_error=True,
            )
            assert "并发上限" in capped, capped
            bad_role = client.call_text(
                "swarm_brief_add",
                {"run_id": run_id, "role": "wizard", "title": "t", "instructions": INSTRUCTIONS},
                expect_error=True,
            )
            assert "role" in bad_role, bad_role

            # 报告内联提交
            first = client.call_json(
                "swarm_report_submit",
                {
                    "run_id": run_id,
                    "brief_id": "b-001",
                    "report": _report(
                        "done",
                        [
                            _finding("high", "SQL injection in login", "src/auth.rs", 40),
                            _finding("medium", "Token not rotated", "src/token.rs", 10),
                        ],
                    ),
                },
            )
            assert first["report_id"] == "b-001" and first["findings"] == 2, first
            saved: dict[str, object] = json.loads((runs / run_id / "reports" / "b-001.json").read_text(encoding="utf-8"))
            assert saved["status"] == "done" and saved["severity"] == {"high": 1, "medium": 1}, saved

            # 子代理自己写盘的报告按路径提交
            written = ws / "subagent-b002.json"
            written.write_text(
                json.dumps(
                    _report(
                        "done",
                        [_finding("high", "Sql injection in the login handler", "src/auth.rs", 42)],
                    )
                ),
                encoding="utf-8",
            )
            second = client.call_json(
                "swarm_report_submit", {"run_id": run_id, "brief_id": "b-002", "path": str(written)}
            )
            assert second["status"] == "done" and second["findings"] == 1, second

            bad = client.call_text(
                "swarm_report_submit",
                {"run_id": run_id, "brief_id": "b-003", "report": {"status": "done", "findings": [{"severity": "high"}]}},
                expect_error=True,
            )
            assert "title" in bad, bad

            # 没有简报的临时报告要带角色
            no_role = client.call_text(
                "swarm_report_submit", {"run_id": run_id, "report": _report("done", [])}, expect_error=True
            )
            assert "role" in no_role, no_role
            adhoc = client.call_json(
                "swarm_report_submit",
                {
                    "run_id": run_id,
                    "role": "oracle",
                    "report": _report(
                        "done",
                        [],
                        claims=[
                            {"claim": "tests pass", "command": "cargo test", "exit_code": 0},
                            {"claim": "an assertion without any evidence"},
                        ],
                    ),
                },
            )
            assert adhoc["report_id"] == "r-001" and adhoc["claims"] == 2, adhoc

            st = client.call_json("swarm_status", {"run_id": run_id})
            assert st["briefs"]["total"] == 4 and st["briefs"]["pending"] == 2, st["briefs"]
            assert st["briefs"]["submitted"] == 2 and st["reports"]["total"] == 3, st
            assert st["status"] == "open" and st["findings"]["high"] == 2, st
            client.assert_unknown_method_rejected()

        # pipeline：下一阶段要等上一阶段收齐
        with ctx.open_mcp() as client:
            client.initialize()
            client.call_json("swarm_run_create", {"run_id": "e2e-pipe", "title": "t", "pattern": "pipeline"})
            stage = {"run_id": "e2e-pipe", "role": "scout", "title": "s1", "instructions": INSTRUCTIONS, "stage": 1}
            assert client.call_json("swarm_brief_add", stage)["brief_id"] == "b-001"
            early = client.call_text("swarm_brief_add", {**stage, "title": "s2", "stage": 2}, expect_error=True)
            assert "b-001" in early, early
            client.call_json(
                "swarm_report_submit", {"run_id": "e2e-pipe", "brief_id": "b-001", "report": _report("done", [])}
            )
            assert client.call_json("swarm_brief_add", {**stage, "title": "s2", "stage": 2})["brief_id"] == "b-002"
        return "run/brief/report lifecycle (inline + file), caps, pipeline stages, adhoc report"

    ctx.checks.run("run_brief_report_lifecycle", check_lifecycle)

    def check_merge_verify_list() -> str:
        # 新进程：状态来自磁盘而不是上一个 MCP 进程的内存
        with ctx.open_mcp() as client:
            client.initialize()
            st = client.call_json("swarm_status", {"run_id": run_id})
            assert st["reports"]["total"] == 3 and st["briefs"]["pending"] == 2, st

            merged = client.call_json("swarm_merge", {"run_id": run_id})
            assert merged["reports"] == 3 and merged["findings_total"] == 3, merged
            assert merged["issues"] == 2 and merged["digest_truncated"] is False, merged
            top = merged["consensus"][0]
            assert top["count"] == 2 and top["raised_by"] == "2/3" and top["path"] == "src/auth.rs", top
            assert top["conflict"] is False and sorted(top["reports"]) == ["b-001", "b-002"], top
            assert [s["title"] for s in merged["singles"]] == ["Token not rotated"], merged["singles"]
            assert "2/3" in merged["digest"] and "b-001" in merged["digest"], merged["digest"]
            on_disk = json.loads((runs / run_id / "merge.json").read_text(encoding="utf-8"))
            assert on_disk["issues"] == 2 and on_disk["merged_at"], on_disk.keys()

            st = client.call_json("swarm_status", {"run_id": run_id})
            assert st["status"] == "merged", st
            assert st["merge"]["consensus"] == 1 and st["merge"]["singles"] == 1, st["merge"]

            verified = client.call_json("swarm_verify", {"run_id": run_id})
            assert (verified["claims"], verified["verified"], verified["unverified"]) == (2, 1, 1), verified
            oracle = next(r for r in verified["reports"] if r["report"] == "r-001")
            assert "证据" in oracle["unverified"][0]["reason"], oracle
            assert (runs / run_id / "verification.json").is_file()

            runs_list = client.call_json("swarm_list", {})
            assert [r["run_id"] for r in runs_list["runs"]][:2] == [run_id, "e2e-pipe"], runs_list
            assert runs_list["runs"][0]["status"] == "merged" and runs_list["runs"][0]["reports"] == 3

            ghost = client.call_text("swarm_status", {"run_id": "ghost"}, expect_error=True)
            assert "ghost" in ghost, ghost
            traversal = client.call_text("swarm_merge", {"run_id": "../e2e-review"}, expect_error=True)
            assert "run_id" in traversal, traversal
        return "cross-process persistence, consensus 2/3 + single source, evidence verify, list"

    ctx.checks.run("merge_verify_and_list", check_merge_verify_list)

    def check_digest_cap_from_config() -> str:
        with ctx.open_mcp(config_overrides={"digest_max_kb": 2}) as client:
            client.initialize()
            client.call_json("swarm_run_create", {"run_id": "e2e-digest", "title": "t", "pattern": "fanout"})
            findings = [
                _finding("low", f"Finding number {i} with a fairly long descriptive title", "src/a.rs", i * 50)
                for i in range(80)
            ]
            client.call_json(
                "swarm_report_submit",
                {"run_id": "e2e-digest", "role": "reviewer", "report": _report("done", findings)},
            )
            merged = client.call_json("swarm_merge", {"run_id": "e2e-digest"})
            assert len(merged["digest"].encode()) <= 2 * 1024, len(merged["digest"])
            assert merged["digest_truncated"] is True and "已截断" in merged["digest"], merged["digest"]
            # 截断只影响摘要；完整清单仍在盘上
            on_disk = json.loads((runs / "e2e-digest" / "merge.json").read_text(encoding="utf-8"))
            assert len(on_disk["singles"]) == 80
        return "digest capped by plugin config (2 KiB), full merge kept on disk"

    ctx.checks.run("digest_cap_from_config", check_digest_cap_from_config)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("agent-swarm", run_e2e, tier="offline"))
