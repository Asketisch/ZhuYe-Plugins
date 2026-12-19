#!/usr/bin/env bash
# Layered test entrypoint mirroring ZhuYe / ZhuYe-Desktop `tests/run_all.sh`.
# Usage: ./tests/run_all.sh [static|unit|e2e|archive|host ...]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RESULT_DIR="${RESULT_DIR:-${ROOT}/.test-results}"
STRICT="${GATE_STRICT:-0}"
mkdir -p "$RESULT_DIR"

if [[ $# -eq 0 ]]; then
  SUITES=(static unit e2e)
else
  SUITES=("$@")
fi

# Reject unknown or duplicate suite names.
SEEN=" "
for s in "${SUITES[@]}"; do
  case "$s" in
    static|unit|e2e|archive|host) ;;
    *) echo "ERROR: unknown suite '$s' (expected: static|unit|e2e|archive|host)" >&2; exit 2 ;;
  esac
  if [[ "$SEEN" == *" $s "* ]]; then
    echo "ERROR: duplicate suite '$s'" >&2
    exit 2
  fi
  SEEN+="$s "
done

LOCK_DIR="${RESULT_DIR}/.run-all.lock"
if ! mkdir "$LOCK_DIR" 2>/dev/null; then
  echo "ERROR: another tests/run_all.sh holds lock ${LOCK_DIR}" >&2
  exit 2
fi
trap 'rmdir "$LOCK_DIR" 2>/dev/null || true' EXIT

rm -f "${RESULT_DIR}/"*.status "${RESULT_DIR}/"*.cases

write_status() {
  local suite="$1" status="$2" passed="$3" failed="$4" skipped="$5" note="${6:-}"
  local upper
  upper="$(printf '%s' "$status" | tr '[:lower:]' '[:upper:]')"
  printf '%s\t%s\t%s\n' "$upper" "$suite" "$note" > "${RESULT_DIR}/${suite}.cases"
  cat > "${RESULT_DIR}/${suite}.status" <<EOF
suite=${suite}
passed=${passed}
failed=${failed}
skipped=${skipped}
status=${status}
EOF
}

OVERALL=0

for s in "${SUITES[@]}"; do
  echo "=== Suite: ${s} ==="
  case "$s" in
    static)
      if python3 "${ROOT}/scripts/sync_catalog.py" --check \
        && python3 "${ROOT}/tests/e2e/check_coverage.py" $( [[ "$STRICT" == "1" ]] && echo "--strict" ) \
        && python3 -m unittest discover -s "${ROOT}/tests" -v; then
        write_status static pass 3 0 0 "catalog+coverage+unittest"
      else
        write_status static fail 0 1 0 "static checks failed"
        OVERALL=1
      fi
      ;;
    unit)
      LOG="${RESULT_DIR}/cargo-test.log"
      set +e
      cargo test --workspace --locked 2>&1 | tee "$LOG"
      RC=${PIPESTATUS[0]}
      set -e
      if [[ "$RC" -eq 0 ]] && python3 "${ROOT}/tests/e2e/check_ignored.py" --log "$LOG" $( [[ "$STRICT" == "1" ]] && echo "--strict" ); then
        write_status unit pass 1 0 0 "cargo test + ignore audit"
      else
        write_status unit fail 0 1 0 "cargo test rc=${RC} or unexpected ignore"
        OVERALL=1
      fi
      ;;
    e2e)
      cargo build --workspace --bins --locked
      E2E_ARGS=(--all --from-target-dir "${ROOT}/target/debug" --jobs "${ZHUYE_E2E_JOBS:-4}" --report-dir "$RESULT_DIR" --junit "${RESULT_DIR}/e2e-junit.xml")
      if [[ "$STRICT" == "1" ]]; then
        E2E_ARGS+=(--strict)
      fi
      if python3 "${ROOT}/tests/e2e/run.py" "${E2E_ARGS[@]}"; then
        :
      else
        OVERALL=1
      fi
      ;;
    archive)
      ARCHIVE_DIR="${RESULT_DIR}/archive-smoke"
      mkdir -p "$ARCHIVE_DIR"
      if [[ -n "${ZHUYE_ARCHIVE_PLUGINS:-}" ]]; then
        PLUGINS="${ZHUYE_ARCHIVE_PLUGINS}"
      else
        PLUGINS="kms plugin-demo remote-connect"
      fi
      A_PASS=0; A_FAIL=0
      for p in $PLUGINS; do
        local_out="${ARCHIVE_DIR}/${p}"
        rm -rf "$local_out"
        mkdir -p "$local_out"
        "${ROOT}/scripts/build_plugin.sh" --plugin "$p" --fast --locked --package --out-dir "$local_out"
        ARC="$(find "$local_out" -maxdepth 1 -name 'zhuye-plugin-*.tar.gz' | head -n 1)"
        if [[ -n "$ARC" ]] && python3 "${ROOT}/tests/e2e/verify_archive.py" --plugin "$p" --archive "$ARC" $( [[ "$STRICT" == "1" ]] && echo "--strict" ); then
          A_PASS=$((A_PASS + 1))
        else
          A_FAIL=$((A_FAIL + 1))
          OVERALL=1
        fi
      done
      if [[ "$A_FAIL" -eq 0 ]]; then
        write_status archive pass "$A_PASS" 0 0 "$PLUGINS"
      else
        write_status archive fail "$A_PASS" "$A_FAIL" 0 "$PLUGINS"
      fi
      ;;
    host)
      if python3 "${ROOT}/tests/e2e/host_smoke.py"; then
        write_status host pass 1 0 0 "optional host smoke"
      else
        write_status host fail 0 1 0 "host smoke failed"
        OVERALL=1
      fi
      ;;
  esac
done

# Emit release-review.md summary
HEAD_SHA="$(git -C "$ROOT" rev-parse --short HEAD 2>/dev/null || echo unknown)"
BRANCH="$(git -C "$ROOT" rev-parse --abbrev-ref HEAD 2>/dev/null || echo unknown)"
DIRTY="$(git -C "$ROOT" status --porcelain 2>/dev/null | wc -l | tr -d ' ')"
VERDICT="GO (recommended for release)"
[[ "$OVERALL" -ne 0 ]] && VERDICT="NO-GO (do not release until failures are resolved)"

{
  echo "# ZhuYe-Plugins Release Review"
  echo
  echo "- **HEAD**: \`${HEAD_SHA}\` (\`${BRANCH}\`, dirty files: ${DIRTY})"
  echo "- **Strict mode**: \`GATE_STRICT=${STRICT}\`"
  echo "- **Verdict**: **${VERDICT}**"
  echo
  echo "| Suite | Status | Passed | Failed | Skipped |"
  echo "|---|---|---|---|---|"
  for st in "${RESULT_DIR}/"*.status; do
    [[ -f "$st" ]] || continue
    suite="$(sed -n 's/^suite=//p' "$st")"
    status="$(sed -n 's/^status=//p' "$st")"
    passed="$(sed -n 's/^passed=//p' "$st")"
    failed="$(sed -n 's/^failed=//p' "$st")"
    skipped="$(sed -n 's/^skipped=//p' "$st")"
    echo "| \`${suite}\` | \`${status}\` | ${passed} | ${failed} | ${skipped} |"
  done
} > "${RESULT_DIR}/release-review.md"

echo
cat "${RESULT_DIR}/release-review.md"
exit "$OVERALL"
