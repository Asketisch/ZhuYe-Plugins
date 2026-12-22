#!/usr/bin/env bash
# Unified plugin build/package dispatcher reading plugins/catalog.toml.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

PLUGIN=""
PASS_ARGS=()

while [[ $# -gt 0 ]]; do
  case "$1" in
    --plugin) PLUGIN="${2:?--plugin requires name}"; shift 2 ;;
    --plugin=*) PLUGIN="${1#*=}"; shift ;;
    -h|--help)
      echo "Usage: $0 --plugin <dir> [script flags e.g. --target <triple> --package --locked --dry-run]"
      exit 0
      ;;
    *) PASS_ARGS+=("$1"); shift ;;
  esac
done

if [[ -z "$PLUGIN" ]]; then
  echo "ERROR: --plugin <dir> is required" >&2
  exit 2
fi

BUILD_SCRIPT="$(python3 - "$ROOT" "$PLUGIN" <<'PY'
from pathlib import Path
import sys, tomllib

root = Path(sys.argv[1])
wanted = sys.argv[2]
catalog = tomllib.loads((root / "plugins" / "catalog.toml").read_text(encoding="utf-8"))
for entry in catalog.get("plugins", []):
    if entry.get("dir") == wanted:
        kind = entry.get("kind")
        if kind not in ("binary-release", "example", "desktop-tier0", "desktop-wasm"):
            raise SystemExit(f"ERROR: plugin {wanted!r} has kind={kind!r} (builtin-metadata has no standalone build)")
        script = entry.get("build_script", "")
        if not script:
            raise SystemExit(f"ERROR: plugin {wanted!r} lacks build_script in catalog.toml")
        print(script)
        sys.exit(0)
raise SystemExit(f"ERROR: plugin {wanted!r} not found in plugins/catalog.toml")
PY
)"

exec "${ROOT}/${BUILD_SCRIPT}" ${PASS_ARGS[@]+"${PASS_ARGS[@]}"}
