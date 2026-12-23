#!/usr/bin/env python3
"""Archive-level release artifact auditor & E2E runner.

Mirrors `ZhuYe-CLI/tests/release.py` and `ZhuYe/tests/functional/runtime/test_binary_plugins_packaging.py`:
1. Validates archive filename, `.sha256` sidecar (if present), top-level slug,
   `plugin.toml` version parity, absence of build/debug/test residue, host
   binary existence & executable bit, and exact ZhuYe manifest placeholder rules.
2. Unless `--layout-only`, runs the plugin's standalone E2E script directly
   against the extracted release archive (never falling back to `target/debug`).
3. Writes `zhuye-plugin-e2e/1` JSON proof (`--result`) consumed by release
   publishers before creating GitHub Releases.
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests" / "e2e"))

from harness import (  # noqa: E402
    Checks,
    ManifestLoader,
    RESULT_SCHEMA,
    configure_stdio_utf8,
    exe_suffix,
    host_target_triple,
    sha256_file,
)

FORBIDDEN_PARTS = {"target", "__pycache__", ".git", "tests"}
FORBIDDEN_SUFFIXES = (".dSYM", ".bak", ".pyc", ".gguf")


def _extract_archive(archive: Path, dest: Path) -> None:
    if archive.name.endswith(".tar.gz"):
        with tarfile.open(archive, "r:gz") as tf:
            for member in tf.getmembers():
                # Guard against path traversal inside archives.
                target_path = (dest / member.name).resolve()
                if not str(target_path).startswith(str(dest.resolve())):
                    raise ValueError(f"archive member escapes extraction dir: {member.name!r}")
            tf.extractall(dest, filter="tar")
    elif archive.name.endswith(".zip"):
        with zipfile.ZipFile(archive, "r") as zf:
            for info in zf.infolist():
                target_path = (dest / info.filename).resolve()
                if not str(target_path).startswith(str(dest.resolve())):
                    raise ValueError(f"zip member escapes extraction dir: {info.filename!r}")
            zf.extractall(dest)
            # Restore Unix execute bits from zip external_attr when present.
            if os.name != "nt":
                for info in zf.infolist():
                    unix_mode = (info.external_attr >> 16) & 0o777
                    if unix_mode & 0o111:
                        p = dest / info.filename
                        if p.is_file():
                            p.chmod(p.stat().st_mode | (unix_mode & 0o111))
    else:
        raise ValueError(f"unsupported archive format: {archive.name}")


def _list_archive_members(archive: Path) -> list[str]:
    if archive.name.endswith(".tar.gz"):
        with tarfile.open(archive, "r:gz") as tf:
            return [m.name for m in tf.getmembers()]
    if archive.name.endswith(".zip"):
        with zipfile.ZipFile(archive, "r") as zf:
            return [i.filename for i in zf.infolist()]
    raise ValueError(f"unsupported archive format: {archive.name}")


def verify_archive(
    *,
    plugin_dir_name: str,
    archive: Path,
    target: str | None = None,
    layout_only: bool = False,
    strict: bool = False,
    timeout: float = 120.0,
    root_dir: Path = ROOT,
    inject_decoy: bool = True,
) -> dict:
    checks = Checks()
    archive = archive.resolve()
    catalog = tomllib.loads((root_dir / "plugins" / "catalog.toml").read_text(encoding="utf-8"))
    entry = next((e for e in catalog.get("plugins", []) if e.get("dir") == plugin_dir_name), None)
    if entry is None:
        checks.fail("catalog_lookup", f"plugin {plugin_dir_name!r} not found in catalog.toml")
        return {
            "schema": RESULT_SCHEMA,
            "plugin": plugin_dir_name,
            "version": "",
            "mode": "archive",
            "verify_mode": "layout-only" if layout_only else "full",
            "target": target or "",
            "status": "FAIL",
            "checks": checks.items,
            "binary_sha256": {},
        }

    src_manifest = ManifestLoader.load_plugin_manifest(root_dir / "plugins" / plugin_dir_name)
    manifest_name = str(src_manifest["name"])
    version = str(src_manifest["version"])
    kind = str(entry["kind"])
    inferred_target = target
    if not inferred_target:
        prefix = f"zhuye-plugin-{manifest_name}-{version}-"
        stem = archive.name
        for ext in (".tar.gz", ".zip"):
            if stem.endswith(ext):
                stem = stem[: -len(ext)]
                break
        if stem.startswith(prefix):
            inferred_target = stem[len(prefix) :]
        else:
            inferred_target = host_target_triple()

    expected_prefix = f"zhuye-plugin-{manifest_name}-{version}-{inferred_target}"
    checks.check(
        "archive_filename",
        archive.name in (f"{expected_prefix}.tar.gz", f"{expected_prefix}.zip"),
        f"got {archive.name}, expected {expected_prefix}.(tar.gz|zip)",
    )
    checks.check("archive_non_empty", archive.is_file() and archive.stat().st_size > 0, str(archive))

    sidecar = archive.parent / f"{archive.name}.sha256"
    actual_digest = sha256_file(archive) if archive.is_file() else ""
    if sidecar.is_file():
        parts = sidecar.read_text(encoding="utf-8").strip().split()
        checks.check(
            "sidecar_sha256",
            bool(parts) and parts[0] == actual_digest,
            f"sidecar={parts[0] if parts else '<empty>'} actual={actual_digest}",
        )
    else:
        checks.info("sidecar_sha256", "no sidecar adjacent to archive")

    bin_hashes: dict[str, str] = {}
    with tempfile.TemporaryDirectory(prefix=f"verify-{plugin_dir_name}-") as tmp:
        tmp_path = Path(tmp)
        try:
            members = _list_archive_members(archive)
            bad_residue: list[str] = []
            for m in members:
                parts = Path(m).parts
                if any(p in FORBIDDEN_PARTS for p in parts) or any(m.endswith(s) for s in FORBIDDEN_SUFFIXES):
                    bad_residue.append(m)
            checks.check(
                "no_forbidden_residue",
                not bad_residue,
                f"residue found: {bad_residue[:10]}" if bad_residue else "",
            )

            _extract_archive(archive, tmp_path)
            pkg_root = tmp_path / manifest_name
            checks.check("top_level_slug", pkg_root.is_dir(), f"expected {manifest_name}/")
            if pkg_root.is_dir():
                extracted_manifest = ManifestLoader.load_plugin_manifest(pkg_root)
                checks.check(
                    "manifest_version_parity",
                    extracted_manifest.get("name") == manifest_name
                    and extracted_manifest.get("version") == version,
                    f"got {extracted_manifest.get('name')}@{extracted_manifest.get('version')}",
                )

                # Verify binaries or WASM components.
                if kind == "binary-release":
                    exe = exe_suffix(inferred_target)
                    bin_dir = pkg_root / "bin" / inferred_target
                    for b in entry.get("binaries", []):
                        bpath = bin_dir / f"{b}{exe}"
                        exists = bpath.is_file() and bpath.stat().st_size > 0
                        checks.check(f"binary_present:{b}", exists, str(bpath.relative_to(pkg_root)))
                        if exists:
                            bin_hashes[b] = sha256_file(bpath)
                            if os.name != "nt" and "windows" not in inferred_target:
                                is_exec = bool(bpath.stat().st_mode & stat.S_IXUSR)
                                checks.check(f"binary_executable:{b}", is_exec, oct(bpath.stat().st_mode))
                    if inject_decoy:
                        decoy_triple = (
                            "x86_64-pc-windows-msvc"
                            if "windows" not in inferred_target
                            else "aarch64-apple-darwin"
                        )
                        decoy_dir = pkg_root / "bin" / decoy_triple
                        decoy_dir.mkdir(parents=True, exist_ok=True)
                        for b in entry.get("binaries", []):
                            (decoy_dir / f"{b}{exe_suffix(decoy_triple)}").write_text(
                                "decoy-other-arch\n", encoding="utf-8"
                            )
                elif kind == "example":
                    for wt in extracted_manifest.get("wasm_tools", []):
                        wpath = pkg_root / str(wt["path"])
                        ok = wpath.is_file() and wpath.read_bytes()[:4] == b"\x00asm"
                        checks.check(f"wasm_present:{wpath.name}", ok, str(wt["path"]))
                        if wpath.is_file():
                            bin_hashes[wpath.name] = sha256_file(wpath)
                elif kind in ("desktop-tier0", "desktop-wasm"):
                    if str(root_dir / "scripts") not in sys.path:
                        sys.path.insert(0, str(root_dir / "scripts"))
                    from desktop_manifest import validate_desktop_manifest  # noqa: E402

                    def _check_desktop() -> str:
                        parsed = validate_desktop_manifest(
                            pkg_root,
                            require_wasm=(kind == "desktop-wasm"),
                            forbid_wasm=(kind == "desktop-tier0"),
                            check_wasm_file=(kind == "desktop-wasm"),
                        )
                        if kind == "desktop-wasm":
                            wrel = str(parsed["wasm"]["entry"])
                            wpath = (pkg_root / wrel).resolve()
                            bin_hashes[wpath.name] = sha256_file(wpath)
                        return f"desktop.toml api_version={parsed['api_version']}"

                    checks.run("desktop_manifest_contract", _check_desktop)

                # Host-parity manifest & placeholder resolution check.
                checks.run(
                    "manifest_mcp_contract",
                    lambda: f"{len(ManifestLoader.load_mcp_servers(pkg_root, target=inferred_target))} server(s)",
                )
                checks.run(
                    "manifest_hooks_contract",
                    lambda: f"{len(ManifestLoader.load_hooks(pkg_root, target=inferred_target))} event(s)",
                )

                # Execute full standalone E2E directly against the extracted archive!
                if not layout_only and checks.status() == "PASS":
                    e2e_script_rel = str(entry.get("e2e_script", "")).strip()
                    if not e2e_script_rel:
                        checks.fail("e2e_script_registered", f"{plugin_dir_name} lacks e2e_script in catalog.toml")
                    else:
                        e2e_script = root_dir / e2e_script_rel
                        if not e2e_script.is_file():
                            checks.fail("e2e_script_exists", f"missing {e2e_script}")
                        else:
                            sub_result = tmp_path / "e2e-sub.json"
                            cmd = [
                                sys.executable,
                                str(e2e_script),
                                "--plugin-dir",
                                str(pkg_root),
                                "--target",
                                inferred_target,
                                "--mode",
                                "archive",
                                "--result",
                                str(sub_result),
                                "--timeout",
                                str(timeout),
                            ]
                            if strict:
                                cmd.append("--strict")
                            proc = subprocess.run(
                                cmd,
                                capture_output=True,
                                text=True,
                                encoding="utf-8",
                                errors="replace",
                                timeout=timeout + 30,
                            )
                            if sub_result.is_file():
                                sub_obj = json.loads(sub_result.read_text(encoding="utf-8"))
                                for item in sub_obj.get("checks", []):
                                    checks.items.append(
                                        {
                                            "name": f"e2e:{item['name']}",
                                            "status": item["status"],
                                            "detail": item.get("detail", ""),
                                        }
                                    )
                            if proc.returncode != 0:
                                checks.fail(
                                    "archive_e2e_exec",
                                    f"exit={proc.returncode} stdout={proc.stdout.strip()[-400:]} stderr={proc.stderr.strip()[-400:]}",
                                )
                            else:
                                checks.pass_("archive_e2e_exec", f"ran {e2e_script_rel} against extracted archive")
                elif layout_only:
                    checks.info("archive_e2e_exec", f"layout-only verification for cross target {inferred_target}")
        except Exception as exc:
            checks.fail("archive_verify_exception", str(exc))

    final_status = checks.status(strict=strict)
    return {
        "schema": RESULT_SCHEMA,
        "plugin": plugin_dir_name,
        "manifest_name": manifest_name,
        "version": version,
        "archive": archive.name,
        "archive_sha256": actual_digest,
        "mode": "archive",
        "verify_mode": "layout-only" if layout_only else "full",
        "target": inferred_target,
        "status": final_status,
        "binary_sha256": bin_hashes,
        "checks": checks.items,
    }


def main(argv: list[str] | None = None) -> int:
    configure_stdio_utf8()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--plugin", required=True)
    parser.add_argument("--archive", required=True, type=Path)
    parser.add_argument("--target", default=None)
    parser.add_argument("--layout-only", action="store_true")
    parser.add_argument("--result", type=Path, default=None)
    parser.add_argument("--timeout", type=float, default=120.0)
    parser.add_argument("--strict", action="store_true", default=os.environ.get("GATE_STRICT") == "1")
    parser.add_argument("--no-decoy", action="store_true")
    args = parser.parse_args(argv)

    res = verify_archive(
        plugin_dir_name=args.plugin,
        archive=args.archive,
        target=args.target,
        layout_only=args.layout_only,
        strict=args.strict,
        timeout=args.timeout,
        inject_decoy=not args.no_decoy,
    )
    if args.result is not None:
        args.result.parent.mkdir(parents=True, exist_ok=True)
        args.result.write_text(json.dumps(res, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")

    passed = sum(1 for c in res["checks"] if c["status"] == "pass")
    failed = sum(1 for c in res["checks"] if c["status"] == "fail")
    skipped = sum(1 for c in res["checks"] if c["status"] == "skip")
    print(
        f"[{res['status']}] archive {res['plugin']} ({res['verify_mode']}, {res['target']}): "
        f"{passed} passed, {failed} failed, {skipped} skipped"
    )
    for c in res["checks"]:
        if c["status"] in ("fail", "skip"):
            print(f"  {c['status'].upper():4s} {c['name']}: {c['detail']}")
    return 0 if res["status"] == "PASS" else 1


if __name__ == "__main__":
    raise SystemExit(main())
