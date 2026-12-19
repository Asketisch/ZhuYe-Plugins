#!/usr/bin/env python3
"""Standalone E2E test for `free-search` (offline engine config introspection + network gate)."""

from __future__ import annotations

import os
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    def check_offline_contract() -> str:
        with ctx.open_mcp(
            config_overrides={
                "allow_network": False,
                "engines": "hackernews,wikipedia",
                "default_lang": "zh",
                "cache_ttl_minutes": 15,
            }
        ) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-free-search", init
            tools = {t["name"] for t in client.list_tools()}
            assert {"free_search", "free_search_news", "free_search_engines"} <= tools

            info = client.call_json("free_search_engines", {})
            assert info["allow_network"] is False, info
            assert info["default_lang"] == "zh" and info["cache_ttl_minutes"] == 15, info
            assert set(info["enabled_engines"]) == {"hackernews", "wikipedia"}, info

            err1 = client.call_text("free_search", {"query": "rust"}, expect_error=True)
            assert "allow_network" in err1, err1
            err2 = client.call_text("free_search_news", {"query": "rust"}, expect_error=True)
            assert "allow_network" in err2, err2
            client.assert_unknown_method_rejected()
        return "offline engine config reflection + allow_network=false gate on search/news"

    ctx.checks.run("offline_config_and_network_gate", check_offline_contract)

    if os.environ.get("ZHUYE_E2E_NET") == "1":
        def check_live_net() -> str:
            with ctx.open_mcp(config_overrides={"allow_network": True, "engines": "hackernews,wikipedia"}) as client:
                client.initialize()
                res = client.call_json("free_search", {"query": "Rust programming language", "max_results": 3})
                assert res["result_count"] >= 1, res
            return f"live meta search returned {res['result_count']} hits"

        ctx.checks.run("live_meta_search", check_live_net)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("free-search", run_e2e, tier="optional-net"))
