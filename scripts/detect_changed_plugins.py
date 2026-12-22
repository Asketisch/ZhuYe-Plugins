#!/usr/bin/env python3
"""Detect which independent releasable plugins changed for a commit range or path list.

Mapping derived from plugins/catalog.toml:
- Changes under `plugins/<dir>/**` mark `<dir>` (if kind in {"binary-release", "example"}).
- Changes under `<source_crate>/**` mark all matching plugins.
- Changes under `crates/remote-ipc/**` mark `remote-connect`.
- Changes under `wit/**` mark `plugin-demo`.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import subprocess
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]
RELEASABLE_KINDS = {"binary-release", "example", "desktop-tier0", "desktop-wasm"}


def build_path_owner_map(catalog_path: Path | None = None) -> list[tuple[str, str]]:
    """Return list of `(prefix, plugin_dir)` pairs for releasable plugins."""
    cpath = catalog_path or (ROOT / "plugins" / "catalog.toml")
    catalog = tomllib.loads(cpath.read_text(encoding="utf-8"))
    rules: list[tuple[str, str]] = []
    for entry in catalog.get("plugins", []):
        kind = entry.get("kind")
        if kind not in RELEASABLE_KINDS:
            continue
        pdir = entry["dir"]
        rules.append((f"plugins/{pdir}/", pdir))
        source_crate = entry.get("source_crate", "").strip("/")
        if source_crate:
            rules.append((f"{source_crate}/", pdir))
            cargo_toml = cpath.parents[1] / source_crate / "Cargo.toml"
            if cargo_toml.is_file() and "plugin-mcp" in cargo_toml.read_text(encoding="utf-8"):
                rules.append(("crates/plugin-mcp/", pdir))
        if pdir == "remote-connect":
            rules.append(("crates/remote-ipc/", pdir))
        if pdir == "plugin-demo":
            rules.append(("wit/plugin.wit", pdir))
            rules.append(("wit/v0.", pdir))
        if kind == "desktop-wasm":
            rules.append(("wit/desktop/", pdir))
    return rules


def detect_changed_plugins(changed_files: list[str], *, catalog_path: Path | None = None) -> list[str]:
    """Return sorted unique plugin dirs impacted by `changed_files`."""
    rules = build_path_owner_map(catalog_path)
    matched: set[str] = set()
    for raw_path in changed_files:
        norm = raw_path.strip().lstrip("./")
        if not norm:
            continue
        # Ignore pure documentation edits inside a plugin folder unless code/manifest changed?
        # Keep doc-only README changes non-releasing unless manifest/code/assets changed:
        if norm.endswith(".md") and "/commands/" not in norm and "/skills/" not in norm and "/agents/" not in norm:
            continue
        for prefix, pdir in rules:
            if norm.startswith(prefix):
                matched.add(pdir)
    return sorted(matched)


def git_changed_files(base: str, head: str, repo_root: Path = ROOT) -> list[str]:
    """Collect changed file paths between git commits `base` and `head`."""
    zero_sha = "0" * 40
    if not base or base == zero_sha:
        cmd = ["git", "-C", str(repo_root), "diff-tree", "--no-commit-id", "--name-only", "-r", head]
    else:
        cmd = ["git", "-C", str(repo_root), "diff", "--name-only", base, head]
    res = subprocess.run(cmd, capture_output=True, text=True, check=True)
    return [line for line in res.stdout.splitlines() if line.strip()]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", help="Base git commit SHA")
    parser.add_argument("--head", default="HEAD", help="Head git commit SHA (default HEAD)")
    parser.add_argument("--files", nargs="*", help="Explicit changed paths (skips git diff)")
    parser.add_argument("--json", action="store_true", help="Print JSON list")
    args = parser.parse_args()

    if args.files is not None:
        files = list(args.files)
    elif args.base is not None:
        files = git_changed_files(args.base, args.head)
    else:
        files = [line.strip() for line in sys.stdin if line.strip()]

    plugins = detect_changed_plugins(files)
    if args.json:
        print(json.dumps(plugins))
    else:
        for p in plugins:
            print(p)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
