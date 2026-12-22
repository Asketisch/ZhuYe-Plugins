#!/usr/bin/env python3
"""Resolve GitHub Actions build matrix and metadata for a single plugin release."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
RELEASABLE_KINDS = {"binary-release", "example", "desktop-tier0", "desktop-wasm"}

TARGET_RUNNER_MAP = {
    "aarch64-apple-darwin": {
        "os": "macos-15",
        "cross": False,
        "md_args": "--metal",
    },
    "x86_64-apple-darwin": {
        "os": "macos-15",
        "cross": True,
        "md_args": "--cpu-only",
    },
    "x86_64-unknown-linux-gnu": {
        "os": "ubuntu-22.04",
        "os_computer_use": "ubuntu-24.04",
        "cross": False,
        "md_args": "--cpu-only --static-stdcxx",
    },
    "aarch64-unknown-linux-gnu": {
        "os": "ubuntu-24.04-arm",
        "cross": False,
        "md_args": "--cpu-only --static-stdcxx",
    },
    "x86_64-pc-windows-msvc": {
        "os": "windows-latest",
        "cross": False,
        "md_args": "--cpu-only",
    },
    "aarch64-pc-windows-msvc": {
        "os": "windows-11-arm",
        "cross": False,
        "md_args": "--cpu-only",
    },
    "any": {
        "os": "ubuntu-latest",
        "cross": False,
        "md_args": "",
    },
}


def resolve_plugin_release(
    *,
    tag_name: str | None = None,
    plugin: str | None = None,
    root_dir: Path = ROOT,
) -> dict:
    """Resolve plugin dir, manifest version, tag, and runner matrix."""
    catalog = tomllib.loads((root_dir / "plugins" / "catalog.toml").read_text(encoding="utf-8"))
    by_dir = {e["dir"]: e for e in catalog.get("plugins", [])}

    tag_ver = None
    if tag_name:
        m = re.match(r"^([a-z0-9-]+)-v([0-9]+\.[0-9]+\.[0-9]+(?:[-+][0-9A-Za-z.-]+)?)$", tag_name)
        if not m:
            raise ValueError(f"invalid per-plugin release tag {tag_name!r} (expected <plugin>-v<semver>)")
        plugin = m.group(1)
        tag_ver = m.group(2)

    if not plugin:
        raise ValueError("either --tag or --plugin is required")
    if plugin not in by_dir:
        raise ValueError(f"plugin {plugin!r} not found in catalog.toml")

    entry = by_dir[plugin]
    if entry.get("kind") not in RELEASABLE_KINDS:
        raise ValueError(f"plugin {plugin!r} has kind={entry.get('kind')!r} and cannot be released")

    e2e_script = str(entry.get("e2e_script", "")).strip()
    e2e_tier = str(entry.get("e2e_tier", "")).strip()
    if not e2e_script or not (root_dir / e2e_script).is_file():
        raise ValueError(
            f"plugin {plugin!r} lacks a valid e2e_script ({e2e_script!r}); refusing release"
        )

    manifest = tomllib.loads((root_dir / "plugins" / plugin / "plugin.toml").read_text(encoding="utf-8"))
    version = manifest["version"]
    if tag_ver and tag_ver != version:
        raise ValueError(f"tag version {tag_ver} != plugins/{plugin}/plugin.toml version {version}")

    matrix = []
    for triple in entry.get("targets", []):
        spec = TARGET_RUNNER_MAP.get(triple)
        if not spec:
            raise ValueError(f"unsupported target triple {triple!r} in catalog.toml")
        os_runner = spec.get("os_computer_use", spec["os"]) if plugin == "computer-use" else spec["os"]
        extra_args = spec["md_args"] if plugin == "memory-distill" else ""
        verify_mode = "full" if triple in ("aarch64-apple-darwin", "x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu", "x86_64-pc-windows-msvc", "aarch64-pc-windows-msvc", "any") else "layout-only"
        matrix.append(
            {
                "target": triple,
                "os": os_runner,
                "cross": spec["cross"],
                "extra_args": extra_args,
                "verify_mode": verify_mode,
            }
        )

    return {
        "plugin": plugin,
        "manifest_name": manifest["name"],
        "version": version,
        "tag": f"{plugin}-v{version}",
        "kind": entry["kind"],
        "hosts": entry["hosts"],
        "e2e_script": e2e_script,
        "e2e_tier": e2e_tier,
        "matrix": matrix,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", help="Release tag (<plugin>-v<ver>)")
    parser.add_argument("--plugin", help="Explicit plugin directory name")
    parser.add_argument("--github-output", type=Path, help="Optional $GITHUB_OUTPUT file path")
    args = parser.parse_args()

    resolved = resolve_plugin_release(tag_name=args.tag, plugin=args.plugin)
    if args.github_output:
        with args.github_output.open("a", encoding="utf-8") as f:
            f.write(f"plugin={resolved['plugin']}\n")
            f.write(f"manifest_name={resolved['manifest_name']}\n")
            f.write(f"version={resolved['version']}\n")
            f.write(f"tag={resolved['tag']}\n")
            f.write(f"kind={resolved['kind']}\n")
            f.write(f"e2e_script={resolved['e2e_script']}\n")
            f.write(f"e2e_tier={resolved['e2e_tier']}\n")
            f.write(f"matrix={json.dumps(resolved['matrix'])}\n")
    else:
        print(json.dumps(resolved, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
