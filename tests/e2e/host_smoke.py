#!/usr/bin/env python3
"""Optional real-host smoke test when `ZHUYE_BIN` is supplied.

When `ZHUYE_BIN` is absent, logs INFO and exits 0 (mirrors Desktop's `llvm-cov`
INFO convention so standalone CI with `GATE_STRICT=1` is never blocked).
Set `ZHUYE_HOST_E2E_REQUIRED=1` to promote missing `ZHUYE_BIN` into a failure.
"""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tests" / "e2e"))

from harness import PluginHostSandbox, configure_stdio_utf8  # noqa: E402


def main(argv: list[str] | None = None) -> int:
    configure_stdio_utf8()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--plugin", default="plugin-demo")
    parser.add_argument("--zhuye-bin", default=os.environ.get("ZHUYE_BIN", ""))
    parser.add_argument("--required", action="store_true", default=os.environ.get("ZHUYE_HOST_E2E_REQUIRED") == "1")
    args = parser.parse_args(argv)

    if not args.zhuye_bin:
        msg = "INFO: ZHUYE_BIN not set; skipping optional real-host smoke lane."
        if args.required:
            print(f"FAIL: {msg} (ZHUYE_HOST_E2E_REQUIRED=1)", file=sys.stderr)
            return 1
        print(msg)
        return 0

    zhuye_bin = Path(args.zhuye_bin).resolve()
    if not zhuye_bin.is_file():
        print(f"FAIL: ZHUYE_BIN does not exist: {zhuye_bin}", file=sys.stderr)
        return 1

    src_dir = ROOT / "plugins" / args.plugin
    if not src_dir.is_dir():
        print(f"FAIL: unknown plugin dir: {src_dir}", file=sys.stderr)
        return 1

    with PluginHostSandbox(f"host-smoke-{args.plugin}") as sb:
        staged = sb.stage_plugin(src_dir)
        env = sb.base_env()
        install = subprocess.run(
            [str(zhuye_bin), "plugin", "install", str(staged), "--scope", "user"],
            cwd=sb.workspace,
            env=env,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=60,
        )
        if install.returncode != 0:
            print(f"FAIL: zhuye plugin install failed:\n{install.stdout}\n{install.stderr}", file=sys.stderr)
            return 1
        listing = subprocess.run(
            [str(zhuye_bin), "plugin", "list"],
            cwd=sb.workspace,
            env=env,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=30,
        )
        if listing.returncode != 0:
            print(f"FAIL: zhuye plugin list failed:\n{listing.stdout}\n{listing.stderr}", file=sys.stderr)
            return 1
        print(f"PASS: real-host smoke installed and listed {args.plugin} via {zhuye_bin}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
