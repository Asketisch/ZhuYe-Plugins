#!/usr/bin/env python3
"""Unified cross-platform orchestrator for ZhuYe-Plugins standalone E2E suites.

Mirrors `ZhuYe/tests/runner.py` & `ZhuYe-Desktop/tests/live/desktop_e2e.sh`:
- Selects plugins via `--all`, `--plugin a,b`, or `--changed [--base origin/main]`.
- Runs each plugin script as an isolated subprocess with parallel worker pool
  (`--jobs N`) and folds results deterministically in catalog order.
- Writes `.test-results/e2e.cases`, `.test-results/e2e.status`,
  `report.json` (`zhuye-test-report/1`), and optional `junit.xml`.
"""

from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor, as_completed
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import time
import tomllib
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests" / "e2e"))
sys.path.insert(0, str(ROOT / "scripts"))

import check_coverage  # noqa: E402
from harness import configure_stdio_utf8, host_target_triple  # noqa: E402

RELEASABLE_KINDS = {"binary-release", "example", "desktop-tier0", "desktop-wasm"}


def _git_output(*args: str, cwd: Path = ROOT) -> str:
    res = subprocess.run(
        ["git", *args],
        cwd=cwd,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        check=False,
    )
    return res.stdout.strip() if res.returncode == 0 else ""


def load_releasable_entries(root_dir: Path = ROOT) -> list[dict]:
    catalog = tomllib.loads((root_dir / "plugins" / "catalog.toml").read_text(encoding="utf-8"))
    out: list[dict] = []
    for entry in catalog.get("plugins", []):
        if entry.get("kind") in RELEASABLE_KINDS:
            out.append(entry)
    return out


def detect_changed_e2e_plugins(base_ref: str = "origin/main", root_dir: Path = ROOT) -> list[str]:
    entries = load_releasable_entries(root_dir)
    all_dirs = [e["dir"] for e in entries]
    diff_out = _git_output("diff", "--name-only", f"{base_ref}...HEAD", cwd=root_dir)
    status_out = _git_output("status", "--porcelain", cwd=root_dir)
    paths: set[str] = set()
    for line in diff_out.splitlines():
        if line.strip():
            paths.add(line.strip())
    for line in status_out.splitlines():
        if len(line) > 3:
            paths.add(line[3:].strip())
    if not paths:
        return []

    changed: set[str] = set()
    for p in paths:
        if p in ("tests/e2e/harness.py", "tests/e2e/run.py", "Cargo.toml", "Cargo.lock") or p.startswith("crates/plugin-mcp/"):
            return all_dirs
        if p.startswith("crates/remote-ipc/"):
            changed.add("remote-connect")
        elif p.startswith("wit/desktop/"):
            for e in entries:
                if e.get("kind") == "desktop-wasm":
                    changed.add(e["dir"])
        elif p.startswith("wit/"):
            changed.add("plugin-demo")
        elif p.startswith("tests/e2e/plugins/") and p.endswith(".py"):
            stem = Path(p).stem
            if stem in all_dirs:
                changed.add(stem)
        elif p.startswith("plugins/"):
            parts = Path(p).parts
            if len(parts) >= 2 and parts[1] in all_dirs:
                changed.add(parts[1])
        elif p.startswith("crates/"):
            parts = Path(p).parts
            if len(parts) >= 2:
                crate_rel = f"crates/{parts[1]}"
                for e in entries:
                    if e.get("source_crate") == crate_rel:
                        changed.add(e["dir"])
    return [d for d in all_dirs if d in changed]


def _run_one(
    entry: dict,
    *,
    from_target_dir: Path | None,
    target: str,
    timeout: float,
    strict: bool,
    keep: bool,
    report_dir: Path,
    root_dir: Path,
) -> dict:
    pdir = entry["dir"]
    script_rel = str(entry.get("e2e_script", "")).strip()
    result_path = report_dir / "results" / f"{pdir}.json"
    log_path = report_dir / "logs" / f"{pdir}.log"
    result_path.parent.mkdir(parents=True, exist_ok=True)
    log_path.parent.mkdir(parents=True, exist_ok=True)

    started = time.monotonic()
    if not script_rel or not (root_dir / script_rel).is_file():
        return {
            "plugin": pdir,
            "tier": entry.get("e2e_tier", ""),
            "status": "fail",
            "duration_s": 0.0,
            "detail": f"missing e2e_script {script_rel!r} in catalog.toml",
            "checks": [],
            "log": str(log_path),
        }

    cmd = [
        sys.executable,
        str(root_dir / script_rel),
        "--plugin-dir",
        str(root_dir / "plugins" / pdir),
        "--target",
        target,
        "--result",
        str(result_path),
        "--timeout",
        str(timeout),
    ]
    if from_target_dir is not None and entry.get("kind") == "binary-release":
        cmd.extend(["--bin-dir", str(from_target_dir)])
    if strict:
        cmd.append("--strict")
    if keep:
        cmd.append("--keep")

    try:
        proc = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=timeout + 30,
        )
        log_path.write_text(proc.stdout + ("\n--- STDERR ---\n" + proc.stderr if proc.stderr else ""), encoding="utf-8")
        duration_s = time.monotonic() - started
    except subprocess.TimeoutExpired as exc:
        out = (exc.stdout or "") if isinstance(exc.stdout, str) else ""
        err = (exc.stderr or "") if isinstance(exc.stderr, str) else ""
        log_path.write_text(f"TIMEOUT after {timeout + 30}s\n{out}\n{err}", encoding="utf-8")
        return {
            "plugin": pdir,
            "tier": entry.get("e2e_tier", ""),
            "status": "timeout",
            "duration_s": time.monotonic() - started,
            "detail": f"timed out after {timeout + 30}s",
            "checks": [],
            "log": str(log_path),
        }

    if result_path.is_file():
        res_obj = json.loads(result_path.read_text(encoding="utf-8"))
        raw_status = str(res_obj.get("status", "FAIL")).upper()
    else:
        res_obj = {}
        raw_status = "PASS" if proc.returncode == 0 else ("SKIP" if proc.returncode == 2 else "FAIL")

    if raw_status == "PASS" and proc.returncode == 0:
        norm = "pass"
    elif raw_status == "SKIP" and not strict:
        norm = "skip"
    else:
        norm = "fail"

    detail = ""
    if norm != "pass":
        bad = [f"{c['name']}: {c['detail']}" for c in res_obj.get("checks", []) if c["status"] in ("fail", "skip")]
        detail = "; ".join(bad[:3]) or (proc.stderr.strip() or proc.stdout.strip())[-300:]

    return {
        "plugin": pdir,
        "tier": entry.get("e2e_tier", ""),
        "status": norm,
        "duration_s": round(duration_s, 3),
        "detail": detail,
        "checks": res_obj.get("checks", []),
        "log": str(log_path),
        "binary_sha256": res_obj.get("binary_sha256", {}),
    }


def _write_junit(path: Path, results: list[dict]) -> None:
    suite = ET.Element("testsuite", name="zhuye-plugins-e2e")
    tests = 0
    failures = 0
    skipped = 0
    total_time = 0.0
    for r in results:
        total_time += float(r["duration_s"])
        tests += 1
        tc = ET.SubElement(
            suite,
            "testcase",
            classname=f"plugin.{r['plugin']}",
            name=r["plugin"],
            time=f"{r['duration_s']:.3f}",
        )
        if r["status"] in ("fail", "timeout"):
            failures += 1
            f = ET.SubElement(tc, "failure", message=r["detail"][:500])
            f.text = r["detail"]
        elif r["status"] == "skip":
            skipped += 1
            s = ET.SubElement(tc, "skipped", message=r["detail"][:500])
            s.text = r["detail"]
    suite.set("tests", str(tests))
    suite.set("failures", str(failures))
    suite.set("skipped", str(skipped))
    suite.set("time", f"{total_time:.3f}")
    path.parent.mkdir(parents=True, exist_ok=True)
    ET.ElementTree(suite).write(path, encoding="utf-8", xml_declaration=True)


def _write_tsv_status(report_dir: Path, results: list[dict], strict: bool) -> None:
    cases_lines: list[str] = []
    passed = failed = skipped = 0
    first_fail = ""
    for r in results:
        name = r["plugin"]
        if r["status"] == "pass":
            passed += 1
            cases_lines.append(f"PASS\t{name}\t{r['duration_s']:.2f}s")
        elif r["status"] == "skip":
            skipped += 1
            cases_lines.append(f"SKIP\t{name}\t{r['detail']}")
        else:
            failed += 1
            if not first_fail:
                first_fail = name
            cases_lines.append(f"FAIL\t{name}\t{r['detail']}")

    if failed > 0 or (passed == 0 and skipped == 0) or (strict and skipped > 0):
        status = "fail"
    elif passed == 0 and skipped > 0:
        status = "skip"
    else:
        status = "pass"

    (report_dir / "e2e.cases").write_text("\n".join(cases_lines) + "\n", encoding="utf-8")
    status_lines = [
        "suite=e2e",
        f"passed={passed}",
        f"failed={failed}",
        f"skipped={skipped}",
        f"status={status}",
    ]
    if first_fail:
        status_lines.append(f"failed_case={first_fail}")
    (report_dir / "e2e.status").write_text("\n".join(status_lines) + "\n", encoding="utf-8")


def main(argv: list[str] | None = None) -> int:
    configure_stdio_utf8()
    parser = argparse.ArgumentParser(description=__doc__)
    sel = parser.add_mutually_exclusive_group()
    sel.add_argument("--list", action="store_true")
    sel.add_argument("--check-coverage", action="store_true")
    sel.add_argument("--all", action="store_true")
    sel.add_argument("--plugin", help="Comma-separated plugin dir names")
    sel.add_argument("--changed", action="store_true")
    parser.add_argument("--base", default="origin/main")
    parser.add_argument("--from-target-dir", type=Path, default=None)
    parser.add_argument("--target", default=host_target_triple())
    parser.add_argument("--jobs", type=int, default=1)
    parser.add_argument("--timeout", type=float, default=60.0)
    parser.add_argument("--strict", action="store_true", default=os.environ.get("GATE_STRICT") == "1")
    parser.add_argument("--keep", action="store_true")
    parser.add_argument("--report-dir", type=Path, default=ROOT / ".test-results")
    parser.add_argument("--junit", type=Path, default=None)
    args = parser.parse_args(argv)

    if args.check_coverage:
        cov_args = ["--strict"] if args.strict else []
        return check_coverage.main(cov_args)

    entries = load_releasable_entries()
    if args.list:
        for e in entries:
            print(f"{e['dir']:20s} tier={e.get('e2e_tier', '-'):15s} script={e.get('e2e_script', '-')}")
        return 0

    by_dir = {e["dir"]: e for e in entries}
    if args.plugin:
        names = [x.strip() for x in args.plugin.split(",") if x.strip()]
        unknown = [n for n in names if n not in by_dir]
        if unknown:
            print(f"ERROR: unknown or non-releasable plugin(s): {', '.join(unknown)}", file=sys.stderr)
            return 3
        selected = [by_dir[n] for n in dict.fromkeys(names)]
    elif args.changed:
        names = detect_changed_e2e_plugins(args.base)
        if not names:
            print("No plugin E2E targets changed.")
            return 0
        selected = [by_dir[n] for n in names]
    else:
        selected = entries

    report_dir = args.report_dir.resolve()
    report_dir.mkdir(parents=True, exist_ok=True)
    target_dir = args.from_target_dir.resolve() if args.from_target_dir else None

    started = time.monotonic()
    by_result: dict[str, dict] = {}
    workers = max(1, min(args.jobs, len(selected)))
    if workers == 1:
        for e in selected:
            r = _run_one(
                e,
                from_target_dir=target_dir,
                target=args.target,
                timeout=args.timeout,
                strict=args.strict,
                keep=args.keep,
                report_dir=report_dir,
                root_dir=ROOT,
            )
            by_result[e["dir"]] = r
    else:
        with ThreadPoolExecutor(max_workers=workers) as pool:
            futs = {
                pool.submit(
                    _run_one,
                    e,
                    from_target_dir=target_dir,
                    target=args.target,
                    timeout=args.timeout,
                    strict=args.strict,
                    keep=args.keep,
                    report_dir=report_dir,
                    root_dir=ROOT,
                ): e["dir"]
                for e in selected
            }
            for fut in as_completed(futs):
                r = fut.result()
                by_result[r["plugin"]] = r

    # Deterministic registry-order output.
    ordered = [by_result[e["dir"]] for e in selected]
    for r in ordered:
        tag = r["status"].upper()
        extra = f" — {r['detail']}" if r["detail"] else ""
        print(f"[{tag:7s}] {r['plugin']:20s} ({r['duration_s']:.2f}s, tier={r['tier']}){extra}")

    passed = sum(1 for r in ordered if r["status"] == "pass")
    failed = sum(1 for r in ordered if r["status"] in ("fail", "timeout"))
    skipped = sum(1 for r in ordered if r["status"] == "skip")
    elapsed = round(time.monotonic() - started, 3)

    report = {
        "schema": "zhuye-test-report/1",
        "git_head": _git_output("rev-parse", "HEAD"),
        "git_branch": _git_output("rev-parse", "--abbrev-ref", "HEAD"),
        "worktree_dirty": bool(_git_output("status", "--porcelain")),
        "platform": platform.platform(),
        "target": args.target,
        "python": platform.python_version(),
        "strict": args.strict,
        "duration_s": elapsed,
        "summary": {"total": len(ordered), "passed": passed, "failed": failed, "skipped": skipped},
        "tasks": ordered,
    }
    (report_dir / "report.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    _write_tsv_status(report_dir, ordered, args.strict)
    if args.junit:
        _write_junit(args.junit.resolve(), ordered)

    print(f"\nSummary: {passed} passed, {failed} failed, {skipped} skipped in {elapsed:.2f}s")
    if failed > 0:
        return 1
    if args.strict and skipped > 0:
        return 1
    if passed == 0 and skipped == 0:
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
