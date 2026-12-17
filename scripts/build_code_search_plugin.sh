#!/usr/bin/env bash
# Build and optionally package `code-search` (optionally bundling coidx binaries via --coidx-bin-dir).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
PLUGIN_PACKAGER_LIB_ONLY=1 source "${SCRIPT_DIR}/package_plugin.sh"

COIDX_BIN_DIR=""
TARGET=""
PASS_ARGS=()

while [[ $# -gt 0 ]]; do
  case "$1" in
    --coidx-bin-dir) COIDX_BIN_DIR="${2:?--coidx-bin-dir requires path}"; shift 2 ;;
    --coidx-bin-dir=*) COIDX_BIN_DIR="${1#*=}"; shift ;;
    --target) TARGET="${2:?--target requires triple}"; PASS_ARGS+=("$1" "$2"); shift 2 ;;
    --target=*) TARGET="${1#*=}"; PASS_ARGS+=("$1"); shift ;;
    *) PASS_ARGS+=("$1"); shift ;;
  esac
done

if [[ -n "$COIDX_BIN_DIR" ]]; then
  if [[ ! -d "$COIDX_BIN_DIR" ]]; then
    echo "ERROR: --coidx-bin-dir not found: ${COIDX_BIN_DIR}" >&2
    exit 1
  fi
  TARGET="${TARGET:-$(detect_host_triple)}"
  EXE_SUFFIX=""
  [[ "$TARGET" == *-windows-* ]] && EXE_SUFFIX=".exe"
  DEST_DIR="${ROOT}/plugins/code-search/bin/${TARGET}"
  mkdir -p "$DEST_DIR"
  [[ -f "${COIDX_BIN_DIR}/coidx-mcp-server${EXE_SUFFIX}" ]] || {
    echo "ERROR: missing coidx-mcp-server${EXE_SUFFIX} in ${COIDX_BIN_DIR}" >&2
    exit 1
  }
  for bin in coidx-mcp-server coidx-build-index; do
    src="${COIDX_BIN_DIR}/${bin}${EXE_SUFFIX}"
    if [[ -f "$src" ]]; then
      install_copy "$src" "${DEST_DIR}/${bin}${EXE_SUFFIX}"
    fi
  done
fi

exec "${SCRIPT_DIR}/package_plugin.sh" --plugin code-search --cargo-pkg code-search --bins zhuye-code-search-server ${PASS_ARGS[@]+"${PASS_ARGS[@]}"}
