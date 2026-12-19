#!/usr/bin/env python3
"""Standalone E2E test for `security-guard` (secret/SAST/deps/JWT + `zhuye-sec-hook`)."""

from __future__ import annotations

import base64
import hashlib
import hmac
import json
from pathlib import Path
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, HookRunner, run_plugin_e2e_main  # noqa: E402


def _b64u(raw: bytes) -> str:
    return base64.urlsafe_b64encode(raw).rstrip(b"=").decode("ascii")


def run_e2e(ctx: E2EContext) -> None:
    ws = ctx.sandbox.workspace
    fake_secret = "AKIA" + "ZHUYE0E2E1TEST23"
    (ws / "src").mkdir(parents=True, exist_ok=True)
    (ws / "src" / "app.py").write_text(f'AWS_KEY = "{fake_secret}"\neval(user_input)\n', encoding="utf-8")
    (ws / "ignored_dir").mkdir(parents=True, exist_ok=True)
    (ws / "ignored_dir" / "skip.py").write_text(f'AWS_KEY = "{fake_secret}"\n', encoding="utf-8")
    (ws / "Cargo.lock").write_text(
        'version = 3\n\n[[package]]\nname = "serde"\nversion = "1.0.200"\n'
        'source = "registry+https://github.com/rust-lang/crates.io-index"\n',
        encoding="utf-8",
    )

    header = _b64u(json.dumps({"alg": "HS256", "typ": "JWT"}).encode())
    payload = _b64u(json.dumps({"sub": "e2e-user"}).encode())
    sig = _b64u(hmac.new(b"test-key", f"{header}.{payload}".encode(), hashlib.sha256).digest())
    jwt = f"{header}.{payload}.{sig}"

    def check_mcp_scanners() -> str:
        with ctx.open_mcp(
            config_overrides={"enable_online_osv": False, "ignore_paths_csv": "ignored_dir,target"},
            secrets=(fake_secret,),
        ) as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "zhuye-security-guard", init

            sec = client.call_json("sec_scan_secrets", {"path": str(ws)})
            assert sec["findingCount"] >= 1, sec
            assert fake_secret not in str(sec), "secret must be masked in scan output"
            assert not any("ignored_dir" in str(f) for f in sec["findings"]), sec

            sast = client.call_json("sec_scan_sast", {"path": str(ws / "src")})
            assert sast["scannedFiles"] >= 1, sast

            deps = client.call_json("sec_audit_dependencies", {"path": str(ws), "online_osv": False})
            assert deps["totalDependencies"] >= 1, deps

            dec = client.call_json("sec_inspect_crypto", {"action": "jwt_decode", "input": jwt})
            assert dec["payload"]["sub"] == "e2e-user", dec

            mac = client.call_json("sec_inspect_crypto", {"action": "hmac_sha256", "input": "hello", "secret": "k"})
            assert len(mac["hmacSha256"]) == 64, mac
            client.assert_unknown_method_rejected()
        return "secrets masked + ignore_paths + SAST + offline Cargo.lock + JWT/HMAC"

    ctx.checks.run("mcp_security_scanners", check_mcp_scanners)

    def check_sec_hook() -> str:
        hr_block = ctx.hook_runner(config_overrides={"secret_guard_mode": "block"})
        r_deny = hr_block.run_event(
            "PreToolUse",
            HookRunner.pre_tool_event("write", {"path": str(ws / "leak.py"), "content": f'k = "{fake_secret}"\n'}, ws),
            match_text="write",
        )[0]
        assert r_deny.returncode == 0 and r_deny.decision_json.get("decision") == "deny", r_deny

        r_ok = hr_block.run_event(
            "PreToolUse",
            HookRunner.pre_tool_event("write", {"path": str(ws / "clean.py"), "content": "print('hello')\n"}, ws),
            match_text="write",
        )[0]
        assert r_ok.returncode == 0 and r_ok.decision_json == {"decision": "allow"}, r_ok

        hr_warn = ctx.hook_runner(config_overrides={"secret_guard_mode": "warn"})
        r_warn = hr_warn.run_event(
            "PreToolUse",
            HookRunner.pre_tool_event("edit", {"path": str(ws / "leak.py"), "new_string": f'k = "{fake_secret}"\n'}, ws),
            match_text="edit",
        )[0]
        assert r_warn.returncode == 0 and r_warn.decision_json.get("decision") == "inject", r_warn
        return "block denies secret write, allows clean write, warn injects on edit"

    ctx.checks.run("pre_tool_use_sec_hook", check_sec_hook)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("security-guard", run_e2e, tier="offline"))
