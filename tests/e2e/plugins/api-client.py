#!/usr/bin/env python3
"""Standalone E2E test for `api-client` (SSRF guard, REST/GraphQL, redaction, OpenAPI, webhook)."""

from __future__ import annotations

import json
from pathlib import Path
import sys
import urllib.request

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, LocalHttpMock, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    openapi_file = ws / "openapi.json"
    openapi_file.write_text(
        json.dumps(
            {
                "openapi": "3.0.3",
                "info": {"title": "E2E API", "version": "1.0.0"},
                "servers": [{"url": "https://api.example.com"}],
                "paths": {
                    "/items": {"get": {"operationId": "listItems", "tags": ["items"], "summary": "List items"}},
                },
            }
        ),
        encoding="utf-8",
    )
    tok = "api-secret-bearer-token-456"

    def handler(method: str, path: str, headers: dict[str, str], body: bytes) -> tuple[int, dict[str, str], bytes]:
        ct = {"Content-Type": "application/json"}
        if path == "/left":
            return 200, ct, json.dumps({"ok": True, "ver": 1}).encode()
        if path == "/right":
            return 200, ct, json.dumps({"ok": True, "ver": 2}).encode()
        return 200, ct, json.dumps({"method": method, "path": path, "authPresent": "authorization" in headers}).encode()

    with LocalHttpMock(handler) as http:
        # 1. Default allow_private_networks=false blocks loopback
        def check_ssrf_and_offline() -> str:
            with ctx.open_mcp(config_overrides={"allow_private_networks": False}) as client:
                init = client.initialize()
                assert init["serverInfo"]["name"] == "zhuye-api-client", init
                client.call_text("api_request", {"url": f"{http.url}/blocked"}, expect_error=True)
                assert not http.requests, "SSRF guard leaked request to 127.0.0.1!"

                spec = client.call_json("api_openapi_inspect", {"source": str(openapi_file), "tag": "items"})
                assert spec["title"] == "E2E API" and spec["matchedOperations"] == 1, spec

                saved = client.call_json("api_env_manage", {"action": "set", "env_name": "dev", "vars": {"BASE": "https://x.io"}})
                assert saved["savedKeys"] == 1, saved
                got = client.call_json("api_env_manage", {"action": "get", "env_name": "dev"})
                assert got["vars"]["BASE"] == "https://x.io", got
                client.call_json("api_env_manage", {"action": "delete", "env_name": "dev"})
            return "default SSRF block + offline OpenAPI inspect + env CRUD"

        ctx.checks.run("ssrf_openapi_and_env", check_ssrf_and_offline)

        # 2. allow_private_networks=true REST + redaction + diff + ephemeral webhook capture
        def check_loopback_and_webhook() -> str:
            with ctx.open_mcp(
                config_overrides={"allow_private_networks": True, "redact_auth_headers": True},
                secrets=(tok,),
            ) as client:
                client.initialize()
                resp = client.call_json(
                    "api_request",
                    {
                        "url": f"{http.url}/echo",
                        "method": "POST",
                        "headers": {"Authorization": f"Bearer {tok}"},
                        "body_json": {"hello": "world"},
                    },
                )
                assert resp["status"] == 200 and resp["bodyJson"]["authPresent"] is True, resp
                assert tok not in json.dumps(resp), "auth token leaked in response"

                cmp_res = client.call_json(
                    "api_batch_compare",
                    {"left_url": f"{http.url}/left", "right_url": f"{http.url}/right"},
                )
                assert cmp_res["statusMatch"] is True and cmp_res["diffCount"] >= 1, cmp_res

                hook = client.call_json("api_webhook_listen", {"port": 0})
                lid = hook["listenerId"]
                req = urllib.request.Request(f"{hook['url']}/cb", data=b'{"event":"ping"}', headers={"Content-Type": "application/json"}, method="POST")
                with urllib.request.urlopen(req, timeout=3) as r:
                    assert 200 <= r.status < 300
                insp = client.call_json("api_webhook_inspect", {"listener_id": lid})
                assert insp["count"] >= 1 and insp["events"][0]["path"] == "/cb", insp
                client.call_json("api_webhook_stop", {"listener_id": lid})
                client.assert_unknown_method_rejected()
            return "POST + auth redaction + batch_compare diff + ephemeral webhook capture"

        ctx.checks.run("loopback_rest_diff_and_webhook", check_loopback_and_webhook)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("api-client", run_e2e, tier="loopback"))
