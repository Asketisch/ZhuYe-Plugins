#!/usr/bin/env python3
"""Merge release archive SHA256 digests into SHA256SUMS.txt and verify completeness."""

from __future__ import annotations

import argparse
import hashlib
from pathlib import Path
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[1]


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def verify_and_write_checksums(
    *,
    assets_dir: Path,
    plugin_dir: str,
    version: str | None = None,
    catalog_path: Path | None = None,
) -> Path:
    """Verify every expected target archive exists, then emit merged SHA256SUMS.txt."""
    cpath = catalog_path or (ROOT / "plugins" / "catalog.toml")
    catalog = tomllib.loads(cpath.read_text(encoding="utf-8"))
    entry = next((e for e in catalog.get("plugins", []) if e.get("dir") == plugin_dir), None)
    if not entry:
        raise ValueError(f"plugin {plugin_dir!r} not found in {cpath}")

    manifest_path = ROOT / "plugins" / plugin_dir / "plugin.toml"
    manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
    manifest_name = manifest["name"]
    expected_ver = version or manifest["version"]
    if expected_ver != manifest["version"]:
        raise ValueError(f"tag version {expected_ver} != {manifest_path} version {manifest['version']}")

    targets = list(entry.get("targets", []))
    has_zip = bool(entry.get("has_zip", False))
    expected_archives: list[str] = []
    for triple in targets:
        base = f"zhuye-plugin-{manifest_name}-{expected_ver}-{triple}"
        expected_archives.append(f"{base}.tar.gz")
        if has_zip and ("windows" in triple or triple == "any"):
            expected_archives.append(f"{base}.zip")

    missing = [name for name in expected_archives if not (assets_dir / name).is_file()]
    if missing:
        raise FileNotFoundError(f"missing expected release archives in {assets_dir}: {', '.join(missing)}")

    # Compute/verify digests from actual files so sidecar tampering cannot hide mismatch.
    entries: dict[str, str] = {}
    for archive_name in sorted(expected_archives):
        archive_path = assets_dir / archive_name
        digest = sha256_file(archive_path)
        sidecar = assets_dir / f"{archive_name}.sha256"
        if sidecar.is_file():
            sidecar_parts = sidecar.read_text(encoding="utf-8").strip().split()
            if not sidecar_parts or sidecar_parts[0] != digest:
                raise ValueError(f"checksum mismatch in sidecar {sidecar}")
        else:
            sidecar.write_text(f"{digest}  {archive_name}\n", encoding="utf-8")
        entries[archive_name] = digest

    sums_path = assets_dir / "SHA256SUMS.txt"
    sums_path.write_text(
        "\n".join(f"{entries[name]}  {name}" for name in sorted(entries)) + "\n",
        encoding="utf-8",
    )
    return sums_path


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--assets-dir", required=True, type=Path)
    parser.add_argument("--plugin", required=True)
    parser.add_argument("--version", help="Expected semver version (defaults to plugin.toml)")
    args = parser.parse_args()

    sums = verify_and_write_checksums(
        assets_dir=args.assets_dir,
        plugin_dir=args.plugin,
        version=args.version,
    )
    print(f"Verified & wrote {sums}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
