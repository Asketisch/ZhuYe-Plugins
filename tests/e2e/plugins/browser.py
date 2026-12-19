#!/usr/bin/env python3
"""Standalone E2E test for `browser` (CLI-only shim: degraded mode + bidirectional proxy mode)."""

from __future__ import annotations

from pathlib import Path
import socket
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    # 1. Degraded mode when no browser & no upstream binary exist
    def check_degraded_mode() -> str:
        with ctx.open_mcp(
            extra_env={
                "ZHUYE_BROWSER_EXECUTABLE": str(ctx.sandbox.root / "missing-chrome"),
                "ZHUYE_BROWSER_MCP_BIN": str(ctx.sandbox.root / "missing-upstream"),
            }
        ) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-browser", init
            tools = {t["name"] for t in client.list_tools()}
            assert "agent_browser_open" in tools and "agent_browser_snapshot" in tools, tools
            err = client.call_text("agent_browser_open", {"url": "https://example.com"}, expect_error=True)
            assert "[agent_browser_open]" in err, err
            client.assert_unknown_method_rejected()
        return "degraded mode answers initialize/tools/list/guidance error without panic"

    ctx.checks.run("browser_degraded_mode", check_degraded_mode)

    # 2. Proxy mode with fake local CDP listener + fake upstream MCP server
    def check_proxy_mode() -> str:
        profile_dir = ctx.sandbox.zhuye_home / "browser-profile"
        profile_dir.mkdir(parents=True, exist_ok=True)

        fake_cdp = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        fake_cdp.bind(("127.0.0.1", 0))
        fake_cdp.listen(4)
        cdp_port = fake_cdp.getsockname()[1]
        (profile_dir / "DevToolsActivePort").write_text(f"{cdp_port}\n/devtools/browser/e2e\n", encoding="utf-8")

        fake_upstream = ctx.sandbox.write_stub(
            "fake-agent-browser",
            (
                "import json, os, sys\n"
                "for line in sys.stdin:\n"
                "    m = json.loads(line)\n"
                "    if m.get('method', '').startswith('notifications/'): continue\n"
                "    mid = m.get('id')\n"
                "    meth = m.get('method')\n"
                "    if meth == 'initialize':\n"
                "        r = {'protocolVersion':'2025-06-18','serverInfo':{'name':'fake-upstream-browser','version':'0.1'}}\n"
                "    elif meth == 'tools/list':\n"
                "        r = {'tools':[{'name':'proxy_ping','inputSchema':{'type':'object'}}]}\n"
                "    elif meth == 'tools/call':\n"
                "        r = {'content':[{'type':'text','text':f\"cdp={os.environ.get('AGENT_BROWSER_CDP','')} args={sys.argv[1:]}\"}],'isError':False}\n"
                "    else:\n"
                "        r = {'isError': True, 'content': [{'type':'text','text':'unknown'}]}\n"
                "    print(json.dumps({'jsonrpc':'2.0','id':mid,'result':r}), flush=True)\n"
            ),
            python_script=True,
        )
        try:
            with ctx.open_mcp(
                extra_env={"ZHUYE_BROWSER_MCP_BIN": str(fake_upstream)}
            ) as client:
                init = client.initialize()
                assert init["serverInfo"]["name"] == "fake-upstream-browser", init
                tools = {t["name"] for t in client.list_tools()}
                assert "proxy_ping" in tools, tools
                echoed = client.call_text("proxy_ping", {})
                assert f"ws://127.0.0.1:{cdp_port}/devtools/browser/e2e" in echoed, echoed
                assert "['mcp']" in echoed, echoed
        finally:
            fake_cdp.close()
        return f"proxied initialize/tools/list/tools/call with AGENT_BROWSER_CDP on port {cdp_port}"

    ctx.checks.run("browser_proxy_mode", check_proxy_mode)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("browser", run_e2e, tier="degraded-shim"))
