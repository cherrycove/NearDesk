#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
mode="${1:-dev}"
case "$mode" in
  dev)
    echo 'Local URL: http://127.0.0.1:3340 (use the LAN address on other machines)'
    if command -v iroh-relay >/dev/null; then
      exec iroh-relay --dev --config-path "$PWD/relay.dev.toml"
    fi
    ;;
  prod) ;; # Certificate paths are inside the container
  *) echo 'Usage: start-local-relay.sh [dev|prod]' >&2; exit 2 ;;
esac
exec docker compose --profile "$mode" up -d
