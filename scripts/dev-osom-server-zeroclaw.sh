#!/usr/bin/env bash
# Run a local, isolated Osom stack for development: osom-server, which serves
# the spaces and starts a minimal ZeroClaw (agent-runtime, gateway,
# plugins-wasm-cranelift; no channels or SaaS tools).
#
# Everything lives in one dev folder (default ~/.local/state/osom-zeroclaw-dev):
#   zeroclaw/       the server side: ZeroClaw's config, data and agent
#                   workspaces (the spaces' git repositories), and in
#                   zeroclaw/osom/ osom-server's settings and device token,
#                   as ~/.zeroclaw/osom/ outside development
#   osom/           the Osom app: its config, dev token and offline copies
# ~/.zeroclaw and ~/.config/osom are never touched.
#
# Usage:
#   scripts/dev-osom-server-zeroclaw.sh                    # seed (if new) and run
#   scripts/dev-osom-server-zeroclaw.sh --reset            # wipe the dev folder, re-seed, run
#   scripts/dev-osom-server-zeroclaw.sh --seed-only        # seed without starting
#   scripts/dev-osom-server-zeroclaw.sh --port 18790       # ZeroClaw's port (default 18789)
#   scripts/dev-osom-server-zeroclaw.sh --server-port N    # osom-server's port (default 18845)
#   scripts/dev-osom-server-zeroclaw.sh --dir DIR          # dev folder
#   scripts/dev-osom-server-zeroclaw.sh --zeroclaw-src DIR # ZeroClaw checkout to build
#   scripts/dev-osom-server-zeroclaw.sh --zeroclaw-bin BIN # a zeroclaw binary instead
#
# ZeroClaw is a minimal debug build of a checkout of the fork's main:
# --zeroclaw-src, else $ZEROCLAW_SRC, else ~/src/osom/zeroclaw. Set
# ZEROCLAW_SRC in your shell profile on a machine whose checkout is
# elsewhere. --zeroclaw-bin (or $ZEROCLAW_BIN) skips the build.
# Its agents get this checkout's skills (skills/osom-space) through the
# `osom` skill bundle, reinstalled when they change. A dev folder seeded
# before the bundle existed needs --reset to get it.
# Then, in another terminal: scripts/dev-osom
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

DEV_DIR="${ZEROCLAW_DEV_DIR:-${XDG_STATE_HOME:-$HOME/.local/state}/osom-zeroclaw-dev}"
PORT="${ZEROCLAW_DEV_PORT:-18789}"
SERVER_PORT="${OSOM_DEV_PORT:-18845}"
TOKEN="${ZEROCLAW_DEV_TOKEN:-zc_osom_dev_local}"
ZEROCLAW_SRC="${ZEROCLAW_SRC:-$HOME/src/osom/zeroclaw}"
BIN="${ZEROCLAW_BIN:-}"
RESET=0
SEED_ONLY=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --reset) RESET=1; shift ;;
    --seed-only) SEED_ONLY=1; shift ;;
    --port) PORT="$2"; shift 2 ;;
    --server-port) SERVER_PORT="$2"; shift 2 ;;
    --dir) DEV_DIR="$2"; shift 2 ;;
    --zeroclaw-src) ZEROCLAW_SRC="$2"; shift 2 ;;
    --zeroclaw-bin) BIN="$2"; shift 2 ;;
    -h|--help) sed -n '2,/^set -euo/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done

ZC_DIR="$DEV_DIR/zeroclaw"
SERVER_DIR="$ZC_DIR/osom"
OSOM_DIR="$DEV_DIR/osom"

seed_git_space() {
  local dir="$1" title="$2" topic_slug="$3" topic_title="$4" reminder_id="$5" reminder_what="$6"
  mkdir -p "$dir/$topic_slug"
  [[ -d "$dir/.git" ]] || git -C "$dir" init -q -b main
  if [[ ! -f "$dir/README.md" ]]; then
    printf '# %s\n\nLocal development space for Osom.\n' "$title" > "$dir/README.md"
  fi
  if [[ ! -f "$dir/$topic_slug/README.md" ]]; then
    cat > "$dir/$topic_slug/README.md" <<EOF
---
title: $topic_title
---

# $topic_title

Sample topic in **$title**. Edit me offline or online to test Spaces sync.
EOF
  fi
  if [[ ! -f "$dir/reminders.md" ]]; then
    cat > "$dir/reminders.md" <<EOF
# Reminders

| ID | What | Deadline | Status | Recurrence | Deliver to | Last ping | Next ping | Notes |
|---|---|---|---|---|---|---|---|---|
| $reminder_id | $reminder_what | 2027-01-15 | open |  |  |  |  | Sample dev reminder |
EOF
  fi
  if [[ -n "$(git -C "$dir" status --porcelain)" ]]; then
    git -C "$dir" add -A
    git -C "$dir" -c user.name="Osom Dev" -c user.email="dev@osom.invalid" \
      commit -q -m "Seed dev space $title"
  fi
}

# Replace the lines of FILE matching the extended regex PATTERN with LINE.
set_line() {
  local file="$1" pattern="$2" line="$3" tmp
  tmp="$(mktemp)"
  awk -v pat="$pattern" -v line="$line" '$0 ~ pat { print line; next } { print }' "$file" > "$tmp"
  mv "$tmp" "$file"
}

seed_dev_env() {
  if [[ "$RESET" -eq 1 && -d "$DEV_DIR" ]]; then
    echo "Resetting $DEV_DIR ..."
    rm -rf "$DEV_DIR"
  fi
  mkdir -p "$ZC_DIR/plugins" "$SERVER_DIR" "$OSOM_DIR"

  # osom-server's files used to sit beside the app's, in osom/.
  local from to
  for pair in server.toml:server.toml server-token:zeroclaw-token; do
    from="$OSOM_DIR/${pair%%:*}" to="$SERVER_DIR/${pair##*:}"
    if [[ -f "$from" && ! -e "$to" ]]; then
      mv "$from" "$to"
      echo "Moved $from to $to"
    fi
  done

  local personal_ws="$ZC_DIR/agents/personal/workspace"
  local family_ws="$ZC_DIR/agents/family/workspace"
  seed_git_space "$personal_ws" "Personal" "notes" "Notes" "personal-1" "Review local dev setup"
  seed_git_space "$family_ws" "Family" "house" "House" "family-1" "Check smoke alarms"

  # A dev folder from the old fork's launcher keeps its spaces in ZeroClaw's
  # config, which ZeroClaw no longer reads.
  if [[ -f "$ZC_DIR/config.toml" ]] && grep -qE '^\[spaces(\.|_sync\])' "$ZC_DIR/config.toml"; then
    echo "$ZC_DIR/config.toml declares [spaces], which now belong to osom-server." >&2
    echo "Rerun with --reset for a fresh dev folder." >&2
    exit 1
  fi

  if [[ ! -f "$ZC_DIR/config.toml" ]]; then
    local provider_block="" provider_ref=""
    if [[ -n "${ANTHROPIC_API_KEY:-}" ]]; then
      provider_ref='model_provider = "anthropic.dev"'
      provider_block=$(printf '\n[model_providers.anthropic.dev]\napi_key = "%s"\nmodel = "%s"\n' \
        "$ANTHROPIC_API_KEY" "${OSOM_DEV_MODEL:-claude-sonnet-4-20250514}")
    elif [[ -n "${OPENAI_API_KEY:-}" ]]; then
      provider_ref='model_provider = "openai.dev"'
      provider_block=$(printf '\n[model_providers.openai.dev]\napi_key = "%s"\nmodel = "%s"\n' \
        "$OPENAI_API_KEY" "${OSOM_DEV_MODEL:-gpt-4o-mini}")
    fi
    cat > "$ZC_DIR/config.toml" <<EOF
# Minimal local ZeroClaw for Osom (generated by scripts/dev-osom-server-zeroclaw.sh).
# No Telegram, Slack, Discord, Email, Google Workspace, or other channels.

[gateway]
host = "127.0.0.1"
port = $PORT
require_pairing = true
paired_tokens = ["$TOKEN"]
# Requests arrive through osom-server, from loopback: let ZeroClaw see the
# real client in X-Forwarded-For (rate limits, pairing lockout).
trust_forwarded_headers = true

[plugins]
enabled = true
auto_discover = true
$provider_block

# The skills in the Osom checkout's skills/ (osom-space), installed by the
# launcher.
[skill_bundles.osom]

[agents.personal]
enabled = true
skill_bundles = ["osom"]
$provider_ref

[agents.scribe_personal]
enabled = true
skill_bundles = ["osom"]
$provider_ref
[agents.scribe_personal.workspace]
path = "$personal_ws"

[agents.family]
enabled = true
skill_bundles = ["osom"]
$provider_ref

[agents.scribe_family]
enabled = true
skill_bundles = ["osom"]
$provider_ref
[agents.scribe_family.workspace]
path = "$family_ws"
EOF
  fi

  if [[ ! -f "$SERVER_DIR/server.toml" ]]; then
    cat > "$SERVER_DIR/server.toml" <<EOF
# osom-server for local development (generated by scripts/dev-osom-server-zeroclaw.sh).
listen = "127.0.0.1:$SERVER_PORT"

[zeroclaw]
url = "http://127.0.0.1:$PORT"
dir = "$ZC_DIR"
daemon = "auto"

[sync]
space_quiet_secs = 2

[spaces.personal]
agent = "personal"
review_agent = "scribe_personal"
path = "."
title = "Personal"

[spaces.family]
agent = "family"
review_agent = "scribe_family"
path = "."
title = "Family"
EOF
  fi
  # A folder seeded earlier keeps its settings; only the ports follow the
  # options of this run.
  set_line "$ZC_DIR/config.toml" '^port = ' "port = $PORT"
  set_line "$SERVER_DIR/server.toml" '^listen = ' "listen = \"127.0.0.1:$SERVER_PORT\""
  set_line "$SERVER_DIR/server.toml" '^url = ' "url = \"http://127.0.0.1:$PORT\""
  set_line "$SERVER_DIR/server.toml" '^token_file = ' "token_file = \"$SERVER_DIR/zeroclaw-token\""

  # The server follows agent turns with the dev token.
  printf '%s' "$TOKEN" > "$SERVER_DIR/zeroclaw-token"
  chmod 600 "$SERVER_DIR/zeroclaw-token"

  # The Osom client talks to osom-server only; it forwards ZeroClaw's API.
  printf '%s' "$TOKEN" | OSOM_CONFIG="$OSOM_DIR/config.json" cargo run --quiet --locked \
    --manifest-path "$ROOT/Cargo.toml" -p osom-hub --example dev_gateway -- --seed "http://127.0.0.1:$SERVER_PORT"
}

seed_dev_env

echo ""
echo "Local Osom dev stack:"
echo "  osom-server:  http://127.0.0.1:$SERVER_PORT  ($SERVER_DIR/server.toml)"
echo "  ZeroClaw:     http://127.0.0.1:$PORT  ($ZC_DIR)"
echo "  Spaces:       personal, family (isolated git repos)"
echo ""
echo "Connect Osom in another terminal:"
echo "  scripts/dev-osom"
echo "  scripts/dev-osom space list"
echo ""

if [[ "$SEED_ONLY" -eq 1 ]]; then
  exit 0
fi

if [[ -z "$BIN" ]]; then
  SRC="${ZEROCLAW_SRC/#\~/$HOME}"
  [[ -f "$SRC/Cargo.toml" ]] || {
    echo "No ZeroClaw checkout at $SRC: pass --zeroclaw-src DIR (or set ZEROCLAW_SRC)," >&2
    echo "or --zeroclaw-bin to use a zeroclaw binary." >&2
    exit 1
  }
  echo "Building a minimal ZeroClaw in $SRC (agent-runtime, gateway, plugins-wasm-cranelift) ..."
  (cd "$SRC" && cargo build --bin zeroclaw --no-default-features \
    --features agent-runtime,gateway,plugins-wasm-cranelift)
  TARGET_DIR="$(cd "$SRC" && cargo metadata --no-deps --format-version 1 |
    sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')"
  BIN="${TARGET_DIR:-$SRC/target}/debug/zeroclaw"
fi
[[ -x "$BIN" ]] || { echo "No zeroclaw binary at '$BIN'" >&2; exit 1; }

source "$ROOT/scripts/lib/osom-skills.sh"
ZEROCLAW_CONFIG_DIR="$ZC_DIR" osom_install_skills "$ROOT" "$BIN"

cd "$ROOT"
# osom-server starts this ZeroClaw ($ZEROCLAW_BIN) and stops it on Ctrl-C.
# OSOM_WEB_DIR serves an osom-web bundle too (scripts/build-osom-web.sh).
# --no-tailscale: the dev server stays off the tailnet, where a real one may be.
export ZEROCLAW_BIN="$BIN"
exec cargo run --locked -p osom-server -- --config "$SERVER_DIR/server.toml" serve --no-tailscale \
  ${OSOM_WEB_DIR:+--web-dir "$OSOM_WEB_DIR"}
