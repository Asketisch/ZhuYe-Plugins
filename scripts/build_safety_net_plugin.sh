#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "${SCRIPT_DIR}/package_plugin.sh" --plugin safety-net --cargo-pkg safety-net --bins zhuye-safety-net-server,zhuye-safety-hook "$@"
