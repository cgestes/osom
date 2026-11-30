#!/usr/bin/env bash
# Build `osom-web` (the browser build of Osom, without Margin or demos) into
# target/osom-web/ so it can be served on the ZeroClaw host via Tailscale.
#
#   scripts/build-osom-web.sh
#   scripts/build-osom-web.sh --agent luc --space home
#   scripts/build-osom-web.sh --check   # only get what the build needs
#
# It needs Rust's wasm32-unknown-unknown target, added with rustup when
# missing, and the Dioxus CLI at the revision Cargo.lock pins: the dx on PATH
# when it is that one, else one built once from the same pinned source
# (scripts/lib/dx.sh).
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}"
out="$target/osom-web"
agent=""
comment_agent="scribe"
space=""
check_only=0

while [ "$#" -gt 0 ]; do
  case "$1" in
    --out) out="$2"; shift 2 ;;
    --agent) agent="$2"; shift 2 ;;
    --comment-agent) comment_agent="$2"; shift 2 ;;
    --space) space="$2"; shift 2 ;;
    --check) check_only=1; shift ;;
    -h|--help)
      echo "Usage: $0 [--out DIR] [--agent ALIAS] [--comment-agent ALIAS] [--space ID] [--check]"
      exit 0
      ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done

# What the build needs, before any work.
wasm_target() {
  [ -d "$(cd "$root" && rustc --print sysroot 2>/dev/null)/lib/rustlib/wasm32-unknown-unknown" ]
}
if ! wasm_target; then
  if command -v rustup >/dev/null 2>&1; then
    (cd "$root" && rustup target add wasm32-unknown-unknown)
  fi
  wasm_target || {
    echo "osom-web needs Rust's wasm32-unknown-unknown target: rustup target add wasm32-unknown-unknown" >&2
    exit 1
  }
fi
# shellcheck source=lib/dx.sh
. "$root/scripts/lib/dx.sh"
dx="$(osom_dx "$root")"
[ "$check_only" -eq 0 ] || exit 0

bundle="$target/dx/osom-web/release/web/public"
rm -rf "$bundle" "$out"
(cd "$root" && "$dx" bundle --web --release --package osom-web)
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
