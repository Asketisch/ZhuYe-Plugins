#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "${SCRIPT_DIR}/package_plugin.sh" --plugin security-guard --cargo-pkg security-guard --bins zhuye-security-guard-server,zhuye-sec-hook "$@"
