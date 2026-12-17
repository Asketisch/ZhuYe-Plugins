#!/usr/bin/env bash
# Build and optionally package `memory-distill` (zero-C++ hook + optional local-llm server).
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "$ROOT"

PLUGIN_PACKAGER_LIB_ONLY=1 source "${SCRIPT_DIR}/package_plugin.sh"

PROFILE="release"
ACCEL=""
USE_MOCK=0
STATIC_STDCXX=0
TARGET_OVERRIDE=""
OUT_DIR="dist"
CARGO_FLAGS=()
DO_PACKAGE=0
DRY_RUN=0

while [[ $# -gt 0 ]]; do
  arg="$1"
  case "$arg" in
    --fast) PROFILE="release-fast"; shift ;;
    --locked) CARGO_FLAGS+=(--locked); shift ;;
    --offline) CARGO_FLAGS+=(--offline); shift ;;
    --mock) USE_MOCK=1; shift ;;
    --cpu-only) ACCEL="cpu"; shift ;;
    --metal) ACCEL="metal"; shift ;;
    --cuda) ACCEL="cuda"; shift ;;
    --vulkan) ACCEL="vulkan"; shift ;;
    --static-stdcxx) STATIC_STDCXX=1; shift ;;
    --target) TARGET_OVERRIDE="${2:?--target requires triple}"; shift 2 ;;
    --target=*) TARGET_OVERRIDE="${arg#--target=}"; shift ;;
    --out-dir) OUT_DIR="${2:?--out-dir requires path}"; shift 2 ;;
    --out-dir=*) OUT_DIR="${arg#--out-dir=}"; shift ;;
    --package) DO_PACKAGE=1; shift ;;
    --dry-run) DRY_RUN=1; shift ;;
    -h|--help)
      echo "Usage: $0 [--fast] [--locked] [--mock|--cpu-only|--metal|--cuda|--vulkan] [--static-stdcxx] [--target <triple>] [--out-dir <dir>] [--package] [--dry-run]"
      exit 0
      ;;
    *) echo "ERROR: unknown argument: $arg" >&2; exit 2 ;;
  esac
done

HOST_TRIPLE="$(detect_host_triple)"
TARGET_TRIPLE="${TARGET_OVERRIDE:-$HOST_TRIPLE}"

EXE=""
MAKE_ZIP=0
if [[ "$TARGET_TRIPLE" == *"windows"* ]]; then
  EXE=".exe"
  MAKE_ZIP=1
fi

if [[ "$USE_MOCK" -eq 0 && -z "$ACCEL" ]]; then
  if [[ "$TARGET_TRIPLE" == *"apple-darwin"* && "$TARGET_TRIPLE" == aarch64-* ]]; then
    ACCEL="metal"
  else
    ACCEL="cpu"
  fi
fi

MANIFEST_PATH="${ROOT}/plugins/memory-distill/plugin.toml"
PLUGIN_VER="$(read_manifest_field "$MANIFEST_PATH" version)"
CRATE_VER="$(read_crate_version_for_pkg "$ROOT" memory-distill)"
if [[ "$CRATE_VER" != "$PLUGIN_VER" ]]; then
  echo "ERROR: memory-distill version mismatch: Cargo.toml=${CRATE_VER} != plugin.toml=${PLUGIN_VER}" >&2
  exit 1
fi

if [[ "$OUT_DIR" != /* ]]; then
  OUT_DIR="${ROOT}/${OUT_DIR}"
fi
ARCHIVE_BASE="zhuye-plugin-memory-distill-${PLUGIN_VER}-${TARGET_TRIPLE}"

if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "[dry-run] plugin=memory-distill (version=${PLUGIN_VER})"
  echo "[dry-run] target=${TARGET_TRIPLE} profile=${PROFILE} mode=$([[ "$USE_MOCK" -eq 1 ]] && echo mock || echo "local-llm:${ACCEL}") static_stdcxx=${STATIC_STDCXX}"
  if [[ "$DO_PACKAGE" -eq 1 ]]; then
    echo "[dry-run] archive=${OUT_DIR}/${ARCHIVE_BASE}.tar.gz$( [[ "$MAKE_ZIP" == "1" ]] && echo " + .zip" )"
  fi
  exit 0
fi

if [[ "$USE_MOCK" -eq 0 ]] && ! command -v cmake >/dev/null 2>&1; then
  echo "ERROR: local-llm (llama-cpp-2) requires cmake (pass --mock for degraded protocol build)." >&2
  exit 1
fi

TARGET_ARGS=()
TARGET_DIR_PREFIX=""
if [[ -n "$TARGET_OVERRIDE" ]]; then
  TARGET_ARGS=(--target "$TARGET_OVERRIDE")
  TARGET_DIR_PREFIX="${TARGET_OVERRIDE}/"
fi

if [[ "$TARGET_TRIPLE" == *"apple-darwin"* ]]; then
  export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-11.0}"
  if [[ "$ACCEL" == "cpu" ]]; then
    export GGML_METAL=OFF
  fi
  if [[ "$TARGET_TRIPLE" == x86_64-* && "$HOST_TRIPLE" != "$TARGET_TRIPLE" ]]; then
    export CMAKE_OSX_ARCHITECTURES="${CMAKE_OSX_ARCHITECTURES:-x86_64}"
    export CMAKE_OSX_DEPLOYMENT_TARGET="${CMAKE_OSX_DEPLOYMENT_TARGET:-11.0}"
    SDK_ROOT="$(xcrun --sdk macosx --show-sdk-path 2>/dev/null || true)"
    if [[ -n "$SDK_ROOT" ]]; then
      export BINDGEN_EXTRA_CLANG_ARGS="--target=x86_64-apple-darwin -isysroot $SDK_ROOT ${BINDGEN_EXTRA_CLANG_ARGS:-}"
    else
      export BINDGEN_EXTRA_CLANG_ARGS="--target=x86_64-apple-darwin ${BINDGEN_EXTRA_CLANG_ARGS:-}"
    fi
  fi
fi

echo "── 1/2 Building zhuye-memory-distill-hook (${TARGET_TRIPLE}, no-default-features) ──"
cargo build --profile "$PROFILE" ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"} ${TARGET_ARGS[@]+"${TARGET_ARGS[@]}"} -p memory-distill --no-default-features --bin zhuye-memory-distill-hook

echo "── 2/2 Building zhuye-memory-distill-server (${TARGET_TRIPLE}, mode=$([[ "$USE_MOCK" -eq 1 ]] && echo mock || echo "local-llm:$ACCEL")) ──"
if [[ "$USE_MOCK" -eq 1 ]]; then
  cargo build --profile "$PROFILE" ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"} ${TARGET_ARGS[@]+"${TARGET_ARGS[@]}"} -p memory-distill --no-default-features --bin zhuye-memory-distill-server
else
  FEATURES="local-llm"
  if [[ "$ACCEL" != "cpu" ]]; then
    FEATURES="$FEATURES,$ACCEL"
  fi
  if [[ "$STATIC_STDCXX" -eq 1 ]]; then
    FEATURES="$FEATURES,static-stdcxx"
  fi
  cargo build --profile "$PROFILE" ${CARGO_FLAGS[@]+"${CARGO_FLAGS[@]}"} ${TARGET_ARGS[@]+"${TARGET_ARGS[@]}"} -p memory-distill --features "$FEATURES" --bin zhuye-memory-distill-server
fi

BIN_DEST="${ROOT}/plugins/memory-distill/bin/${TARGET_TRIPLE}"
mkdir -p "$BIN_DEST"
install_copy "${ROOT}/target/${TARGET_DIR_PREFIX}${PROFILE}/zhuye-memory-distill-hook${EXE}" "${BIN_DEST}/zhuye-memory-distill-hook${EXE}"
install_copy "${ROOT}/target/${TARGET_DIR_PREFIX}${PROFILE}/zhuye-memory-distill-server${EXE}" "${BIN_DEST}/zhuye-memory-distill-server${EXE}"

if [[ "$DO_PACKAGE" -eq 1 ]]; then
  STAGE_TMP="$(mktemp -d)"
  trap 'rm -rf "$STAGE_TMP"' EXIT
  PKG_ROOT="${STAGE_TMP}/memory-distill"
  stage_common_plugin_files "${ROOT}/plugins/memory-distill" "$PKG_ROOT"
  mkdir -p "${PKG_ROOT}/bin/${TARGET_TRIPLE}"
  cp "${BIN_DEST}/zhuye-memory-distill-hook${EXE}" "${PKG_ROOT}/bin/${TARGET_TRIPLE}/"
  cp "${BIN_DEST}/zhuye-memory-distill-server${EXE}" "${PKG_ROOT}/bin/${TARGET_TRIPLE}/"
  chmod +x "${PKG_ROOT}/bin/${TARGET_TRIPLE}"/* 2>/dev/null || true
  create_plugin_archives "$STAGE_TMP" "memory-distill" "$OUT_DIR" "$ARCHIVE_BASE" "$MAKE_ZIP"
fi
