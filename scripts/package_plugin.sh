#!/usr/bin/env bash
# ── scripts/package_plugin.sh ───────────────────────────────────────────────────
# Unified builder, multi-arch stager (plugins/<name>/bin/<triple>/), and release
# packager for ZhuYe-Plugins.
#
# Also provides reusable bash helpers (`PLUGIN_PACKAGER_LIB_ONLY=1 source ...`)
# for memory-distill and plugin-demo packagers so archive/checksum logic lives in
# one place.
#
# Usage:
#   ./scripts/package_plugin.sh --plugin <dir> --cargo-pkg <pkg> --bins <b1[,b2]> [options]
#
# Options:
#   --plugin <dir>          Plugin directory under plugins/ (e.g. kms, remote-connect)
#   --cargo-pkg <pkg>       Cargo package name (defaults to --plugin)
#   --bins <b1,b2>          Comma-separated binary names to build & package
#   --features <f1,f2>      Optional Cargo features
#   --archive-name <name>   Archive top-dir & filename slug (defaults to manifest name)
#   --target <triple>       Target Rust triple (defaults to host rustc triple)
#   --from-target-dir <dir> Reuse prebuilt binaries in <dir> instead of invoking cargo
#   --out-dir <dir>         Output directory for release archives (default: dist)
#   --fast                  Build with Cargo profile `release-fast`
#   --locked                Pass `--locked` to cargo build
#   --offline               Pass `--offline` to cargo build
#   --package               Build release archives (.tar.gz + Windows .zip) & checksums
#   --archive-only          Skip cargo build and package from plugins/<dir>/bin/<triple>/
#   --dry-run               Validate manifest/crate versions and print planned actions
#   -h, --help              Show this help
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

detect_host_triple() {
  local triple=""
  if command -v rustc >/dev/null 2>&1; then
    triple="$(rustc -vV 2>/dev/null | sed -n 's/^host: //p' || true)"
  fi
  if [[ -n "$triple" ]]; then
    echo "$triple"
    return 0
  fi
  case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) echo "aarch64-apple-darwin" ;;
    Darwin-x86_64) echo "x86_64-apple-darwin" ;;
    Linux-x86_64) echo "x86_64-unknown-linux-gnu" ;;
    Linux-aarch64|Linux-arm64) echo "aarch64-unknown-linux-gnu" ;;
    MINGW*-x86_64|MSYS*-x86_64|CYGWIN*-x86_64) echo "x86_64-pc-windows-msvc" ;;
    MINGW*-arm64|MSYS*-arm64|CYGWIN*-arm64|Windows_NT-ARM64) echo "aarch64-pc-windows-msvc" ;;
    *)
      echo "ERROR: cannot infer host target triple; pass --target <triple>" >&2
      return 1
      ;;
  esac
}

# Atomic copy so macOS ad-hoc code signatures on running binaries are never invalidated in-place.
install_copy() {
  local src="$1" dst="$2"
  cp "$src" "$dst.tmp.install.$$"
  chmod +x "$dst.tmp.install.$$" 2>/dev/null || true
  mv -f "$dst.tmp.install.$$" "$dst"
}

write_sha256_sidecar() {
  local file="$1"
  local dir base digest
  dir="$(cd "$(dirname "$file")" && pwd)"
  base="$(basename "$file")"
  if command -v sha256sum >/dev/null 2>&1; then
    digest="$(cd "$dir" && sha256sum "$base" | awk '{print $1}')"
  elif command -v shasum >/dev/null 2>&1; then
    digest="$(cd "$dir" && shasum -a 256 "$base" | awk '{print $1}')"
  elif command -v python3 >/dev/null 2>&1; then
    digest="$(python3 -c 'import hashlib, sys; print(hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest())' "$file")"
  else
    echo "ERROR: no sha256 tool available (sha256sum / shasum / python3)" >&2
    return 1
  fi
  printf '%s  %s\n' "$digest" "$base" > "${dir}/${base}.sha256"
  upsert_sha256sums "$dir" "$base" "$digest"
}

upsert_sha256sums() {
  local out_dir="$1" filename="$2" digest="$3"
  python3 - "$out_dir" "$filename" "$digest" <<'PY'
from pathlib import Path
import sys

out_dir, filename, digest = Path(sys.argv[1]), sys.argv[2], sys.argv[3]
sums_path = out_dir / "SHA256SUMS.txt"
entries: dict[str, str] = {}
if sums_path.is_file():
    for line in sums_path.read_text(encoding="utf-8").splitlines():
        parts = line.strip().split(None, 1)
        if len(parts) == 2:
            entries[parts[1].lstrip("*")] = parts[0]
entries[filename] = digest
lines = [f"{entries[k]}  {k}" for k in sorted(entries)]
tmp = out_dir / f".SHA256SUMS.txt.tmp"
tmp.write_text("\n".join(lines) + "\n", encoding="utf-8")
tmp.replace(sums_path)
PY
}

read_manifest_field() {
  local manifest_path="$1" key="$2"
  python3 - "$manifest_path" "$key" <<'PY'
import sys, tomllib
from pathlib import Path
data = tomllib.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
val = data.get(sys.argv[2], "")
if not isinstance(val, str) or not val.strip():
    raise SystemExit(f"missing/empty {sys.argv[2]} in {sys.argv[1]}")
print(val.strip())
PY
}

read_crate_version_for_pkg() {
  local root_dir="$1" pkg_name="$2"
  python3 - "$root_dir" "$pkg_name" <<'PY'
from pathlib import Path
import sys, tomllib
root = Path(sys.argv[1])
pkg = sys.argv[2]
for manifest in sorted((root / "crates").glob("*/Cargo.toml")):
    data = tomllib.loads(manifest.read_text(encoding="utf-8"))
    if data.get("package", {}).get("name") == pkg:
        ver = data.get("package", {}).get("version", "")
        if not isinstance(ver, str) or not ver.strip():
            raise SystemExit(f"missing explicit version in {manifest}")
        print(ver.strip())
        sys.exit(0)
raise SystemExit(f"cargo package {pkg!r} not found under {root / 'crates'}")
PY
}

stage_common_plugin_files() {
  local src_dir="$1" stage_pkg_dir="$2"
  mkdir -p "$stage_pkg_dir"
  cp "$src_dir/plugin.toml" "$stage_pkg_dir/"
  for optional_file in .mcp.json README.md README.en.md LICENSE desktop.toml plugin.wasm plugin.wasm.sig.json; do
    if [[ -f "$src_dir/$optional_file" ]]; then
      cp "$src_dir/$optional_file" "$stage_pkg_dir/"
    fi
  done
  for optional_dir in commands skills agents hooks servers assets themes locales; do
    if [[ -d "$src_dir/$optional_dir" ]]; then
      cp -R "$src_dir/$optional_dir" "$stage_pkg_dir/"
    fi
  done
}

create_plugin_archives() {
  local stage_parent="$1" top_name="$2" out_dir="$3" archive_base="$4" make_zip="$5"
  mkdir -p "$out_dir"
  local out_tgz="${out_dir}/${archive_base}.tar.gz"
  tar -C "$stage_parent" -czf "$out_tgz" "$top_name"
  write_sha256_sidecar "$out_tgz"
  echo "[package_plugin] wrote $out_tgz"

  if [[ "$make_zip" == "1" ]]; then
    local out_zip="${out_dir}/${archive_base}.zip"
    (
      cd "$stage_parent"
      python3 -c "import shutil, sys; shutil.make_archive(sys.argv[1], 'zip', '.', sys.argv[2])" "${out_zip%.zip}" "$top_name"
    )
    write_sha256_sidecar "$out_zip"
    echo "[package_plugin] wrote $out_zip"
  fi
}

if [[ "${PLUGIN_PACKAGER_LIB_ONLY:-0}" == "1" ]]; then
  return 0 2>/dev/null || exit 0
fi

PLUGIN_DIR=""
CARGO_PKG=""
BINS_CSV=""
FEATURES=""
ARCHIVE_NAME=""
TARGET_OVERRIDE=""
FROM_TARGET_DIR=""
OUT_DIR="dist"
PROFILE="release"
CARGO_FLAGS=()
DO_PACKAGE=0
ARCHIVE_ONLY=0
DRY_RUN=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --plugin) PLUGIN_DIR="${2:?--plugin requires value}"; shift 2 ;;
    --plugin=*) PLUGIN_DIR="${1#*=}"; shift ;;
    --cargo-pkg) CARGO_PKG="${2:?--cargo-pkg requires value}"; shift 2 ;;
    --cargo-pkg=*) CARGO_PKG="${1#*=}"; shift ;;
    --bins) BINS_CSV="${2:?--bins requires value}"; shift 2 ;;
    --bins=*) BINS_CSV="${1#*=}"; shift ;;
    --features) FEATURES="${2:?--features requires value}"; shift 2 ;;
    --features=*) FEATURES="${1#*=}"; shift ;;
    --archive-name) ARCHIVE_NAME="${2:?--archive-name requires value}"; shift 2 ;;
    --archive-name=*) ARCHIVE_NAME="${1#*=}"; shift ;;
    --target) TARGET_OVERRIDE="${2:?--target requires value}"; shift 2 ;;
    --target=*) TARGET_OVERRIDE="${1#*=}"; shift ;;
    --from-target-dir) FROM_TARGET_DIR="${2:?--from-target-dir requires value}"; shift 2 ;;
    --from-target-dir=*) FROM_TARGET_DIR="${1#*=}"; shift ;;
    --out-dir) OUT_DIR="${2:?--out-dir requires value}"; shift 2 ;;
    --out-dir=*) OUT_DIR="${1#*=}"; shift ;;
    --fast) PROFILE="release-fast"; shift ;;
    --locked) CARGO_FLAGS+=(--locked); shift ;;
    --offline) CARGO_FLAGS+=(--offline); shift ;;
    --package) DO_PACKAGE=1; shift ;;
    --archive-only) ARCHIVE_ONLY=1; DO_PACKAGE=1; shift ;;
    --dry-run) DRY_RUN=1; shift ;;
    -h|--help) sed -n '1,28p' "$0"; exit 0 ;;
    *)
      echo "ERROR: unknown argument: $1" >&2
      exit 2
      ;;
  esac
done

if [[ -z "$PLUGIN_DIR" || -z "$BINS_CSV" ]]; then
  echo "ERROR: --plugin and --bins are required" >&2
  exit 2
fi

SRC_PLUGIN_DIR="${ROOT}/plugins/${PLUGIN_DIR}"
MANIFEST_PATH="${SRC_PLUGIN_DIR}/plugin.toml"
if [[ ! -f "$MANIFEST_PATH" ]]; then
  echo "ERROR: plugin manifest not found: ${MANIFEST_PATH}" >&2
  exit 1
fi

MANIFEST_NAME="$(read_manifest_field "$MANIFEST_PATH" name)"
PLUGIN_VER="$(read_manifest_field "$MANIFEST_PATH" version)"
ARCHIVE_SLUG="${ARCHIVE_NAME:-$MANIFEST_NAME}"
CARGO_PKG="${CARGO_PKG:-$PLUGIN_DIR}"
CRATE_VER="$(read_crate_version_for_pkg "$ROOT" "$CARGO_PKG")"
if [[ "$CRATE_VER" != "$PLUGIN_VER" ]]; then
  echo "ERROR: version mismatch for ${PLUGIN_DIR}: Cargo.toml (${CARGO_PKG})=${CRATE_VER} != ${MANIFEST_PATH}=${PLUGIN_VER}" >&2
  exit 1
fi

TARGET_TRIPLE="${TARGET_OVERRIDE:-$(detect_host_triple)}"
EXE=""
MAKE_ZIP=0
if [[ "$TARGET_TRIPLE" == *windows* ]]; then
  EXE=".exe"
  MAKE_ZIP=1
fi

if [[ "$OUT_DIR" != /* ]]; then
  OUT_DIR="${ROOT}/${OUT_DIR}"
fi

IFS=',' read -r -a BINS_ARR <<< "$BINS_CSV"
ARCHIVE_BASE="zhuye-plugin-${ARCHIVE_SLUG}-${PLUGIN_VER}-${TARGET_TRIPLE}"

if [[ "$DRY_RUN" -eq 1 ]]; then
  echo "[dry-run] plugin=${PLUGIN_DIR} (manifest=${MANIFEST_NAME}, version=${PLUGIN_VER})"
  echo "[dry-run] cargo_pkg=${CARGO_PKG} features=${FEATURES:-<none>} profile=${PROFILE} target=${TARGET_TRIPLE}"
  echo "[dry-run] bins=${BINS_CSV}"
  echo "[dry-run] stage_dir=plugins/${PLUGIN_DIR}/bin/${TARGET_TRIPLE}/"
  if [[ "$DO_PACKAGE" -eq 1 ]]; then
    echo "[dry-run] archive=${OUT_DIR}/${ARCHIVE_BASE}.tar.gz$( [[ "$MAKE_ZIP" == "1" ]] && echo " + .zip" )"
  fi
  exit 0
fi

cd "$ROOT"

BIN_SRC_DIR=""
if [[ "$ARCHIVE_ONLY" -eq 1 ]]; then
  BIN_SRC_DIR="${SRC_PLUGIN_DIR}/bin/${TARGET_TRIPLE}"
else
  if [[ -n "$FROM_TARGET_DIR" ]]; then
    if [[ "$FROM_TARGET_DIR" != /* ]]; then
      FROM_TARGET_DIR="${ROOT}/${FROM_TARGET_DIR}"
    fi
    BIN_SRC_DIR="$FROM_TARGET_DIR"
  else
    CARGO_CMD=(cargo build --profile "$PROFILE" -p "$CARGO_PKG")
    if [[ ${#CARGO_FLAGS[@]} -gt 0 ]]; then
      CARGO_CMD+=("${CARGO_FLAGS[@]}")
    fi
    if [[ -n "$TARGET_OVERRIDE" ]]; then
      CARGO_CMD+=(--target "$TARGET_TRIPLE")
    fi
    if [[ -n "$FEATURES" ]]; then
      CARGO_CMD+=(--features "$FEATURES")
    fi
    for b in "${BINS_ARR[@]}"; do
      CARGO_CMD+=(--bin "$b")
    done
    echo "[package_plugin] ${CARGO_CMD[*]}"
    "${CARGO_CMD[@]}"

    if [[ -n "$TARGET_OVERRIDE" ]]; then
      BIN_SRC_DIR="${ROOT}/target/${TARGET_TRIPLE}/${PROFILE}"
    else
      BIN_SRC_DIR="${ROOT}/target/${PROFILE}"
    fi
  fi

  DEST_BIN_DIR="${SRC_PLUGIN_DIR}/bin/${TARGET_TRIPLE}"
  mkdir -p "$DEST_BIN_DIR"
  for b in "${BINS_ARR[@]}"; do
    src_bin="${BIN_SRC_DIR}/${b}${EXE}"
    if [[ ! -f "$src_bin" ]]; then
      echo "ERROR: built binary not found: ${src_bin}" >&2
      exit 1
    fi
    install_copy "$src_bin" "${DEST_BIN_DIR}/${b}${EXE}"
  done
  BIN_SRC_DIR="$DEST_BIN_DIR"
  echo "[package_plugin] staged binaries into plugins/${PLUGIN_DIR}/bin/${TARGET_TRIPLE}/"
fi

if [[ "$DO_PACKAGE" -eq 1 ]]; then
  STAGE_TMP="$(mktemp -d)"
  trap 'rm -rf "$STAGE_TMP"' EXIT
  PKG_ROOT="${STAGE_TMP}/${ARCHIVE_SLUG}"
  stage_common_plugin_files "$SRC_PLUGIN_DIR" "$PKG_ROOT"
  mkdir -p "${PKG_ROOT}/bin/${TARGET_TRIPLE}"
  for b in "${BINS_ARR[@]}"; do
    src_bin="${BIN_SRC_DIR}/${b}${EXE}"
    if [[ ! -f "$src_bin" ]]; then
      echo "ERROR: missing binary for archive: ${src_bin}" >&2
      exit 1
    fi
    cp "$src_bin" "${PKG_ROOT}/bin/${TARGET_TRIPLE}/${b}${EXE}"
    chmod +x "${PKG_ROOT}/bin/${TARGET_TRIPLE}/${b}${EXE}" 2>/dev/null || true
  done
  create_plugin_archives "$STAGE_TMP" "$ARCHIVE_SLUG" "$OUT_DIR" "$ARCHIVE_BASE" "$MAKE_ZIP"
fi
