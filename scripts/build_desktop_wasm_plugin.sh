#!/usr/bin/env bash
# Build, validate, and/or package a Tier 1 WASM desktop plugin (`plugins/<dir>/wasm` -> `plugin.wasm`).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
PLUGIN_PACKAGER_LIB_ONLY=1 source "${SCRIPT_DIR}/package_plugin.sh"

PLUGIN_DIR_NAME=""
OUT_DIR="dist"
CARGO_FLAGS=()
DO_BUILD=1
DO_PACKAGE=0
DRY_RUN=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --plugin) PLUGIN_DIR_NAME="${2:?--plugin requires name}"; shift 2 ;;
    --plugin=*) PLUGIN_DIR_NAME="${1#*=}"; shift ;;
    --locked) CARGO_FLAGS+=(--locked); shift ;;
    --offline) CARGO_FLAGS+=(--offline); shift ;;
    --package) DO_PACKAGE=1; shift ;;
    --archive-only) DO_BUILD=0; DO_PACKAGE=1; shift ;;
    --out-dir) OUT_DIR="${2:?--out-dir requires path}"; shift 2 ;;
    --out-dir=*) OUT_DIR="${1#*=}"; shift ;;
    --dry-run) DRY_RUN=1; shift ;;
    -h|--help)
      echo "Usage: $0 --plugin <dir> [--locked] [--offline] [--package] [--archive-only] [--out-dir <dir>] [--dry-run]"
      exit 0
      ;;
    *) echo "ERROR: unknown argument: $1" >&2; exit 2 ;;
  esac
done

if [[ -z "$PLUGIN_DIR_NAME" ]]; then
  echo "ERROR: --plugin <dir> is required" >&2
  exit 2
fi

PLUGIN_DIR="${ROOT}/plugins/${PLUGIN_DIR_NAME}"
WASM_CRATE="${PLUGIN_DIR}/wasm"
MANIFEST_NAME="$(read_manifest_field "${PLUGIN_DIR}/plugin.toml" name)"
PLUGIN_VER="$(read_manifest_field "${PLUGIN_DIR}/plugin.toml" version)"
if [[ "$OUT_DIR" != /* ]]; then
  OUT_DIR="${ROOT}/${OUT_DIR}"
fi
ARCHIVE_BASE="zhuye-plugin-${MANIFEST_NAME}-${PLUGIN_VER}-any"

if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "[dry-run] plugin=${PLUGIN_DIR_NAME} (manifest=${MANIFEST_NAME}, version=${PLUGIN_VER}, tier=desktop-wasm, build_wasm=${DO_BUILD})"
  if [[ "$DO_PACKAGE" -eq 1 ]]; then
    echo "[dry-run] archive=${OUT_DIR}/${ARCHIVE_BASE}.tar.gz + .zip"
  fi
  exit 0
fi

if [[ "$DO_BUILD" -eq 1 ]]; then
  if ! rustup target list --installed | grep -qx wasm32-wasip2; then
    echo "── Installing wasm32-wasip2 target ──"
    rustup target add wasm32-wasip2
  fi
  WASM_PKG="$(python3 - "$WASM_CRATE/Cargo.toml" <<'PY'
import sys, tomllib
from pathlib import Path
data = tomllib.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
print(data["package"]["name"])
PY
)"
  echo "── Building ${WASM_PKG} (wasm32-wasip2) ──"
  BUILD_ARGS=("${CARGO_FLAGS[@]}")
  if [[ ! -f "${WASM_CRATE}/Cargo.lock" ]]; then
    # Strip --locked only when Cargo.lock does not exist yet on first local bootstrap.
    FILTERED=()
    for f in "${BUILD_ARGS[@]+"${BUILD_ARGS[@]}"}"; do
      [[ "$f" == "--locked" ]] || FILTERED+=("$f")
    done
    BUILD_ARGS=("${FILTERED[@]+"${FILTERED[@]}"}")
  fi
  (cd "$WASM_CRATE" && cargo build --release ${BUILD_ARGS[@]+"${BUILD_ARGS[@]}"} --target wasm32-wasip2)
  install_copy "${WASM_CRATE}/target/wasm32-wasip2/release/${WASM_PKG//-/_}.wasm" \
    "${PLUGIN_DIR}/plugin.wasm"
fi

python3 - "$ROOT" "$PLUGIN_DIR" <<'PY'
from pathlib import Path
import sys
root, pdir = Path(sys.argv[1]), Path(sys.argv[2])
sys.path.insert(0, str(root / "scripts"))
from desktop_manifest import validate_desktop_manifest
validate_desktop_manifest(pdir, require_wasm=True, check_wasm_file=True)
PY

if [[ "$DO_PACKAGE" -eq 1 ]]; then
  STAGE_TMP="$(mktemp -d)"
  trap 'rm -rf "$STAGE_TMP"' EXIT
  PKG_ROOT="${STAGE_TMP}/${MANIFEST_NAME}"
  stage_common_plugin_files "$PLUGIN_DIR" "$PKG_ROOT"
  create_plugin_archives "$STAGE_TMP" "$MANIFEST_NAME" "$OUT_DIR" "$ARCHIVE_BASE" "1"
fi
