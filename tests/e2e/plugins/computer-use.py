#!/usr/bin/env python3
"""Standalone E2E test for `computer-use` (default Unavailable degrade + optional GUI lane)."""

from __future__ import annotations

import base64
import os
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    def check_mcp_and_validation() -> str:
        with ctx.open_mcp() as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-computer-use", init
            tools = {t["name"] for t in client.list_tools()}
            assert {
                "computer_screenshot",
                "computer_click",
                "computer_type",
                "computer_key",
                "computer_scroll",
            } <= tools

            # Input validation must reject invalid types/values without touching OS input
            bad_xy = client.call_text("computer_click", {"x": "oops", "y": 10}, expect_error=True)
            assert "整数" in bad_xy, bad_xy
            bad_btn = client.call_text("computer_click", {"x": 1, "y": 1, "button": "hyper"}, expect_error=True)
            assert bad_btn

            # Default dev build returns graceful Unavailable; optional real GUI screenshot when requested
            if os.environ.get("ZHUYE_E2E_GUI") == "1":
                res = client.call_tool("computer_screenshot", {})
                img = res["content"][0]
                assert img["type"] == "image" and img["mimeType"] == "image/png"
                raw = base64.b64decode(img["data"])
                assert raw.startswith(b"\x89PNG\r\n\x1a\n"), "screenshot is not a valid PNG"
                mode_note = f"live GUI screenshot verified ({len(raw)} bytes)"
            else:
                res = client.call_tool("computer_screenshot", {}, expect_error=None)
                if res.get("isError"):
                    txt = client.extract_text(res)
                    assert "不可用" in txt or "permission" in txt.lower() or "screen" in txt.lower() or "error" in txt.lower(), txt
                    mode_note = f"graceful unavailable/permission error: {txt[:80]}"
                else:
                    # Compiled with --features real on a machine that grants Screen Recording
                    img = res["content"][0]
                    assert img["type"] == "image" and base64.b64decode(img["data"]).startswith(b"\x89PNG\r\n\x1a\n")
                    mode_note = "real backend returned valid PNG"
            client.assert_unknown_method_rejected()
        return f"5 tools + validation + {mode_note}"

    ctx.checks.run("computer_use_contract", check_mcp_and_validation)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("computer-use", run_e2e, tier="optional-gui"))
