#!/usr/bin/env python3
"""Standalone E2E verification for `focus-companion` (Tier 1 Desktop WASM)."""

from __future__ import annotations

from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tests" / "e2e"))
sys.path.insert(0, str(ROOT / "scripts"))

from desktop_manifest import validate_desktop_manifest, validate_wasm_component  # noqa: E402
from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def run_e2e(ctx: E2EContext) -> None:
    pdir = ctx.plugin_dir

    def check_manifest() -> str:
        assert ctx.manifest["name"] == "focus-companion", f"unexpected name {ctx.manifest['name']}"
        parsed = validate_desktop_manifest(pdir, require_wasm=True, check_wasm_file=True)
        perms = {p["kind"] for p in parsed.get("permissions", [])}
        assert perms == {"ui_contribute", "storage_kv", "notifications"}, f"unexpected perms: {perms}"
        views = [v["id"] for v in parsed["contributes"]["views"]]
        assert "focus-dock" in views and "focus-sidebar" in views, views
        cmds = [c["id"] for c in parsed["contributes"]["commands"]]
        assert {"open-focus", "start-focus-25", "start-break-5", "complete-session", "reset-timer"}.issubset(set(cmds)), cmds
        return f"views={views}, cmds={cmds}, perms={sorted(perms)}"

    ctx.checks.run("desktop_manifest_valid", check_manifest)

    def check_wasm_component() -> str:
        parsed = validate_desktop_manifest(pdir, require_wasm=True, check_wasm_file=True)
        wpath = pdir / parsed["wasm"]["entry"]
        size = validate_wasm_component(wpath, label="plugin.wasm")
        assert 1024 <= size <= 4 * 1024 * 1024, f"unexpected wasm size {size}"
        raw = wpath.read_bytes()
        for iface in (b"zhuye:desktop/lifecycle@0.1.0", b"zhuye:desktop/views@0.1.0", b"zhuye:desktop/commands@0.1.0"):
            assert iface in raw, f"wasm component missing expected WIT export marker: {iface!r}"
        return f"{wpath.name} ({size} bytes), component header + WIT exports verified"

    ctx.checks.run("wasm_component_exports", check_wasm_component)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("focus-companion", run_e2e, tier="wasm"))
