#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec "${SCRIPT_DIR}/package_plugin.sh" --plugin repo-pack --cargo-pkg repo-pack --bins zhuye-repo-pack-server "$@"
