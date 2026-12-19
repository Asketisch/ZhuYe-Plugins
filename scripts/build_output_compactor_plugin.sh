#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "${SCRIPT_DIR}/package_plugin.sh" --plugin output-compactor --cargo-pkg output-compactor --bins zhuye-output-compactor-server,zhuye-compact-hook "$@"
