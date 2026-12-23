#!/usr/bin/env python3
"""Standalone E2E test for `remote-connect` (Desktop-only Sidecar: --mcp, askpass, --connect IPC)."""

from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
import sys
import threading
import urllib.error
import urllib.request

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import (  # noqa: E402
    E2EContext,
    ManifestLoader,
    RemoteIpcHostMock,
    kill_process_tree,
    run_plugin_e2e_main,
)


def _sidecar_bin(ctx: E2EContext) -> str:
    servers = ManifestLoader.load_mcp_servers(ctx.plugin_dir, target=ctx.target)
    return next(iter(servers.values()))["command"]


def run_e2e(ctx: E2EContext) -> None:
    bin_path = _sidecar_bin(ctx)
    ts_stub = ctx.sandbox.write_stub(
        "tailscale",
        (
            "import json, sys\n"
            "args = sys.argv[1:]\n"
            "if 'status' in args:\n"
            "    print(json.dumps({'BackendState':'Running','Self':{'HostName':'e2e-self','DNSName':'e2e-self.ts.net.','TailscaleIPs':['100.64.0.10'],'UserID':1001},'User':{'1001':{'LoginName':'e2e@example.com'}},'Peer':{}}))\n"
            "elif 'whois' in args:\n"
            "    print(json.dumps({'Node':{'ID':1,'Name':'e2e-peer'},'UserProfile':{'ID':1001,'LoginName':'e2e@example.com'}}))\n"
            "else:\n"
            "    print('{}')\n"
        ),
        python_script=True,
    )

    # 1. --mcp stdio roundtrip with stubbed tailscale CLI
    def check_mcp_mode() -> str:
        with ctx.open_mcp(extra_env={"ZHUYE_TAILSCALE_BIN": str(ts_stub)}) as client:
            init = client.initialize(protocol_version="2024-11-05")
            assert init["serverInfo"]["name"] == "remote-connect", init
            tools = {t["name"] for t in client.list_tools()}
            assert {"tailscale_status", "tailscale_probe_peer", "remote_list_ssh_hosts"} <= tools
            st = client.call_json("tailscale_status", {})
            assert isinstance(st, dict), st
            hosts = client.call_json("remote_list_ssh_hosts", {})
            assert isinstance(hosts, list), hosts
        return f"tools={sorted(tools)}, tailscale_status & remote_list_ssh_hosts ok"

    ctx.checks.run("mcp_stdio_mode", check_mcp_mode)

    # 2. SSH_ASKPASS self-callback short-circuit
    def check_askpass() -> str:
        tricky = "p@&|<>\"^%!$ 'quoted'#end"
        env_ok = ctx.sandbox.base_env(
            extra={"ZHUYE_ASKPASS_SELF": "1", "ZHUYE_SSH_ASKPASS_SECRET": f"{tricky}\r\n"}
        )
        ok = subprocess.run([bin_path], env=env_ok, capture_output=True, text=True, timeout=5)
        assert ok.returncode == 0, ok.stderr
        assert ok.stdout.rstrip("\r\n") == tricky, f"corrupted askpass output: {ok.stdout!r}"

        env_miss = ctx.sandbox.base_env(extra={"ZHUYE_ASKPASS_SELF": "1"})
        env_miss.pop("ZHUYE_SSH_ASKPASS_SECRET", None)
        miss = subprocess.run([bin_path], env=env_miss, capture_output=True, text=True, timeout=5)
        assert miss.returncode != 0, "missing askpass secret must exit non-zero"
        return "special chars verbatim + missing secret exits non-zero"

    ctx.checks.run("ssh_askpass_self_callback", check_askpass)

    # 3. --connect <host:port> length-prefixed IPC handshake + HTTP /status auth 401/200
    def check_ipc_sidecar_and_status_server() -> str:
        ipc_token = "sidecar-e2e-ipc-token-123456"
        http_token = "status-e2e-http-token-654321"
        with RemoteIpcHostMock(timeout=10.0) as ipc:
            env = ctx.sandbox.base_env(
                extra={
                    "ZHUYE_SIDECAR_TOKEN": ipc_token,
                    "ZHUYE_TAILSCALE_BIN": str(ts_stub),
                }
            )
            proc = subprocess.Popen(
                [bin_path, "--connect", ipc.addr],
                env=env,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                start_new_session=(os.name != "nt"),
            )
            try:
                ipc.accept(timeout=8.0)
                auth_msg = ipc.recv(timeout=8.0)
                assert auth_msg.get("kind") == "client_auth" and auth_msg.get("token") == ipc_token, (
                    f"expected client_auth with token, got {auth_msg}"
                )
                ipc.send(
                    {
                        "kind": "hello",
                        "token": ipc_token,
                        "protocol_version": 2,
                        "submodule_version": "0.1.0-e2e",
                        "zhuye_home": str(ctx.sandbox.zhuye_home),
                        "is_isolated": True,
                        "config": {
                            "host": "",
                            "port": 0,
                            "auth_token": http_token,
                            "auto_connect": False,
                            "share_workspaces": True,
                            "auto_start_daemon": False,
                            "enable_mobile_web": True,
                            "trust_mode": "token-only",
                            "allow_remote_write": False,
                            "local_cli_pin_submodule": True,
                            "manual_peers": "",
                        },
                        "download_accel": {"mode": "gh_proxy"},
                    }
                )
                def recv_skip_push(expected_kind: str, timeout: float = 8.0) -> dict:
                    import time as _time

                    deadline = _time.monotonic() + timeout
                    while _time.monotonic() < deadline:
                        msg = ipc.recv(timeout=max(0.1, deadline - _time.monotonic()))
                        if msg.get("kind") == "push":
                            continue
                        assert msg.get("kind") == expected_kind, f"expected {expected_kind}, got {msg}"
                        return msg
                    raise AssertionError(f"timed out waiting for {expected_kind}")

                ready = recv_skip_push("ready", timeout=8.0)
                assert ready.get("protocol_version") == 2, ready

                # Start HTTP status server on ephemeral port 0
                ipc.send(
                    {
                        "kind": "request",
                        "req_id": 1,
                        "req": {"op": "status_server_start", "port": 0},
                    }
                )
                start_resp = recv_skip_push("response", timeout=8.0)
                assert start_resp.get("req_id") == 1, start_resp
                start_ok = (start_resp.get("result") or {}).get("Ok")
                assert isinstance(start_ok, dict), f"status_server_start failed: {start_resp}"
                status_port = start_ok.get("payload")
                assert isinstance(status_port, int) and status_port > 0, start_resp

                # Query server state to confirm bound port
                ipc.send({"kind": "request", "req_id": 2, "req": {"op": "status_server_state"}})
                st_resp = recv_skip_push("response", timeout=8.0)
                st_ok = (st_resp.get("result") or {}).get("Ok") or {}
                assert st_ok.get("payload") == status_port, st_resp

                # Probe HTTP /status without token -> expect 401
                base = f"http://127.0.0.1:{status_port}/status"
                try:
                    urllib.request.urlopen(base, timeout=3)
                    raise AssertionError("unauthenticated /status should return 401")
                except urllib.error.HTTPError as e:
                    assert e.code == 401, f"expected 401, got {e.code}"

                # Probe HTTP /status with valid Bearer token while servicing HostReverseReq::GetHostStatus
                result_box: dict = {}

                def do_get() -> None:
                    req = urllib.request.Request(base, headers={"Authorization": f"Bearer {http_token}"})
                    with urllib.request.urlopen(req, timeout=5) as r:
                        result_box["code"] = r.status
                        result_box["body"] = json.loads(r.read().decode("utf-8"))

                t = threading.Thread(target=do_get, daemon=True)
                t.start()
                rev = recv_skip_push("reverse_request", timeout=5.0)
                ipc.send(
                    {
                        "kind": "reverse_response",
                        "rev_id": rev["rev_id"],
                        "result": {
                            "Ok": {
                                "res": "json",
                                "payload": {
                                    "ready": True,
                                    "model": "e2e-model",
                                    "workspace": str(ctx.sandbox.workspace),
                                    "active_agent": "default",
                                    "session_id": "sess-e2e",
                                },
                            }
                        },
                    }
                )
                t.join(timeout=5.0)
                assert result_box.get("code") == 200, result_box
                assert result_box["body"]["status"] == "ok", result_box["body"]
                assert result_box["body"]["mobile_web_enabled"] is True, result_box["body"]

                # Probe mobile web shell HTML security headers (no inline <script>/<style>) & all split assets
                mob_root = f"http://127.0.0.1:{status_port}/mobile"
                with urllib.request.urlopen(mob_root, timeout=5) as r:
                    html = r.read().decode("utf-8")
                    assert r.status == 200
                    assert "default-src 'self'" in (r.headers.get("Content-Security-Policy") or "")
                    assert r.headers.get("X-Content-Type-Options") == "nosniff"
                    assert "<script>" not in html and "<style>" not in html
                    assert "/mobile/style.css" not in html

                for asset_path, want_ct in [
                    ("/mobile/tokens.css", "text/css"),
                    ("/mobile/layout.css", "text/css"),
                    ("/mobile/markdown.css", "text/css"),
                    ("/mobile/views.css", "text/css"),
                    ("/mobile/app.js", "application/javascript"),
                    ("/mobile/app_workspace.js", "application/javascript"),
                    ("/mobile/chat_items.js", "application/javascript"),
                    ("/mobile/highlight.js", "application/javascript"),
                    ("/mobile/icons.js", "application/javascript"),
                    ("/mobile/markdown.js", "application/javascript"),
                    ("/mobile/modals.js", "application/javascript"),
                    ("/mobile/terminal.js", "application/javascript"),
                ]:
                    with urllib.request.urlopen(f"http://127.0.0.1:{status_port}{asset_path}", timeout=3) as r:
                        assert r.status == 200, (asset_path, r.status)
                        assert want_ct in (r.headers.get("Content-Type") or ""), (asset_path, r.headers.get("Content-Type"))

                # Unauthenticated /mobile/api/live-sessions -> 401
                try:
                    urllib.request.urlopen(f"http://127.0.0.1:{status_port}/mobile/api/live-sessions", timeout=3)
                    raise AssertionError("unauthenticated /mobile/api/live-sessions should return 401")
                except urllib.error.HTTPError as e:
                    assert e.code == 401, f"expected 401, got {e.code}"

                # Cross-origin POST /mobile/api/auth -> 403 CSRF block
                bad_auth = urllib.request.Request(
                    f"http://127.0.0.1:{status_port}/mobile/api/auth",
                    data=json.dumps({"token": http_token}).encode("utf-8"),
                    headers={"Content-Type": "application/json", "Origin": "https://evil.example"},
                    method="POST",
                )
                try:
                    urllib.request.urlopen(bad_auth, timeout=3)
                    raise AssertionError("cross-origin /mobile/api/auth must return 403")
                except urllib.error.HTTPError as e:
                    assert e.code == 403, f"expected 403, got {e.code}"

                # Same-origin token exchange -> Set-Cookie HttpOnly; SameSite=Strict
                ok_auth = urllib.request.Request(
                    f"http://127.0.0.1:{status_port}/mobile/api/auth",
                    data=json.dumps({"token": http_token}).encode("utf-8"),
                    headers={
                        "Content-Type": "application/json",
                        "Origin": f"http://127.0.0.1:{status_port}",
                    },
                    method="POST",
                )
                with urllib.request.urlopen(ok_auth, timeout=5) as r:
                    set_cookie = r.headers.get("Set-Cookie") or ""
                    assert "zhuye_mobile_auth=" in set_cookie and "HttpOnly" in set_cookie and "SameSite=Strict" in set_cookie
                cookie_pair = set_cookie.split(";", 1)[0]

                # Authenticated /mobile/api/live-sessions via cookie + reverse RPC
                live_box: dict = {}

                def do_live() -> None:
                    req = urllib.request.Request(
                        f"http://127.0.0.1:{status_port}/mobile/api/live-sessions",
                        headers={"Cookie": cookie_pair},
                    )
                    with urllib.request.urlopen(req, timeout=5) as r:
                        live_box["code"] = r.status
                        live_box["body"] = json.loads(r.read().decode("utf-8"))

                tl = threading.Thread(target=do_live, daemon=True)
                tl.start()
                rev_live = recv_skip_push("reverse_request", timeout=5.0)
                assert rev_live["req"]["op"] == "list_live_sessions", rev_live
                ipc.send(
                    {
                        "kind": "reverse_response",
                        "rev_id": rev_live["rev_id"],
                        "result": {
                            "Ok": {
                                "res": "live_sessions",
                                "payload": [
                                    {
                                        "sessionId": "sess-live-e2e",
                                        "title": "E2E Live",
                                        "workspace": str(ctx.sandbox.workspace),
                                        "model": "e2e-model",
                                        "slot": "foreground",
                                        "running": True,
                                        "pendingCount": 0,
                                        "readonly": False,
                                    }
                                ],
                            }
                        },
                    }
                )
                tl.join(timeout=5.0)
                assert live_box.get("code") == 200, live_box
                assert live_box["body"][0]["sessionId"] == "sess-live-e2e", live_box

                # QR SVG endpoint works with cookie
                qr_req = urllib.request.Request(
                    f"http://127.0.0.1:{status_port}/mobile/api/qr.svg?url=http%3A%2F%2F100.64.0.10%3A4732%2Fmobile",
                    headers={"Cookie": cookie_pair},
                )
                with urllib.request.urlopen(qr_req, timeout=5) as r:
                    svg = r.read().decode("utf-8")
                    assert r.status == 200 and "image/svg+xml" in (r.headers.get("Content-Type") or "") and "<svg " in svg

                # Hot-disable enable_mobile_web -> /mobile returns 404 while /status remains 200
                ipc.send(
                    {
                        "kind": "update_config",
                        "config": {
                            "host": "",
                            "port": status_port,
                            "auth_token": http_token,
                            "auto_connect": True,
                            "share_workspaces": True,
                            "auto_start_daemon": True,
                            "enable_mobile_web": False,
                            "trust_mode": "token-only",
                            "allow_remote_write": False,
                            "local_cli_pin_submodule": True,
                            "manual_peers": "",
                        },
                        "download_accel": {"mode": "gh_proxy"},
                    }
                )
                import time as _time

                disabled_ok = False
                for _ in range(30):
                    try:
                        urllib.request.urlopen(mob_root, timeout=2)
                    except urllib.error.HTTPError as e:
                        if e.code == 404:
                            disabled_ok = True
                            break
                    _time.sleep(0.1)
                assert disabled_ok, "expected /mobile to return 404 after enable_mobile_web=false"

                ipc.send({"kind": "shutdown"})
                rc = proc.wait(timeout=5.0)
                assert rc == 0, f"sidecar shutdown rc={rc}"
                return f"IPC v2 + status port={status_port} + mobile PWA/CSP/Cookie/CSRF/QR/toggle ok"
            finally:
                if proc.poll() is None:
                    kill_process_tree(proc)

    ctx.checks.run("ipc_connect_and_status_auth", check_ipc_sidecar_and_status_server)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("remote-connect", run_e2e, tier="loopback"))
