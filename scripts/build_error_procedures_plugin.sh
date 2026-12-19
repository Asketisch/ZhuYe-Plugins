#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "${SCRIPT_DIR}/package_plugin.sh" --plugin error-procedures --cargo-pkg error-procedures --bins zhuye-error-procedures-server,zhuye-proc-hook "$@"
