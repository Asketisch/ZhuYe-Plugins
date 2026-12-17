#!/usr/bin/env bash
# Build and/or package plugin-demo WASM components (zhuye-demo-hook.wasm, zhuye-demo-tool.wasm).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
PLUGIN_PACKAGER_LIB_ONLY=1 source "${SCRIPT_DIR}/package_plugin.sh"

DEMO_WASM="${ROOT}/plugins/plugin-demo/wasm/rust"
DEMO_DIR="${ROOT}/plugins/plugin-demo"
OUT_DIR="dist"
CARGO_FLAGS=(--locked)
DO_BUILD=1
DO_PACKAGE=0
DRY_RUN=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --locked) shift ;;
    --offline) CARGO_FLAGS+=(--offline); shift ;;
    --package) DO_PACKAGE=1; shift ;;
    --archive-only) DO_BUILD=0; DO_PACKAGE=1; shift ;;
    --out-dir) OUT_DIR="${2:?--out-dir requires path}"; shift 2 ;;
    --out-dir=*) OUT_DIR="${1#*=}"; shift ;;
    --dry-run) DRY_RUN=1; shift ;;
    -h|--help)
      echo "Usage: $0 [--locked] [--offline] [--package] [--archive-only] [--out-dir <dir>] [--dry-run]"
      exit 0
      ;;
    *) echo "ERROR: unknown argument: $1" >&2; exit 2 ;;
  esac
done

MANIFEST_NAME="$(read_manifest_field "${DEMO_DIR}/plugin.toml" name)"
PLUGIN_VER="$(read_manifest_field "${DEMO_DIR}/plugin.toml" version)"
if [[ "$OUT_DIR" != /* ]]; then
  OUT_DIR="${ROOT}/${OUT_DIR}"
fi
ARCHIVE_BASE="zhuye-plugin-${MANIFEST_NAME}-${PLUGIN_VER}-any"

if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "[dry-run] plugin=plugin-demo (manifest=${MANIFEST_NAME}, version=${PLUGIN_VER}, build_wasm=${DO_BUILD})"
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
  for proj in zhuye-demo-hook zhuye-demo-tool; do
    echo "── Building $proj (wasm32-wasip2) ──"
    (cd "$DEMO_WASM/$proj" && cargo build --release "${CARGO_FLAGS[@]}" --target wasm32-wasip2)
    mkdir -p "${DEMO_DIR}/bin"
    install_copy "$DEMO_WASM/$proj/target/wasm32-wasip2/release/${proj//-/_}.wasm" \
      "${DEMO_DIR}/bin/${proj}.wasm"
  done
fi

if [[ "$DO_PACKAGE" -eq 1 ]]; then
  STAGE_TMP="$(mktemp -d)"
  trap 'rm -rf "$STAGE_TMP"' EXIT
  PKG_ROOT="${STAGE_TMP}/${MANIFEST_NAME}"
  stage_common_plugin_files "$DEMO_DIR" "$PKG_ROOT"
  mkdir -p "${PKG_ROOT}/bin"
  for wasm in zhuye-demo-hook.wasm zhuye-demo-tool.wasm; do
    if [[ ! -f "${DEMO_DIR}/bin/${wasm}" ]]; then
      echo "ERROR: missing WASM artifact: ${DEMO_DIR}/bin/${wasm}" >&2
      exit 1
    fi
    cp "${DEMO_DIR}/bin/${wasm}" "${PKG_ROOT}/bin/${wasm}"
  done
  create_plugin_archives "$STAGE_TMP" "$MANIFEST_NAME" "$OUT_DIR" "$ARCHIVE_BASE" "1"
fi
