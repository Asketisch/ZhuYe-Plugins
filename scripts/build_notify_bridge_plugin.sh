#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "${SCRIPT_DIR}/package_plugin.sh" --plugin notify-bridge --cargo-pkg notify-bridge --bins zhuye-notify-bridge-server,zhuye-notify-hook "$@"
