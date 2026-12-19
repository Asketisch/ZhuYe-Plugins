#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "${SCRIPT_DIR}/package_plugin.sh" --plugin session-scope --cargo-pkg session-scope --bins zhuye-session-scope-server,zhuye-scope-hook "$@"
