#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "${SCRIPT_DIR}/package_plugin.sh" --plugin git-tools --cargo-pkg git-tools --bins zhuye-git-tools-server,zhuye-cp-hook "$@"
