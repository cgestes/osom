#!/usr/bin/env bash
# Build `osom-web` (the browser build of Osom, without Margin or demos) into
# target/osom-web/ so it can be served on the ZeroClaw host via Tailscale.
#
#   scripts/build-osom-web.sh
#   scripts/build-osom-web.sh --agent luc --space home
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}"
out="$target/osom-web"
agent=""
comment_agent="scribe"
space=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --out) out="$2"; shift 2 ;;
    --agent) agent="$2"; shift 2 ;;
    --comment-agent) comment_agent="$2"; shift 2 ;;
    --space) space="$2"; shift 2 ;;
    -h|--help)
      echo "Usage: $0 [--out DIR] [--agent ALIAS] [--comment-agent ALIAS] [--space ID]"
      exit 0
      ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done

bundle="$target/dx/osom-web/release/web/public"
rm -rf "$bundle" "$out"
(cd "$root" && dx bundle --web --release --package osom-web)
[ -f "$bundle/index.html" ] || { echo "No web bundle at $bundle" >&2; exit 1; }

mkdir -p "$out"
cp -R "$bundle/." "$out"

# Optional server-side defaults: the browser reaches the gateway on its own
# origin (`/_zeroclaw`), so `tailscale serve` avoids CORS completely, and reads
# the space from the gateway's `/api/spaces`.
if [ -n "$agent" ] || [ -n "$space" ]; then
  python3 - "$out/config.json" "${agent:-home}" "$comment_agent" "${space:-home}" <<'PY'
import json, sys
path, agent, comment_agent, space = sys.argv[1:5]
with open(path, "w", encoding="utf-8") as f:
    json.dump({
        "space": space,
        "zeroclaw": "/_zeroclaw",
        "agent": agent,
        "comment_agent": comment_agent,
    }, f, indent=2)
    f.write("\n")
PY
fi

echo "$out"
