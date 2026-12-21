#!/usr/bin/env python3
"""Standalone E2E test for `frontend-design` (rule catalog, contrast math, plan → audit flow, token sheet, bounded output)."""

from __future__ import annotations

import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402

ALL_TOOLS = {"design_audit", "design_contrast", "design_plan", "design_rules", "design_tokens"}
READONLY = {"design_audit", "design_contrast", "design_rules", "design_tokens"}
GROUPS = ["a11y", "contrast", "plan", "tells", "tokens"]
PLAN = {
    "brief": "为渔港拍卖行做的行情看板",
    "palette": {"ink": "#1b1b1b", "paper": "#f6f3ec", "sea": "#0b6e6e"},
    "type": {"display": "Fraunces", "body": "Inter"},
}

SITE_CSS = """\
:root {
  --ink: #1b1b1b;
  --paper: #f6f3ec;
  --sea: #0b6e6e;
  --on-sea: #ffffff;
  --stray: #d97757;
}
.body { color: #999999; background-color: #ffffff; }
a:focus { outline: none; }
.card { transition: transform .2s ease; }
"""

FIXED_CSS = """\
:root {
  --ink: #1b1b1b;
  --paper: #f6f3ec;
  --sea: #0b6e6e;
  --on-sea: #ffffff;
}
a:focus-visible { outline: 2px solid var(--sea); }
@media (prefers-reduced-motion: reduce) {
  .card { transition: none; }
}
"""

PAGE_HTML = """\
<!doctype html>
<html>
<head><title>Demo</title></head>
<body>
  <img src="a.png">
  <button aria-label="Close"></button>
  <button></button>
  <input type="text">
  <a href="/docs" target="_blank">docs</a>
</body>
</html>
"""

FIXED_HTML = """\
<!doctype html>
<html lang="zh-CN">
<head><meta name="viewport" content="width=device-width, initial-scale=1"><title>Demo</title></head>
<body>
  <img src="a.png" alt="渔港全景">
  <button type="button" aria-label="Close"></button>
  <button>Save</button>
  <label>查询<input type="text"></label>
  <a href="/docs" target="_blank" rel="noopener">docs</a>
</body>
</html>
"""

CARD_TSX = """\
export function Card() {
  return (
    <article>
      <img src={icon} />
      <a href={url} target="_blank">{title} →</a>
      <button onClick={open}><PlusIcon /></button>
    </article>
  );
}
"""

FIXED_TSX = """\
export function Card() {
  return (
    <article>
      <img src={icon} alt="" />
      <a href={url} target="_blank" rel="noreferrer">{title}</a>
      <button type="button" onClick={open}>Open</button>
    </article>
  );
}
"""

TOKENS_CSS = """\
.a { color: #333; border-color: #333333; padding: 13px 16px; margin: 0.5rem; }
.b { background: rgb(51, 51, 51); border-radius: 12px; font-size: 14px; font-family: Inter, sans-serif; }
"""


def put(path: Path, body: str | bytes) -> Path:
    """按字节写入：Windows 的文本模式会把 \\n 换成 \\r\\n，行号就对不上了。"""
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(body.encode("utf-8") if isinstance(body, str) else body)
    return path


def hits(result: dict[str, object]) -> set[tuple[str, str, int]]:
    return {(f["rule"], f["path"], f["line"]) for f in result["findings"]}  # type: ignore[index]


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace

    def check_plan_lifecycle() -> str:
        with ctx.open_mcp() as client:
            client.initialize()
            assert client.call_json("design_plan", {"action": "list"}) == {"plans": []}

            saved = client.call_json("design_plan", {"action": "save", "id": "harbor", **PLAN})
            assert saved["status"] == "draft" and saved["created"] is True, saved
            plan_file = ws / ".zhuye" / "design" / "plans" / "harbor.json"
            assert plan_file.is_file() and saved["path"] == ".zhuye/design/plans/harbor.json", saved
            stored = json.loads(plan_file.read_text(encoding="utf-8"))
            assert stored["palette"] == PLAN["palette"] and stored["status"] == "draft", stored

            # 空洞的自审被拒绝：两段都得写
            hollow = client.call_text(
                "design_plan",
                {"action": "save", "id": "harbor", "self_review": {"generic_risk": "", "changes": "改了字体"}},
                expect_error=True,
            )
            assert "自审" in hollow, hollow
            assert json.loads(plan_file.read_text(encoding="utf-8"))["status"] == "draft"

            # 再次 save 只覆盖给到的字段
            reviewed = client.call_json(
                "design_plan",
                {
                    "action": "save",
                    "id": "harbor",
                    "self_review": {
                        "generic_risk": "海蓝色加上圆角卡片，容易变成又一张 SaaS 仪表盘",
                        "changes": "把强调色移到墨绿，标题改用衬线体",
                    },
                },
            )
            assert reviewed["status"] == "reviewed" and reviewed["created"] is False, reviewed
            got = client.call_json("design_plan", {"action": "get", "id": "harbor"})["plan"]
            assert got["brief"] == PLAN["brief"] and got["type"] == PLAN["type"], got
            assert got["self_review"]["changes"].startswith("把强调色"), got

            auto = client.call_json("design_plan", {"action": "save", "brief": "自动编号的计划"})
            assert auto["id"] == "plan-001" and auto["status"] == "draft", auto
            listed = client.call_json("design_plan", {"action": "list"})
            assert [p["id"] for p in listed["plans"]] == ["harbor", "plan-001"], listed

            # id 会成为文件名：穿越与奇怪字符一律拒绝，缺 brief 的新建也拒绝
            for bad_id in ("../escape", "Harbor", "a", "with/slash", "with space"):
                assert "id" in client.call_text(
                    "design_plan", {"action": "save", "id": bad_id, "brief": "x"}, expect_error=True
                ), bad_id
            assert not (ws / ".zhuye" / "design" / "escape.json").exists()
            assert "brief" in client.call_text("design_plan", {"action": "save"}, expect_error=True)
            assert "bluish" in client.call_text(
                "design_plan", {"action": "save", "brief": "x", "palette": {"sea": "bluish"}}, expect_error=True
            )
            assert "action" in client.call_text("design_plan", {"action": "nuke"}, expect_error=True)
            assert "ghost" in client.call_text("design_plan", {"action": "get", "id": "ghost"}, expect_error=True)

            for plan_id in ("harbor", "plan-001"):
                assert client.call_json("design_plan", {"action": "delete", "id": plan_id}) == {"deleted": plan_id}
            assert client.call_json("design_plan", {"action": "list"}) == {"plans": []}
            assert not plan_file.exists()
        return "plan save / hollow self-review rejected / merge / auto id / id validation / delete"

    ctx.checks.run("plan_lifecycle", check_plan_lifecycle)

    def check_plan_then_audit() -> str:
        put(ws / "site.css", SITE_CSS)
        put(ws / "page.html", PAGE_HTML)
        put(ws / "src/Card.tsx", CARD_TSX)
        with ctx.open_mcp() as client:
            client.initialize()
            before_files = {p.relative_to(ws).as_posix() for p in ws.rglob("*") if p.is_file()}

            # 还没有计划：照常审计，计划状态如实报 none
            before = client.call_json("design_audit", {"paths": ["site.css"]})
            assert before["plan_status"] == "none" and before["files_scanned"] == 1, before
            found = hits(before)
            assert ("contrast", "site.css", 8) in found, before
            assert ("focus-outline", "site.css", 9) in found, before
            assert ("reduced-motion", "site.css", 10) in found, before
            # 对比度 2.85 与去掉焦点轮廓是 error；两个模板化信号是 info；缺 reduced-motion 是 warn
            assert before["counts"] == {"error": 2, "info": 2, "warn": 1}, before

            saved = client.call_json(
                "design_plan",
                {
                    "action": "save",
                    "id": "harbor",
                    **PLAN,
                    "self_review": {
                        "generic_risk": "海蓝色加上圆角卡片，容易变成又一张 SaaS 仪表盘",
                        "changes": "把强调色移到墨绿，标题改用衬线体",
                    },
                },
            )
            assert saved["status"] == "reviewed", saved

            # 不传 plan 时自动对照最近更新的计划；目录递归展开
            audited = client.call_json("design_audit", {"paths": ["."]})
            assert audited["plan_status"] == "reviewed" and audited["plan_id"] == "harbor", audited
            assert audited["files_scanned"] == 3 and audited["truncated"] is False, audited
            found = hits(audited)
            for expected in [
                ("img-alt", "page.html", 5),
                ("button-name", "page.html", 7),
                ("input-label", "page.html", 8),
                ("blank-without-rel", "page.html", 9),
                ("html-lang", "page.html", 2),
                ("viewport-meta", "page.html", 2),
                ("img-alt", "src/Card.tsx", 4),
                ("blank-without-rel", "src/Card.tsx", 5),
                ("arrow-cta", "src/Card.tsx", 5),
                ("button-name", "src/Card.tsx", 6),
                ("off-palette", "site.css", 6),
                ("off-palette", "site.css", 8),
            ]:
                assert expected in found, (expected, audited)
            # 调色板里的三个颜色不算偏离
            assert not any(r == "off-palette" and line in (2, 3, 4) for (r, _, line) in found), audited
            ranks = [{"error": 0, "warn": 1, "info": 2}[f["severity"]] for f in audited["findings"]]  # type: ignore[index]
            assert ranks == sorted(ranks), audited
            assert sum(audited["by_rule"].values()) == audited["total_findings"] == len(audited["findings"]), audited

            # 只跑指定分组
            only_tells = client.call_json("design_audit", {"paths": ["."], "groups": ["tells"]})
            assert only_tells["by_rule"] == {"arrow-cta": 1, "cream-terracotta": 1, "tinted-black": 1}, only_tells
            assert only_tells["counts"] == {"error": 0, "info": 3, "warn": 0}, only_tells

            # 条数上限：先截断再如实报告
            capped = client.call_json("design_audit", {"paths": ["."], "max_findings": 1})
            assert len(capped["findings"]) == 1 and capped["truncated"] is True, capped
            assert capped["total_findings"] == audited["total_findings"], capped

            # 参数与路径校验
            assert "工作区" in client.call_text(
                "design_audit", {"paths": [str(ctx.sandbox.home / "outside.css")]}, expect_error=True
            )
            assert "工作区" in client.call_text("design_audit", {"paths": ["../outside.css"]}, expect_error=True)
            assert "paths" in client.call_text("design_audit", {}, expect_error=True)
            assert "groups" in client.call_text(
                "design_audit", {"paths": ["."], "groups": ["vibes"]}, expect_error=True
            )
            assert "ghost" in client.call_text("design_audit", {"paths": ["."], "plan": "ghost"}, expect_error=True)
            assert "design_nope" in client.call_text("design_nope", {}, expect_error=True)
            client.assert_unknown_method_rejected()

            # 修完之后 error 清零
            put(ws / "site.css", FIXED_CSS)
            put(ws / "page.html", FIXED_HTML)
            put(ws / "src/Card.tsx", FIXED_TSX)
            after = client.call_json("design_audit", {"paths": ["."], "plan": "harbor"})
            assert after["counts"]["error"] == 0, after
            # 留下一个 warn（--on-sea 不在调色板里）和一个 info（--ink 是「带灰的黑」）
            assert after["counts"]["warn"] == 1 and after["counts"]["info"] == 1, after

            # 只读工具确实不落盘：工作区里只多了计划文件
            after_files = {p.relative_to(ws).as_posix() for p in ws.rglob("*") if p.is_file()}
            assert after_files - before_files == {".zhuye/design/plans/harbor.json"}, after_files - before_files

            listed = client.call_json("design_plan", {"action": "list"})
            assert [p["id"] for p in listed["plans"]] == ["harbor"] and listed["plans"][0]["status"] == "reviewed", listed
            deleted = client.call_json("design_plan", {"action": "delete", "id": "harbor"})
            assert deleted == {"deleted": "harbor"}, deleted
            assert client.call_json("design_plan", {"action": "list"}) == {"plans": []}
        return "plan save / review / audit fallback / group filter / bounding / read-only footprint"

    ctx.checks.run("plan_then_audit", check_plan_then_audit)

    def check_rules_contrast_and_tokens() -> str:
        put(ws / "ui.css", TOKENS_CSS)
        put(ws / "public" / "vendor" / "app.min.js", "const a=1;")
        put(ws / "assets" / "logo.png", b"\x89PNG\r\n\x1a\n\x00\x00")
        with ctx.open_mcp() as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-frontend-design", init
            tools = {t["name"]: t for t in client.list_tools()}
            assert set(tools) == ALL_TOOLS, sorted(tools)
            assert {n for n, t in tools.items() if t["annotations"]["readOnlyHint"] is True} == READONLY
            assert all(t["annotations"]["destructiveHint"] is False for t in tools.values())
            assert all(t["name"].startswith("design_") for t in tools.values())
            # 标成只读的工具不能有写文件入口
            assert all("output_path" not in tools[n]["inputSchema"].get("properties", {}) for n in READONLY)

            rules = client.call_json("design_rules", {})
            ids = [r["id"] for r in rules["rules"]]
            assert len(ids) == 28 and len(set(ids)) == 28, ids
            assert sorted({r["group"] for r in rules["rules"]}) == GROUPS == sorted(rules["groups"]), rules

            contrast = client.call_json(
                "design_contrast", {"pairs": [["#777777", "#ffffff"], ["#ffffff", "#0b6e6e"], ["#333", "white"]]}
            )
            first, second, third = contrast["results"]
            assert round(first["ratio"], 2) == 4.48 and first["aa_normal"] is False and first["aa_large"] is True, contrast
            assert first["fix"].startswith("#") and first["fix"] != "#777777", contrast
            assert second["aa_normal"] is True and second["fix"] is None, contrast
            assert third["foreground"] == "#333333" and third["ratio"] == 12.63, contrast
            large = client.call_json("design_contrast", {"pairs": [["#777777", "#ffffff"]], "large": True})
            assert large["results"][0]["fix"] is None, large
            assert "not-a-color" in client.call_text(
                "design_contrast", {"pairs": [["#777777", "not-a-color"]]}, expect_error=True
            )
            assert "pairs" in client.call_text("design_contrast", {}, expect_error=True)

            sheet = client.call_json("design_tokens", {"paths": ["ui.css"]})
            assert sheet["files_scanned"] == 1, sheet
            assert len(sheet["colors"]) == 1 and sheet["colors"][0]["hex"] == "#333333", sheet
            assert (sheet["colors"][0]["spellings"], sheet["colors"][0]["uses"]) == (3, 3), sheet
            assert sorted(sheet["colors"][0]["examples"]) == ["#333", "#333333", "rgb(51, 51, 51)"], sheet
            assert sheet["spacing"] == {"values": ["0.5rem", "13px", "16px"], "off_scale": ["13px"]}, sheet
            assert sheet["radius"] == {"values": ["12px"]} and sheet["font_sizes"] == {"values": ["14px"]}, sheet
            assert sheet["font_families"] == ["Inter", "sans-serif"] and sheet["near_duplicates"] == [], sheet
            assert [f["id"] for f in sheet["flags"]] == ["off-scale-spacing"], sheet

            # 目录走查：压缩产物与二进制资源点名跳过，其它类型静默忽略
            walked = client.call_json("design_audit", {"paths": ["public", "assets"]})
            assert walked["files_scanned"] == 0 and walked["findings"] == [], walked
            assert [s["path"] for s in walked["skipped"]] == [
                "assets/logo.png",
                "public/vendor/app.min.js",
            ], walked
            unsupported = client.call_text(
                "design_audit", {"paths": ["public/vendor/app.min.js"]}, expect_error=True
            )
            assert "不支持的文件类型" in unsupported, unsupported
            assert "missing.css" in client.call_text("design_audit", {"paths": ["missing.css"]}, expect_error=True)
        return "tools/list, 28-rule catalog, WCAG ratios with fix, token sheet, walk skips"

    ctx.checks.run("rules_contrast_and_tokens", check_rules_contrast_and_tokens)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("frontend-design", run_e2e, tier="offline"))
