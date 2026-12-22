#!/usr/bin/env python3
"""Standalone E2E verification for `desktop-locales` (Tier 0 community locale packs)."""

from __future__ import annotations

from pathlib import Path
import re
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "tests" / "e2e"))
sys.path.insert(0, str(ROOT / "scripts"))

from desktop_manifest import validate_desktop_manifest, validate_locale_file  # noqa: E402
from harness import E2EContext, run_plugin_e2e_main  # noqa: E402

_PLACEHOLDER_RE = re.compile(r"\{([a-zA-Z_][a-zA-Z0-9_]*)\}")


def run_e2e(ctx: E2EContext) -> None:
    pdir = ctx.plugin_dir

    def check_manifest() -> str:
        assert ctx.manifest["name"] == "desktop-locales", f"unexpected name {ctx.manifest['name']}"
        parsed = validate_desktop_manifest(pdir, require_wasm=False, forbid_wasm=True)
        perms = [p["kind"] for p in parsed.get("permissions", [])]
        assert perms == ["locale_overlay"], f"expected minimal locale_overlay perm, got {perms}"
        locales = parsed.get("contributes", {}).get("locales", [])
        codes = [l["code"] for l in locales]
        assert {"zh-TW", "ja", "ko"}.issubset(set(codes)), f"missing expected locales: {codes}"
        return f"api_version={parsed['api_version']}, locales={codes}"

    ctx.checks.run("desktop_manifest_valid", check_manifest)

    def check_locale_parity() -> str:
        parsed = validate_desktop_manifest(pdir, require_wasm=False, forbid_wasm=True)
        packs: dict[str, dict[str, str]] = {}
        for entry in parsed["contributes"]["locales"]:
            data = validate_locale_file(pdir / entry["path"])
            packs[entry["code"]] = data
            assert f"ext:desktop-locales:greeting" in data, f"{entry['code']} missing ext greeting key"
        ref_code, ref_map = next(iter(packs.items()))
        ref_keys = set(ref_map.keys())
        for code, mapping in packs.items():
            assert set(mapping.keys()) == ref_keys, (
                f"locale key drift between {ref_code} and {code}: "
                f"missing={sorted(ref_keys - set(mapping.keys()))[:5]}, "
                f"extra={sorted(set(mapping.keys()) - ref_keys)[:5]}"
            )
            for key in ref_keys:
                p_ref = sorted(_PLACEHOLDER_RE.findall(ref_map[key]))
                p_cur = sorted(_PLACEHOLDER_RE.findall(mapping[key]))
                assert p_ref == p_cur, f"placeholder mismatch in {code}:{key}: {p_ref} != {p_cur}"
        return f"{len(packs)} locales x {len(ref_keys)} keys, placeholders matched"

    ctx.checks.run("locale_key_and_placeholder_parity", check_locale_parity)

    def check_no_executables() -> str:
        assert not (pdir / "plugin.wasm").exists(), "Tier 0 locale pack must not ship plugin.wasm"
        assert not (pdir / "bin").exists(), "Tier 0 locale pack must not ship native binaries"
        return "pure declarative assets confirmed"

    ctx.checks.run("no_executable_payload", check_no_executables)


if __name__ == "__main__":
    raise SystemExit(run_plugin_e2e_main("desktop-locales", run_e2e, tier="desktop-static"))
