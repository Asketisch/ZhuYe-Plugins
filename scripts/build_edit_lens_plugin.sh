#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "${SCRIPT_DIR}/package_plugin.sh" --plugin edit-lens --cargo-pkg edit-lens --bins zhuye-edit-lens-server,zhuye-lens-hook "$@"
