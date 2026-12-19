#!/usr/bin/env python3
"""Standalone E2E test for `notify-bridge` (SSRF guard, loopback webhook + HMAC, TurnSettled hook)."""

from __future__ import annotations

import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, LocalHttpMock, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    bearer = "notify-bearer-secret-999"
    ding_secret = "ding-hmac-secret-888"

    with LocalHttpMock() as http:
        # 1. Default allow_private_webhooks=false SSRF-blocks 127.0.0.1
        def check_ssrf_block() -> str:
            with ctx.open_mcp(
                config_overrides={
                    "desktop_notify": False,
                    "allow_private_webhooks": False,
                    "generic_webhook_url": f"{http.url}/blocked",
                }
            ) as client:
                init = client.initialize()
                assert init["serverInfo"]["name"] == "zhuye-notify-bridge", init
                st = client.call_json("notify_status", {})
                assert st["allow_private_webhooks"] is False, st
                res = client.call_json("notify_send", {"title": "T", "message": "M", "channels": ["generic"]})
                assert res["sent_count"] == 0 and res["results"][0]["ok"] is False, res
                assert not http.requests, "SSRF guard leaked request to 127.0.0.1!"
            return "default SSRF guard blocked loopback webhook"

        ctx.checks.run("ssrf_default_block", check_ssrf_block)

        # 2. allow_private_webhooks=true delivers generic + DingTalk HMAC webhook and hides secrets
        def check_delivery_and_hook() -> str:
            cfg = {
                "enabled": True,
                "desktop_notify": False,
                "allow_private_webhooks": True,
                "generic_webhook_url": f"{http.url}/generic",
                "generic_bearer_token": bearer,
                "dingtalk_webhook_url": f"{http.url}/ding",
                "dingtalk_secret": ding_secret,
                "notify_on_error": True,
                "min_tool_calls": 3,
                "cooldown_secs": 30,
            }
            with ctx.open_mcp(config_overrides=cfg, secrets=(bearer, ding_secret)) as client:
                client.initialize()
                st = client.call_json("notify_status", {})
                assert bearer not in str(st) and ding_secret not in str(st), "secret leaked in notify_status"
                sent = client.call_json("notify_send", {"title": "E2E", "message": "Webhook ok", "level": "success"})
                assert sent["sent_count"] == 2, sent
                assert any(r["path"] == "/generic" and r["headers"].get("authorization") == f"Bearer {bearer}" for r in http.requests)
                assert any(r["path"].startswith("/ding?") and "sign=" in r["path"] for r in http.requests)
                hist = client.call_json("notify_history", {"limit": 10})
                assert hist["count"] >= 1, hist
                client.assert_unknown_method_rejected()

            # TurnSettled hook triggers on error and exits 0 (second call throttled by cooldown)
            before = len(http.requests)
            hr = ctx.hook_runner(config_overrides=cfg)
            payload = json.dumps({"had_error": True, "tool_calls": 4, "summary": "build failed", "workspace": str(ws)})
            r1 = hr.run_event("TurnSettled", payload)[0]
            assert r1.returncode == 0 and r1.decision_json == {"decision": "allow"}, r1
            after1 = len(http.requests)
            assert after1 > before, "TurnSettled hook did not send webhook"

            r2 = hr.run_event("TurnSettled", payload)[0]
            assert r2.returncode == 0 and r2.decision_json == {"decision": "allow"}, r2
            assert len(http.requests) == after1, "cooldown_secs failed to debounce duplicate notification"

            # Unreachable port still fails open with exit 0
            hr_down = ctx.hook_runner(config_overrides={**cfg, "cooldown_secs": 0, "generic_webhook_url": "http://127.0.0.1:9/dead", "dingtalk_webhook_url": ""})
            r_down = hr_down.run_event("TurnSettled", payload)[0]
            assert r_down.returncode == 0 and r_down.decision_json == {"decision": "allow"}, r_down
            return f"generic+DingTalk HMAC delivered ({len(http.requests)} hits), cooldown debounced, unreachable exit 0"

        ctx.checks.run("webhook_hmac_and_turn_settled_hook", check_delivery_and_hook)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("notify-bridge", run_e2e, tier="loopback"))
