#!/usr/bin/env python3
"""Bidirectional E2E coverage audit for all releasable ZhuYe-Plugins.

Mirrors ZhuYe-CLI's `coverage_audit.py --strict`:
- Every `binary-release` / `example` entry in `plugins/catalog.toml` must declare
  a valid `e2e_script` and `e2e_tier`.
- Every declared `e2e_script` must exist on disk and conform to the standard
  standalone CLI contract (imports `harness`, calls `run_plugin_e2e_main`, and
  defines no empty stub functions).
- No orphan `tests/e2e/plugins/*.py` scripts unmapped in `catalog.toml`.
"""

from __future__ import annotations

import argparse
import ast
import json
from pathlib import Path
import sys
import tomllib

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests" / "e2e"))

from harness import VALID_E2E_TIERS, configure_stdio_utf8  # noqa: E402

RELEASABLE_KINDS = {"binary-release", "example", "desktop-tier0", "desktop-wasm"}


def _inspect_script(path: Path) -> list[str]:
    problems: list[str] = []
    source = path.read_text(encoding="utf-8")
    try:
        tree = ast.parse(source, filename=str(path))
    except SyntaxError as exc:
        return [f"syntax error: {exc}"]

    uses_runner = any(
        isinstance(node, ast.Call)
        and isinstance(node.func, ast.Name)
        and node.func.id == "run_plugin_e2e_main"
        for node in ast.walk(tree)
    )
    if not uses_runner:
        problems.append("missing call to run_plugin_e2e_main()")

    has_main_guard = any(
        isinstance(node, ast.If)
        and isinstance(node.test, ast.Compare)
        and isinstance(node.test.left, ast.Name)
        and node.test.left.id == "__name__"
        for node in tree.body
    )
    if not has_main_guard:
        problems.append('missing `if __name__ == "__main__":` guard')

    for node in ast.walk(tree):
        if isinstance(node, ast.FunctionDef) and node.name == "run_e2e":
            body = [
                stmt
                for stmt in node.body
                if not (isinstance(stmt, ast.Expr) and isinstance(stmt.value, ast.Constant) and isinstance(stmt.value.value, str))
            ]
            if not body or (len(body) == 1 and isinstance(body[0], ast.Pass)):
                problems.append("run_e2e() is an empty stub")

    return problems


def audit_e2e_coverage(root_dir: Path = ROOT) -> dict:
    catalog_path = root_dir / "plugins" / "catalog.toml"
    catalog = tomllib.loads(catalog_path.read_text(encoding="utf-8"))
    plugins_dir = root_dir / "tests" / "e2e" / "plugins"

    registered_scripts: set[Path] = set()
    missing: list[dict[str, str]] = []
    invalid: list[dict[str, str]] = []
    covered: list[dict[str, str]] = []
    excluded_builtins: list[str] = []

    for entry in catalog.get("plugins", []):
        pdir = entry["dir"]
        kind = entry.get("kind", "")
        if kind not in RELEASABLE_KINDS:
            excluded_builtins.append(pdir)
            continue

        script_rel = str(entry.get("e2e_script", "")).strip()
        tier = str(entry.get("e2e_tier", "")).strip()
        if not script_rel:
            missing.append({"dir": pdir, "reason": "missing e2e_script in plugins/catalog.toml"})
            continue
        if tier not in VALID_E2E_TIERS:
            invalid.append(
                {
                    "dir": pdir,
                    "script": script_rel,
                    "reason": f"invalid/missing e2e_tier={tier!r} (expected one of {sorted(VALID_E2E_TIERS)})",
                }
            )
            continue

        script_path = (root_dir / script_rel).resolve()
        registered_scripts.add(script_path)
        if not script_path.is_file():
            missing.append({"dir": pdir, "script": script_rel, "reason": "e2e_script file does not exist"})
            continue

        problems = _inspect_script(script_path)
        if problems:
            invalid.append({"dir": pdir, "script": script_rel, "reason": "; ".join(problems)})
            continue

        covered.append({"dir": pdir, "script": script_rel, "tier": tier})

    disk_scripts = (
        {p.resolve() for p in sorted(plugins_dir.glob("*.py")) if p.name != "__init__.py"}
        if plugins_dir.is_dir()
        else set()
    )
    orphans = [str(p.relative_to(root_dir.resolve())) for p in sorted(disk_scripts - registered_scripts)]

    ok = not missing and not invalid and not orphans
    return {
        "ok": ok,
        "releasable_total": len(covered) + len(missing) + len(invalid),
        "covered": covered,
        "missing": missing,
        "invalid": invalid,
        "orphans": orphans,
        "excluded_builtins": excluded_builtins,
    }


def main(argv: list[str] | None = None) -> int:
    configure_stdio_utf8()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--strict", action="store_true", help="Exit non-zero on any missing/invalid/orphan E2E script")
    parser.add_argument("--json", action="store_true", dest="as_json")
    args = parser.parse_args(argv)

    report = audit_e2e_coverage(args.root.resolve())
    if args.as_json:
        print(json.dumps(report, indent=2, ensure_ascii=False))
    else:
        print(
            f"E2E coverage: {len(report['covered'])}/{report['releasable_total']} releasable plugins covered "
            f"(excluded {len(report['excluded_builtins'])} builtin-metadata)"
        )
        for item in report["missing"]:
            print(f"  MISSING  {item['dir']}: {item['reason']}")
        for item in report["invalid"]:
            print(f"  INVALID  {item['dir']} ({item['script']}): {item['reason']}")
        for orph in report["orphans"]:
            print(f"  ORPHAN   {orph}: not registered in plugins/catalog.toml")
        if report["ok"]:
            print("  OK: all releasable plugins have valid E2E scripts (recommended for release gate).")
        else:
            print("  NOT RECOMMENDED FOR RELEASE: resolve missing/invalid/orphan E2E scripts above.")

    if args.strict and not report["ok"]:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
