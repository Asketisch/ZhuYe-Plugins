#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "${SCRIPT_DIR}/package_plugin.sh" --plugin computer-use --cargo-pkg computer-use --bins zhuye-computer-use-server --features real "$@"
