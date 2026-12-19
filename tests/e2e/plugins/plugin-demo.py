#!/usr/bin/env python3
"""Standalone E2E test for `plugin-demo` (example / cross-platform WASM + Python MCP)."""

from __future__ import annotations

from pathlib import Path
import shutil
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from harness import E2EContext, HookRunner, ManifestLoader, run_plugin_e2e_main  # noqa: E402


def _is_wasm_component(path: Path) -> tuple[bool, str]:
    if not path.is_file():
        return False, f"missing {path}"
    data = path.read_bytes()
    if len(data) < 8:
        return False, f"too short ({len(data)} bytes)"
    magic = data[:4]
    ver = data[4:8]
    if magic != b"\x00asm":
        return False, f"bad magic {magic!r}"
    # WASM Component Model layer uses 0x0d 0x00 0x01 0x00 (core module uses 0x01 0x00 0x00 0x00).
    if ver != b"\x0d\x00\x01\x00":
        return False, f"unexpected wasm header version {ver.hex()}"
    return True, f"{len(data)} bytes, valid component header"


def run_e2e(ctx: E2EContext) -> None:
    pdir = ctx.plugin_dir

    # 1. Manifest capability directories & references
    def check_caps() -> str:
        for key in ("commands", "agents", "skills", "hooks", "mcp_servers"):
            rel = ctx.manifest.get(key)
            assert rel, f"missing manifest key {key}"
            assert (pdir / str(rel)).exists(), f"missing declared {key} path: {rel}"
        assert ctx.manifest["name"] == "demo", f"unexpected name {ctx.manifest['name']}"
        wasm_tools = ctx.manifest.get("wasm_tools") or []
        assert len(wasm_tools) >= 1, "expected at least one [[wasm_tools]] entry"
        return "commands/agents/skills/hooks/mcp_servers/wasm_tools present"

    ctx.checks.run("manifest_capabilities", check_caps)

    # 2. Python echo MCP server full stdio lifecycle
    def check_mcp() -> str:
        with ctx.open_mcp() as client:
            init = client.initialize()
            assert init["serverInfo"]["name"] == "demo-echo", init
            tools = client.list_tools()
            names = [t["name"] for t in tools]
            assert "echo" in names, f"missing echo tool: {names}"
            out = client.call_text("echo", {"text": "zhuye-e2e-roundtrip"})
            assert out == "[plugin-demo echo] zhuye-e2e-roundtrip", f"unexpected echo output: {out!r}"
            client.assert_unknown_method_rejected()
        return f"tools={names}, echo roundtrip + unknown method + clean EOF"

    ctx.checks.run("mcp_echo_roundtrip", check_mcp)

    # 3. Command hook execution via HookRunner
    def check_command_hook() -> str:
        hr = ctx.hook_runner()
        payload = HookRunner.post_tool_event("echo", {"text": "hi"}, "ok", ctx.sandbox.workspace)
        results = hr.run_event("PostToolUse", payload, match_text="echo")
        assert len(results) >= 1, "expected PostToolUse command hook to run"
        r = results[0]
        assert r.returncode == 0, f"hook exit={r.returncode} stderr={r.stderr}"
        assert "[plugin-demo] PostToolUse hook" in r.stderr, f"missing hook stderr marker: {r.stderr!r}"
        return f"rc=0, stderr={r.stderr.strip()}"

    ctx.checks.run("hook_post_tool_use_command", check_command_hook)

    # 4. WASM component artifacts check (+ optional wasmtime validation)
    def check_wasm() -> str:
        resolved_hooks = ManifestLoader.load_hooks(pdir, target=ctx.target)
        wasm_hook_paths = [
            Path(h["resolved_wasm"])
            for entries in resolved_hooks.values()
            for e in entries
            for h in e["hooks"]
            if h.get("type") == "wasm"
        ]
        assert wasm_hook_paths, "expected wasm hook entry in hooks.json"
        details = []
        for wt in ctx.manifest.get("wasm_tools", []):
            ok, msg = _is_wasm_component(pdir / str(wt["path"]))
            assert ok, f"{wt['path']}: {msg}"
            details.append(f"{wt['name']} ({msg})")
        for hp in wasm_hook_paths:
            ok, msg = _is_wasm_component(hp)
            assert ok, f"{hp.name}: {msg}"
            details.append(f"{hp.name} ({msg})")
        wasmtime = shutil.which("wasmtime")
        if wasmtime:
            for wp in [pdir / str(ctx.manifest["wasm_tools"][0]["path"]), wasm_hook_paths[0]]:
                proc = subprocess.run([wasmtime, "explore", "--help"], capture_output=True, text=True, timeout=5)
                if proc.returncode == 0:
                    details.append(f"wasmtime available for {wp.name}")
                    break
        return "; ".join(details)

    ctx.checks.run("wasm_components_valid", check_wasm)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("plugin-demo", run_e2e, tier="wasm"))
