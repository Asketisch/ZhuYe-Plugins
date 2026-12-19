#!/usr/bin/env python3
"""Audit Rust `cargo test --workspace` logs for unexpected `#[ignore]` tests.

Mirrors `ZhuYe-Desktop/tests/backend/ignored.awk`: strips ANSI codes, verifies
summary counts match parsed ignored lines, allows only explicitly documented
hardware/model tests as INFO, and marks all other ignores as SKIP (failing
under `--strict` / `GATE_STRICT=1`).
"""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import re
import sys

ANSI_RE = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
IGNORED_LINE_RE = re.compile(r"^test\s+(\S+)\s+\.\.\.\s+ignored(?:,\s*(.*))?$")
SUMMARY_RE = re.compile(r"^test result:\s+(\w+)\.\s+(\d+)\s+passed;\s+(\d+)\s+failed;\s+(\d+)\s+ignored;")

# Explicitly documented tests requiring external GGUF weights / CMake local-llm build.
ALLOWLISTED_IGNORED = {
    "real_lfm25_distill_consolidate_and_bm25_enrichment",
}


def audit_cargo_test_log(log_text: str) -> dict:
    clean = ANSI_RE.sub("", log_text)
    reported_passed = 0
    reported_failed = 0
    reported_ignored = 0
    summary_lines = 0
    allowlisted: list[str] = []
    unexpected: list[str] = []

    for raw_line in clean.splitlines():
        line = raw_line.strip()
        m_ign = IGNORED_LINE_RE.match(line)
        if m_ign:
            full_name = m_ign.group(1)
            short_name = full_name.rsplit("::", 1)[-1]
            if short_name in ALLOWLISTED_IGNORED or full_name in ALLOWLISTED_IGNORED:
                allowlisted.append(full_name)
            else:
                unexpected.append(full_name)
            continue
        m_sum = SUMMARY_RE.match(line)
        if m_sum:
            summary_lines += 1
            reported_passed += int(m_sum.group(2))
            reported_failed += int(m_sum.group(3))
            reported_ignored += int(m_sum.group(4))

    seen_ignored = len(allowlisted) + len(unexpected)
    problems: list[str] = []
    if summary_lines == 0:
        problems.append("no `test result:` summary lines found in cargo test log")
    if reported_passed == 0 and reported_failed == 0:
        problems.append("zero tests executed in cargo test log")
    if reported_failed > 0:
        problems.append(f"{reported_failed} failed tests reported")
    if seen_ignored != reported_ignored:
        problems.append(f"ignored count mismatch: parsed {seen_ignored} lines vs reported {reported_ignored}")

    return {
        "ok": not problems and not unexpected,
        "summary_lines": summary_lines,
        "passed": reported_passed,
        "failed": reported_failed,
        "reported_ignored": reported_ignored,
        "allowlisted": allowlisted,
        "unexpected": unexpected,
        "problems": problems,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--log", required=True, type=Path)
    parser.add_argument("--strict", action="store_true", default=os.environ.get("GATE_STRICT") == "1")
    args = parser.parse_args(argv)

    if not args.log.is_file():
        print(f"ERROR: cargo test log not found: {args.log}", file=sys.stderr)
        return 2

    res = audit_cargo_test_log(args.log.read_text(encoding="utf-8", errors="replace"))
    print(
        f"Rust test audit: {res['passed']} passed, {res['failed']} failed, "
        f"{res['reported_ignored']} ignored ({len(res['allowlisted'])} allowlisted, {len(res['unexpected'])} unexpected)"
    )
    for name in res["allowlisted"]:
        print(f"  INFO allowlisted ignore: {name}")
    for name in res["unexpected"]:
        print(f"  SKIP unexpected ignore:  {name}")
    for prob in res["problems"]:
        print(f"  FAIL {prob}")

    if res["problems"]:
        return 1
    if args.strict and res["unexpected"]:
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
