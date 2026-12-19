#!/usr/bin/env bash
# Local release preflight gate mirroring ZhuYe / ZhuYe-Desktop.
# Usage: ./scripts/release_preflight.sh [--fast|--standard|--full]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MODE="standard"
if [[ $# -gt 0 ]]; then
  case "$1" in
    --fast|--standard|--full) MODE="${1#--}" ;;
    -h|--help)
      echo "Usage: $0 [--fast|--standard|--full]"
      exit 0
      ;;
    *) echo "ERROR: unknown flag $1" >&2; exit 2 ;;
  esac
fi

cd "$ROOT"
echo "=== ZhuYe-Plugins Release Preflight (mode=${MODE}) ==="

python3 scripts/sync_catalog.py --check
python3 tests/e2e/check_coverage.py --strict
python3 -m unittest discover -s tests -v
cargo fmt --all -- --check

if [[ "$MODE" == "fast" ]]; then
  echo "OK: fast preflight passed."
  exit 0
fi

cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --bins --locked

if [[ "$MODE" == "standard" ]]; then
  GATE_STRICT=1 python3 tests/e2e/run.py --changed --from-target-dir target/debug --jobs "${ZHUYE_E2E_JOBS:-4}" --strict
  echo "OK: standard preflight passed."
  exit 0
fi

GATE_STRICT=1 bash tests/run_all.sh static unit e2e archive host
echo "OK: full preflight passed. Review .test-results/release-review.md"
