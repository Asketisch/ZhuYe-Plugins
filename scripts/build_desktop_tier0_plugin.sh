#!/usr/bin/env bash
# Validate and package a Tier 0 declarative desktop plugin (`desktop.toml` + themes/locales, no WASM/binaries).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
PLUGIN_PACKAGER_LIB_ONLY=1 source "${SCRIPT_DIR}/package_plugin.sh"

PLUGIN_DIR_NAME=""
OUT_DIR="dist"
DO_PACKAGE=0
DRY_RUN=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --plugin) PLUGIN_DIR_NAME="${2:?--plugin requires name}"; shift 2 ;;
    --plugin=*) PLUGIN_DIR_NAME="${1#*=}"; shift ;;
    --locked|--offline|--archive-only) shift ;;
    --out-dir) OUT_DIR="${2:?--out-dir requires path}"; shift 2 ;;
    --out-dir=*) OUT_DIR="${1#*=}"; shift ;;
    --package) DO_PACKAGE=1; shift ;;
    --dry-run) DRY_RUN=1; shift ;;
    -h|--help)
      echo "Usage: $0 --plugin <dir> [--package] [--out-dir <dir>] [--dry-run]"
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
MANIFEST_NAME="$(read_manifest_field "${PLUGIN_DIR}/plugin.toml" name)"
PLUGIN_VER="$(read_manifest_field "${PLUGIN_DIR}/plugin.toml" version)"
if [[ "$OUT_DIR" != /* ]]; then
  OUT_DIR="${ROOT}/${OUT_DIR}"
fi
ARCHIVE_BASE="zhuye-plugin-${MANIFEST_NAME}-${PLUGIN_VER}-any"

python3 - "$ROOT" "$PLUGIN_DIR" <<'PY'
from pathlib import Path
import sys
root, pdir = Path(sys.argv[1]), Path(sys.argv[2])
sys.path.insert(0, str(root / "scripts"))
from desktop_manifest import validate_desktop_manifest
validate_desktop_manifest(pdir, require_wasm=False, forbid_wasm=True)
PY

if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "[dry-run] plugin=${PLUGIN_DIR_NAME} (manifest=${MANIFEST_NAME}, version=${PLUGIN_VER}, tier=desktop-tier0)"
  if [[ "$DO_PACKAGE" -eq 1 ]]; then
    echo "[dry-run] archive=${OUT_DIR}/${ARCHIVE_BASE}.tar.gz + .zip"
  fi
  exit 0
fi

if [[ "$DO_PACKAGE" -eq 1 ]]; then
  STAGE_TMP="$(mktemp -d)"
  trap 'rm -rf "$STAGE_TMP"' EXIT
  PKG_ROOT="${STAGE_TMP}/${MANIFEST_NAME}"
  stage_common_plugin_files "$PLUGIN_DIR" "$PKG_ROOT"
  create_plugin_archives "$STAGE_TMP" "$MANIFEST_NAME" "$OUT_DIR" "$ARCHIVE_BASE" "1"
fi
