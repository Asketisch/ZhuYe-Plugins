#!/usr/bin/env python3
"""Standalone E2E test for `dev-flow` (interview ledger, readiness gate, brief, evidence-backed notes, handoff)."""

from __future__ import annotations

from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402

ALL_TOOLS = {"flow_brief", "flow_handoff", "flow_note", "flow_record", "flow_start", "flow_status"}
READONLY = {"flow_brief", "flow_handoff", "flow_status"}
TOPIC = "checkout-retry"
GOAL = "结账请求超时后自动重试，最多三次，并且不让用户重复付款"
SPEC = "# 结账\n\n超时 5 秒后提示用户重试，不自动重试。\n"
BRIEF_SECTIONS = ["# 需求简报：", "## 目标", "## 决定", "## 假设", "## 未闭合的问题", "## 覆盖情况"]
HANDOFF_SECTIONS = [
    "# 交接：",
    "## 目标",
    "## 已完成（有证据）",
    "## 进行中（未验证）",
    "## 受阻",
    "## 决定与假设",
    "## 下一步",
    "## 未闭合的问题",
]


def put(path: Path, body: str) -> Path:
    """按字节写入：Windows 的文本模式会把 \\n 换成 \\r\\n，行号就对不上了。"""
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(body.encode("utf-8"))
    return path


def record(client, dimension: str, question: str, **extra) -> dict:
    return client.call_json("flow_record", {"topic": TOPIC, "dimension": dimension, "question": question, **extra})


def note(client, kind: str, text: str, **extra) -> dict:
    return client.call_json("flow_note", {"topic": TOPIC, "kind": kind, "text": text, **extra})


def assert_sections_in_order(markdown: str, sections: list[str]) -> None:
    previous = -1
    for section in sections:
        at = markdown.find(section)
        assert at > previous, f"缺少 {section}，或它的顺序不对：\n{markdown}"
        previous = at


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace

    def check_interview_ledger_to_brief() -> str:
        put(ws / "docs" / "spec.md", SPEC)
        with ctx.open_mcp() as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-dev-flow", init
            tools = {t["name"]: t for t in client.list_tools()}
            assert set(tools) == ALL_TOOLS, sorted(tools)
            assert {n for n, t in tools.items() if t["annotations"]["readOnlyHint"] is True} == READONLY
            assert all(t["annotations"]["destructiveHint"] is False for t in tools.values())
            assert all(t["name"].startswith("flow_") for t in tools.values())
            # 标成只读的工具不能有写文件入口
            assert all("output_path" not in tools[n]["inputSchema"].get("properties", {}) for n in READONLY)

            started = client.call_json(
                "flow_start",
                {"kind": "feature", "id": TOPIC, "title": "结账失败自动重试", "goal": GOAL},
            )
            assert started["topic"]["id"] == TOPIC and started["topic"]["kind"] == "feature", started
            assert started["ready"] is False and started["covered"] == [], started
            assert len(started["next_questions"]) == 11 and started["next_questions"][0]["dimension"] == "users", started

            # 一次一个问答：来源的那一行原文被记进台账
            first = record(
                client,
                "users",
                "谁来用这个重试？",
                answer="只有下单的普通买家；客服不能替买家触发",
                sources=["docs/spec.md:3"],
            )
            assert (first["question"]["id"], first["question"]["status"]) == ("q1", "answered"), first
            assert first["covered"] == ["users"] and len(first["next_questions"]) == 10, first
            assert first["question"]["sources"][0]["quote"] == "超时 5 秒后提示用户重试，不自动重试。", first

            # 用户没答上来也要记：留在 open，并挡住就绪，但不覆盖这个维度
            pending = record(client, "trigger", "从哪个入口触发重试？")
            assert pending["question"]["status"] == "open" and pending["open_blocking"] == 1, pending
            assert pending["covered"] == ["users"], pending

            # 含糊的回答被拒绝
            for vague in ("随便", "TBD", "up to you", "都行"):
                err = client.call_text(
                    "flow_record",
                    {"topic": TOPIC, "dimension": "edge", "question": "并发点两次会怎样？", "answer": vague},
                    expect_error=True,
                )
                assert "含糊" in err, (vague, err)
            # 回答与推迟互斥；推迟必须带假设
            assert "互斥" in client.call_text(
                "flow_record",
                {"topic": TOPIC, "dimension": "edge", "question": "并发点两次会怎样？", "answer": "用幂等键挡住", "assumption": "先不管"},
                expect_error=True,
            )
            assert "assumption" in client.call_text(
                "flow_record",
                {"topic": TOPIC, "dimension": "rollout", "question": "需要开关吗？", "reason": "先不聊"},
                expect_error=True,
            )

            # 凭 question_id 补答
            closed = client.call_json(
                "flow_record",
                {"topic": TOPIC, "question_id": "q2", "answer": "只在订单详情页由买家手动点「再试一次」，不做后台自动重试"},
            )
            assert closed["question"]["status"] == "answered" and closed["open_blocking"] == 0, closed

            # 现在定不了的问题带着默认假设推迟
            deferred = record(
                client,
                "rollout",
                "需要开关或灰度吗？",
                assumption="先不加开关，全量发布",
                reason="等运营确认灰度范围",
            )
            assert deferred["question"]["status"] == "deferred" and "rollout" in deferred["covered"], deferred

            # 没就绪时简报被拒绝，并说明差什么
            gated = client.call_text("flow_brief", {"topic": TOPIC}, expect_error=True)
            assert "require_ready=false" in gated and "8 个维度" in gated, gated
            draft = client.call_json("flow_brief", {"topic": TOPIC, "require_ready": False})
            assert draft["ready"] is False and "草稿" in draft["markdown"], draft

            # 把剩下的维度问完
            res: dict = {}
            for dimension in ("inputs", "outputs", "edge", "permissions", "data", "failure", "observability", "non_goals"):
                res = record(
                    client,
                    dimension,
                    f"{dimension} 这一块要怎么定？",
                    answer=f"{dimension}：按文档与现有约定处理，不额外猜测",
                )
            assert res["ready"] is True and res["next_questions"] == [], res

            status = client.call_json("flow_status", {"topic": TOPIC})
            assert status["ready"] is True and status["ready_blockers"] == [], status
            assert status["dimensions"]["uncovered"] == [] and status["counts"]["deferred"] == 1, status
            assert status["assumptions"][0]["assumption"] == "先不加开关，全量发布", status

            brief = client.call_json("flow_brief", {"topic": TOPIC})
            assert brief["ready"] is True, brief
            assert_sections_in_order(brief["markdown"], BRIEF_SECTIONS)
            markdown = brief["markdown"]
            assert "- 只在订单详情页由买家手动点「再试一次」，不做后台自动重试" in markdown, markdown
            assert "`docs/spec.md:3`" in markdown and "先不加开关，全量发布" in markdown, markdown
            assert "| rollout | 已推迟 |" in markdown and "| users | 已回答 |" in markdown, markdown
            assert "草稿" not in markdown, markdown
            assert (ws / ".zhuye" / "flow" / "checkout-retry.json").is_file()
        return "11 dimensions, quoted sources, open/deferred questions, vague answers rejected, gated brief"

    ctx.checks.run("interview_ledger_to_brief", check_interview_ledger_to_brief)

    def check_evidence_and_handoff() -> str:
        put(ws / "src" / "retry.rs", "pub fn retry() {}\n")
        with ctx.open_mcp() as client:
            client.initialize()
            # 换一个进程仍然读得到台账：磁盘上的文件是唯一事实源
            listed = client.call_json("flow_status", {})
            assert [t["id"] for t in listed["topics"]] == [TOPIC] and listed["topics"][0]["ready"] is True, listed

            empty = client.call_json("flow_handoff", {"topic": TOPIC})
            assert empty["complete"] is False and empty["issues"] == ["没有记录下一步"], empty

            # done 必须带过了的证据
            assert "证据" in client.call_text(
                "flow_note", {"topic": TOPIC, "kind": "done", "text": "重试逻辑完成"}, expect_error=True
            )
            assert "退出码" in client.call_text(
                "flow_note",
                {"topic": TOPIC, "kind": "done", "text": "重试逻辑完成", "evidence": [{"command": "cargo test", "exit_code": 101}]},
                expect_error=True,
            )
            assert "src/missing.rs" in client.call_text(
                "flow_note",
                {"topic": TOPIC, "kind": "done", "text": "重试逻辑完成", "evidence": [{"path": "src/missing.rs", "line": 1}]},
                expect_error=True,
            )
            assert "99" in client.call_text(
                "flow_note",
                {"topic": TOPIC, "kind": "done", "text": "重试逻辑完成", "evidence": [{"path": "src/retry.rs", "line": 99}]},
                expect_error=True,
            )
            assert "evidence" in client.call_text(
                "flow_note", {"topic": TOPIC, "kind": "done", "text": "重试逻辑完成", "evidence": "yes"}, expect_error=True
            )
            assert "kind" in client.call_text("flow_note", {"topic": TOPIC, "kind": "shrug", "text": "x"}, expect_error=True)

            done = note(
                client,
                "done",
                "重试逻辑完成，单测通过",
                evidence=[{"command": "cargo test -p shop retry", "exit_code": 0}, {"path": "src/retry.rs", "line": 1}],
            )
            assert done == {"note": {"id": "n1", "kind": "done", "chars": 11}, "notes": 1}, done
            # 做了没验证的只能是 progress
            assert note(client, "progress", "幂等键写到一半")["note"]["kind"] == "progress"
            note(client, "context", "改动集中在 src/checkout 与 tests/checkout.rs")
            note(client, "blocked", "等支付网关的沙箱账号")
            note(client, "decision", "重试上限放配置，不写死")
            note(client, "next", "先补幂等键的测试，再跑 cargo test -p shop")

            handoff = client.call_json("flow_handoff", {"topic": TOPIC})
            assert handoff["complete"] is True and handoff["issues"] == [], handoff
            assert_sections_in_order(handoff["markdown"], HANDOFF_SECTIONS)
            markdown = handoff["markdown"]
            assert "`cargo test -p shop retry`（退出码 0）" in markdown and "src/retry.rs:1" in markdown, markdown
            assert "幂等键写到一半" in markdown and "重试上限放配置，不写死" in markdown, markdown
            # 访谈里推迟的假设自动进交接
            assert "先不加开关，全量发布" in markdown and GOAL in markdown, markdown

            # 悬而未决的阻塞问题进交接：它是信息，不算交接文档本身的缺陷
            record(client, "edge", "并发点两次会不会重复付款？")
            later = client.call_json("flow_handoff", {"topic": TOPIC})
            assert later["complete"] is True and later["open_questions"] == 1, later
            assert "并发点两次会不会重复付款？" in later["markdown"], later
        return "done needs passing evidence, progress for unverified work, handoff sections and issues"

    ctx.checks.run("evidence_and_handoff", check_evidence_and_handoff)

    def check_validation_and_config() -> str:
        outside = put(ctx.sandbox.home / "outside.md", "外部文档\n")
        with ctx.open_mcp(config_overrides={"allow_vague": True, "max_notes": 20}) as client:
            client.initialize()
            # 配置生效：含糊回答放行，但如实标记
            flagged = record(client, "edge", "超时时间设为多久？", answer="随便")
            assert (flagged["question"]["vague"], flagged["question"]["status"]) == (True, "answered"), flagged
            assert client.call_json("flow_status", {"topic": TOPIC})["counts"]["vague"] == 1
            # 配置生效：max_notes 封顶
            for i in range(14):
                note(client, "context", f"背景 {i}")
            capped = client.call_text("flow_note", {"topic": TOPIC, "kind": "context", "text": "再多一条"}, expect_error=True)
            assert "max_notes" in capped, capped

            before = {p.relative_to(ws).as_posix() for p in ws.rglob("*") if p.is_file()}
            assert "kind" in client.call_text(
                "flow_start", {"kind": "vibes", "title": "t", "goal": GOAL}, expect_error=True
            )
            assert "含糊" in client.call_text(
                "flow_start", {"kind": "feature", "title": "t", "goal": "随便做做"}, expect_error=True
            )
            assert "id" in client.call_text(
                "flow_start", {"kind": "feature", "id": "../x", "title": "t", "goal": GOAL}, expect_error=True
            )
            assert "已存在" in client.call_text(
                "flow_start", {"kind": "feature", "id": TOPIC, "title": "t", "goal": GOAL}, expect_error=True
            )
            assert "vibes" in client.call_text(
                "flow_record", {"topic": TOPIC, "dimension": "vibes", "question": "q"}, expect_error=True
            )
            assert "工作区" in client.call_text(
                "flow_record",
                {"topic": TOPIC, "dimension": "edge", "question": "依据是什么？", "sources": [str(outside)]},
                expect_error=True,
            )
            assert "ghost" in client.call_text("flow_record", {"topic": "ghost", "dimension": "edge", "question": "q"}, expect_error=True)
            assert "ghost" in client.call_text("flow_handoff", {"topic": "ghost"}, expect_error=True)
            assert "topic" in client.call_text("flow_brief", {}, expect_error=True)
            assert "flow_nope" in client.call_text("flow_nope", {}, expect_error=True)
            client.assert_unknown_method_rejected()

            auto = client.call_json("flow_start", {"kind": "bugfix", "title": "登录偶发 500", "goal": GOAL})
            assert auto["topic"]["id"] == "topic-001" and len(auto["next_questions"]) == 7, auto
            assert [t["id"] for t in client.call_json("flow_status", {})["topics"]] == [TOPIC, "topic-001"]

            # 只读工具不落盘：只多出了新建的主题文件
            after = {p.relative_to(ws).as_posix() for p in ws.rglob("*") if p.is_file()}
            assert after - before == {".zhuye/flow/topic-001.json"}, after - before
        return "config overrides (allow_vague, max_notes), id / path / dimension validation, read-only footprint"

    ctx.checks.run("validation_and_config", check_validation_and_config)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("dev-flow", run_e2e, tier="offline"))
