#!/usr/bin/env python3
"""Standalone E2E test for `docs-lookup` (allow_network=false gate + unconditional SSRF block)."""

from __future__ import annotations

import os
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, LocalHttpMock, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    def check_offline_gate() -> str:
        with ctx.open_mcp(config_overrides={"allow_network": False}) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-docs-lookup", init
            tools = {t["name"] for t in client.list_tools()}
            assert {"docs_resolve_library", "docs_fetch_library", "docs_search_mdn", "docs_fetch_llms_txt"} <= tools
            for tool_name, args in (
                ("docs_resolve_library", {"library": "serde"}),
                ("docs_fetch_library", {"library": "serde", "ecosystem": "rust"}),
                ("docs_search_mdn", {"query": "dialog"}),
                ("docs_fetch_llms_txt", {"base_url": "https://example.com"}),
            ):
                err = client.call_text(tool_name, args, expect_error=True)
                assert "allow_network" in err, f"{tool_name}: {err}"
            client.assert_unknown_method_rejected()
        return "all 4 tools reject cleanly when allow_network=false"

    ctx.checks.run("allow_network_false_gate", check_offline_gate)

    with LocalHttpMock() as http:
        def check_ssrf_block() -> str:
            with ctx.open_mcp(config_overrides={"allow_network": True}) as client:
                client.initialize()
                for bad_url in (http.url, "http://localhost:8080", "http://169.254.169.254/"):
                    client.call_text("docs_fetch_llms_txt", {"base_url": bad_url}, expect_error=True)
                assert not http.requests, "docs_fetch_llms_txt leaked request to loopback!"
            return "llms.txt SSRF guard blocked loopback/localhost/IMDS"

        ctx.checks.run("llms_txt_ssrf_block", check_ssrf_block)

    if os.environ.get("ZHUYE_E2E_NET") == "1":
        def check_live_net() -> str:
            with ctx.open_mcp(config_overrides={"allow_network": True}) as client:
                client.initialize()
                res = client.call_json("docs_resolve_library", {"library": "serde", "ecosystem": "rust"})
                assert res["count"] >= 1, res
            return f"live resolve returned {res['count']} candidates"

        ctx.checks.run("live_docs_resolve", check_live_net)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("docs-lookup", run_e2e, tier="optional-net"))
