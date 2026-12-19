#!/usr/bin/env python3
"""Standalone E2E test for `shell` (interactive pool, concurrency, EOF cleanup)."""

from __future__ import annotations

import os
from pathlib import Path
import re
import sys
import time

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def _extract_session_id(text: str) -> str:
    m = re.search(r"\b(sh-[0-9a-f]{8})\b", text)
    assert m, f"missing session_id in: {text!r}"
    return m.group(1)


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace

    # 1. Interactive stdin/stdout/wait + error checks
    def check_interactive_session() -> str:
        with ctx.open_mcp() as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-shell", init
            tools = {t["name"] for t in client.list_tools()}
            assert {"shell_run", "shell_read", "shell_write", "shell_close_stdin", "shell_kill", "shell_list", "shell_wait"} <= tools

            cmd = "cat" if os.name != "nt" else "findstr /r .*"
            started = client.call_text("shell_run", {"command": cmd, "cwd": str(ws)})
            sid = _extract_session_id(started)
            assert sid in client.call_text("shell_list", {})

            assert client.call_text("shell_write", {"session_id": sid, "input": "hello-shell-e2e\n"}) == "written"
            client.call_text("shell_close_stdin", {"session_id": sid})
            waited = client.call_text("shell_wait", {"session_id": sid, "timeout_ms": 5000})
            assert "hello-shell-e2e" in waited and "exited: 0" in waited, waited

            # Unknown session returns isError
            client.call_text("shell_read", {"session_id": "sh-deadbeef"}, expect_error=True)
            client.assert_unknown_method_rejected()
        return "run/list/write/close_stdin/wait/unknown error verified"

    ctx.checks.run("interactive_session_roundtrip", check_interactive_session)

    # 2. Concurrency: shell_wait must not block shell_list / shell_kill, and EOF cleans child
    def check_concurrency_and_eof_cleanup() -> str:
        if os.name == "nt":
            ctx.checks.info("unix_orphan_note", "using ping delay on Windows")
            return "skipped unix sleep marker on Windows"
        marker = ws / "orphaned-marker"
        with ctx.open_mcp() as client:
            client.initialize()
            s1 = _extract_session_id(client.call_text("shell_run", {"command": "sleep 20", "cwd": str(ws)}))
            t0 = time.monotonic()
            # Issue wait, list, kill without waiting for wait response first
            wait_id = client.next_id
            client.next_id += 1
            client.send_raw({
                "jsonrpc": "2.0",
                "id": wait_id,
                "method": "tools/call",
                "params": {"name": "shell_wait", "arguments": {"session_id": s1, "timeout_ms": 4000}},
            })
            list_id = client.next_id
            client.next_id += 1
            client.send_raw({
                "jsonrpc": "2.0",
                "id": list_id,
                "method": "tools/call",
                "params": {"name": "shell_list", "arguments": {}},
            })
            kill_id = client.next_id
            client.next_id += 1
            client.send_raw({
                "jsonrpc": "2.0",
                "id": kill_id,
                "method": "tools/call",
                "params": {"name": "shell_kill", "arguments": {"session_id": s1}},
            })
            got = {}
            for _ in range(3):
                msg = client.recv_jsonrpc(timeout=5.0)
                got[msg["id"]] = msg
            elapsed = time.monotonic() - t0
            assert elapsed < 2.0, f"shell_wait blocked concurrent kill/list ({elapsed:.2f}s)"
            wait_txt = client.extract_text(got[wait_id]["result"])
            assert "timed out" not in wait_txt, wait_txt

            # Start child that touches marker after 1s, then close MCP server immediately
            client.call_text("shell_run", {"command": f"sleep 1; touch '{marker}'", "cwd": str(ws)})
        time.sleep(1.3)
        assert not marker.exists(), "shell server leaked surviving child process after stdin EOF"
        return f"concurrent wait/list/kill finished in {elapsed:.2f}s; EOF cleaned child"

    ctx.checks.run("concurrency_and_eof_cleanup", check_concurrency_and_eof_cleanup)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("shell", run_e2e, tier="offline"))
