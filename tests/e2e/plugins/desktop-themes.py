#!/usr/bin/env python3
"""Standalone E2E verification for `desktop-themes` (Tier 0 declarative themes)."""

from __future__ import annotations

from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tests" / "e2e"))
sys.path.insert(0, str(ROOT / "scripts"))

from desktop_manifest import validate_desktop_manifest, validate_theme_file  # noqa: E402
from harness import E2EContext, run_plugin_e2e_main  # noqa: E402


def _srgb_luminance(hex_color: str) -> float:
    h = hex_color.lstrip("#")
    if len(h) == 3:
        h = "".join(c * 2 for c in h)
    r, g, b = (int(h[i : i + 2], 16) / 255.0 for i in (0, 2, 4))

    def _chan(c: float) -> float:
        return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4

    return 0.2126 * _chan(r) + 0.7152 * _chan(g) + 0.0722 * _chan(b)


def _contrast_ratio(c1: str, c2: str) -> float:
    l1, l2 = _srgb_luminance(c1), _srgb_luminance(c2)
    hi, lo = max(l1, l2), min(l1, l2)
    return (hi + 0.05) / (lo + 0.05)


def run_e2e(ctx: E2EContext) -> None:
    pdir = ctx.plugin_dir

    def check_manifest() -> str:
        assert ctx.manifest["name"] == "desktop-themes", f"unexpected name {ctx.manifest['name']}"
        parsed = validate_desktop_manifest(pdir, require_wasm=False, forbid_wasm=True)
        perms = [p["kind"] for p in parsed.get("permissions", [])]
        assert perms == ["theme_apply"], f"expected minimal theme_apply perm, got {perms}"
        themes = parsed.get("contributes", {}).get("themes", [])
        assert len(themes) >= 6, f"expected >= 6 themes, got {len(themes)}"
        return f"api_version={parsed['api_version']}, themes={len(themes)}, perms={perms}"

    ctx.checks.run("desktop_manifest_valid", check_manifest)

    def check_palettes_and_contrast() -> str:
        parsed = validate_desktop_manifest(pdir, require_wasm=False, forbid_wasm=True)
        summary = []
        has_dark = False
        has_light = False
        for entry in parsed["contributes"]["themes"]:
            data = validate_theme_file(pdir / entry["path"])
            appearance = data["appearance"]
            assert appearance == entry["appearance"], f"{entry['id']} appearance mismatch"
            if appearance == "dark":
                has_dark = True
            else:
                has_light = True
            colors = data["colors"]
            for required_slot in ("bg", "surface", "line", "fg", "accent", "ok", "warn", "danger"):
                assert required_slot in colors, f"{entry['id']} missing {required_slot}"
            ratio = _contrast_ratio(colors["bg"], colors["fg"])
            assert ratio >= 4.5, f"{entry['id']} bg/fg contrast too low: {ratio:.2f}"
            summary.append(f"{entry['id']}={ratio:.1f}:1")
        assert has_dark and has_light, "expected both dark and light themes"
        return ", ".join(summary)

    ctx.checks.run("theme_palettes_wcag_aa", check_palettes_and_contrast)

    def check_no_executables() -> str:
        assert not (pdir / "plugin.wasm").exists(), "Tier 0 theme pack must not ship plugin.wasm"
        assert not (pdir / "bin").exists(), "Tier 0 theme pack must not ship native binaries"
        return "pure declarative assets confirmed"

    ctx.checks.run("no_executable_payload", check_no_executables)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("desktop-themes", run_e2e, tier="desktop-static"))
