#!/usr/bin/env bash
# Put osom-server on the tailnet over Tailscale Serve (tailnet only, never
# Funnel). osom-server serves osom-web, the spaces and ZeroClaw's client API
# on one origin, so the browser and the Mac app need one address and no CORS.
#
# osom-server does this itself when it starts (`[tailscale] https_port` in
# server.toml). This script is for a server started with that set to 0 or
# with --no-tailscale. Run it on the machine where osom-server runs:
#   scripts/serve-osom-web.sh
#
# Options:
#   OSOM_HTTPS_PORT=8444              Tailscale Serve HTTPS port (default: 8444)
#   OSOM_SERVER=http://127.0.0.1:8445 osom-server's `listen` address
set -euo pipefail

port="${OSOM_HTTPS_PORT:-8444}"
server="${OSOM_SERVER:-http://127.0.0.1:8445}"

if ! curl -fsS -o /dev/null "$server/_osom/health"; then
  echo "osom-server is not answering at $server (start it, or set OSOM_SERVER)." >&2
  exit 1
fi

# One mapping. An older setup mapped `/_zeroclaw` to ZeroClaw and `/` to a
# folder; `--set-path=/` replaces the folder, and osom-server answers
# `/_zeroclaw` itself, so drop that mapping too.
tailscale serve --https="$port" --set-path=/_zeroclaw off 2>/dev/null || true
tailscale serve --bg --https="$port" --set-path=/ "$server"

echo "Osom is now served over your tailnet on HTTPS port $port."
tailscale serve status
