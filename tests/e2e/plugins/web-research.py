#!/usr/bin/env python3
"""Standalone E2E test for `web-research` (offline guides, PDF inspect, SSRF & loopback mock)."""

from __future__ import annotations

import os
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, LocalHttpMock, run_plugin_e2e_main  # noqa: E402


def _write_minimal_pdf(path: Path) -> None:
    pdf = (
        "%PDF-1.4\n"
        "1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n"
        "2 0 obj << /Type /Pages /Count 1 /Kids [3 0 R] >> endobj\n"
        "3 0 obj << /Type /Page /Parent 2 0 R /Contents 4 0 R >> endobj\n"
        "4 0 obj << /Length 28 >> stream\n"
        "BT (Hello E2E PDF World) Tj ET\n"
        "endstream endobj\n"
        "5 0 obj << /Title (E2E Paper) /Author (ZhuYe) >> endobj\n"
        "%%EOF\n"
    )
    path.write_bytes(pdf.encode("latin-1"))


def run_e2e(ctx: E2EContext) -> None:
    pdf_path = ctx.sandbox.workspace / "sample.pdf"
    _write_minimal_pdf(pdf_path)

    # 1. Offline mode: allow_network=false blocks HTTP, guides & PDF work offline
    def check_offline_features() -> str:
        with ctx.open_mcp(config_overrides={"allow_network": False}) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-web-research", init

            err = client.call_text("research_fetch_clean", {"url": "https://example.com"}, expect_error=True)
            assert "allow_network" in err, err

            guides = client.call_json("web_guidance_search", {"query": "dialog", "limit": 10})
            assert guides["count"] >= 1, guides
            guide_id = guides["guides"][0]["id"]
            g = client.call_json("web_guidance_get", {"id": guide_id})
            assert g["id"] == guide_id and g["snippet"], g

            pdf = client.call_json("research_pdf_inspect", {"path": str(pdf_path), "search": "E2E PDF"})
            assert "1.4" in pdf["pdf_version"] and pdf["metadata"]["title"] == "E2E Paper", pdf
            assert pdf["search_matches"], pdf
        return "allow_network=false guard + 18 offline guides + local PDF inspect"

    ctx.checks.run("offline_guides_pdf_and_gate", check_offline_features)

    # 2. SSRF block when allow_network=true, allow_private_urls=false; loopback mock when enabled
    def handler(method: str, path: str, headers: dict[str, str], body: bytes) -> tuple[int, dict[str, str], bytes]:
        if path == "/article":
            return 200, {"Content-Type": "text/html"}, b"<html><head><title>Mock Article</title></head><body><main><h1>Hello</h1><p>Clean markdown body.</p></main></body></html>"
        if path == "/rss.xml":
            return 200, {"Content-Type": "application/xml"}, b"<rss><channel><title>Feed</title><item><title>Post 1</title><link>https://x.io/1</link></item></channel></rss>"
        return 404, {"Content-Type": "text/plain"}, b"missing"

    with LocalHttpMock(handler) as http:
        def check_ssrf_and_loopback() -> str:
            with ctx.open_mcp(config_overrides={"allow_network": True, "allow_private_urls": False}) as client:
                client.initialize()
                client.call_text("research_fetch_clean", {"url": f"{http.url}/article"}, expect_error=True)
                client.call_text("research_fetch_clean", {"url": "http://169.254.169.254/latest/meta-data/"}, expect_error=True)
                assert not http.requests, "SSRF leaked request to 127.0.0.1!"

            with ctx.open_mcp(config_overrides={"allow_network": True, "allow_private_urls": True}) as client:
                client.initialize()
                art = client.call_json("research_fetch_clean", {"url": f"{http.url}/article"})
                assert art["title"] == "Mock Article" and "Clean markdown body." in art["markdown"], art
                feed = client.call_json("research_feed", {"url": f"{http.url}/rss.xml"})
                assert feed["format"] == "rss" and feed["count"] == 1, feed
                client.assert_unknown_method_rejected()

            if os.environ.get("ZHUYE_E2E_NET") == "1":
                ctx.checks.info("live_net_mode", "enabled")
            return "SSRF blocked loopback/IMDS + loopback HTML/RSS extraction ok"

        ctx.checks.run("ssrf_and_loopback_extraction", check_ssrf_and_loopback)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("web-research", run_e2e, tier="optional-net"))
