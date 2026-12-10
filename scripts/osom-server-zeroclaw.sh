#!/usr/bin/env bash
# Run Osom's server on the agent's machine: osom-server, which serves the
# spaces and osom-web and starts ZeroClaw. This is the real-server
# counterpart of scripts/dev-osom-server-zeroclaw.sh: release builds,
# ZeroClaw with the features the server uses (FEATURES below), and the real folders:
#   ~/.zeroclaw/                  ZeroClaw's config, data and agent workspaces
#   ~/.zeroclaw/osom/server.toml  osom-server's settings and its spaces
# Nothing is seeded or rewritten. Set those up once (docs/server-setup.md,
# "Run the server beside ZeroClaw").
#
# Usage:
#   scripts/osom-server-zeroclaw.sh                    # build both, then run
#   scripts/osom-server-zeroclaw.sh --pull             # pull both checkouts first
#   scripts/osom-server-zeroclaw.sh --web              # also build osom-web into osom-server
#   scripts/osom-server-zeroclaw.sh --config FILE      # osom-server's settings
#   scripts/osom-server-zeroclaw.sh --zeroclaw-src DIR # ZeroClaw checkout to build
#   scripts/osom-server-zeroclaw.sh --zeroclaw-bin BIN # a zeroclaw binary instead
#   scripts/osom-server-zeroclaw.sh --build-only       # build and install, don't run
#
# --pull runs `git pull --rebase` in this Osom checkout and in the ZeroClaw
# checkout, then restarts the script from the pulled version. Uncommitted
# changes in either checkout stop the pull.
#
# --build-only is for a service manager: it prints the two binaries for the
# unit to run (osom-server, with ZEROCLAW_BIN set to the ZeroClaw).
#
# ZeroClaw is a release build of a checkout of the fork's main:
# --zeroclaw-src, else $ZEROCLAW_SRC, else ~/src/osom/zeroclaw. Set
# ZEROCLAW_SRC in your shell profile on a machine whose checkout is
# elsewhere. --zeroclaw-bin (or $ZEROCLAW_BIN) uses a binary built from it.
#
# Our ZeroClaw plugins, in the checkout's plugins/ (slack-home), are built
# for wasm32-wasip2 and installed, or updated with their settings kept.
#
# This checkout's skills (skills/osom-space) are installed into ZeroClaw's
# `osom` skill bundle, replacing a copy that differs (scripts/lib/osom-skills.sh).
#
# osom-server starts this ZeroClaw only when none answers at its
# `[zeroclaw] url`, so stop a ZeroClaw that already runs (a systemd unit, a
# terminal) first. Ctrl-C stops both.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"

CONFIG="${OSOM_SERVER_CONFIG:-$HOME/.zeroclaw/osom/server.toml}"
ZEROCLAW_SRC="${ZEROCLAW_SRC:-$HOME/src/osom/zeroclaw}"
BIN="${ZEROCLAW_BIN:-}"
WEB=0
BUILD_ONLY=0
PULL=0

# The whole ZeroClaw build: it runs with --no-default-features, so this list
# is all it gets. It holds what the server's config uses (Telegram, Slack,
# Google Workspace, web search, the WASM plugins, Landlock); a channel or tool added to
# the config needs its line uncommented here first. `(default)` marks
# ZeroClaw's defaults we leave out. `./install.sh --list-features` in the
# checkout lists every feature.
FEATURES=(
  # ── Core ───────────────────────────────────────────────────
  agent-runtime
  gateway
  schema-export           # the gateway's OpenAPI description
  # acp-bridge              (default) the zeroclaw-acp-bridge binary, not built here
  # observability-prometheus  (default) /metrics; the space dashboard reads /api/logs

  # ── Channels ───────────────────────────────────────────────
  channel-telegram
  channel-slack
  # channel-acp-server      (default)
  # channel-webhook         (default)
  # channel-email           (default)
  # channel-discord         (default)
  # channel-filesystem      (default)
  # channel-signal
  # channel-git
  # channel-matrix
  # channel-mattermost
  # channel-irc
  # channel-twitch
  # channel-imessage
  # channel-whatsapp-cloud
  # whatsapp-web
  # channel-voice-call
  # channel-bluesky
  # channel-twitter
  # channel-reddit
  # channel-notion
  # channel-nostr
  # channel-mqtt
  # channel-amqp
  # channel-nextcloud
  # channel-linq
  # channel-line
  # channel-lark
  # channel-feishu
  # channel-dingtalk
  # channel-qq
  # channel-wechat
  # channel-wecom
  # channel-wecom-ws
  # channel-mochat
  # channel-clawdtalk
  # channels-full           # every channel above except matrix/nostr/wechat/whatsapp-web
  # voice-wake
  # provider-github         # git channel: GitHub provider
  # provider-gitea          # git channel: Gitea provider

  # ── Tools ──────────────────────────────────────────────────
  tool-google-workspace
  tools-external          # web_search
  # tool-claude-code        # also needs [claude_code] enabled = true
  # tool-codex-cli          # also needs [codex_cli] enabled = true
  # tool-claude-code-runner
  # tool-gemini-cli
  # tool-opencode-cli
  # tools-coding-cli        # all coding CLIs (claude-code, runner, codex, gemini, opencode)
  # tool-jira
  # tool-notion
  # tool-linkedin
  # tool-composio
  # tool-microsoft365
  # tool-project-intel
  # tools-saas              # jira, notion, linkedin, composio, google-workspace, ms365, project-intel
  # tools-compat            # tools-saas + tools-coding-cli + tools-external
  # browser-native

  # ── Plugins ────────────────────────────────────────────────
  plugins-wasm-cranelift  # WASM plugins (redact-text, slack-home)
  # plugins-wasm
  # plugins-wasm-pulley
  # plugins-wasm-runtime-only

  # ── Platform / security ────────────────────────────────────
  sandbox-landlock        # the agents' shell and git commands (sandbox_backend = "landlock"); without
                          # it ZeroClaw refuses them
  # sandbox-bubblewrap      mounts no workspace: an agent's commands can't reach its files
  # webauthn
  # hardware
  # peripheral-rpi
  # probe
  # dev-sim

  # ── Storage / observability / UI ───────────────────────────
  # memory-postgres
  # observability-otel
  # embedded-web            # bundle the dashboard into the binary (needs Node/npm)
)

# The options without --pull, for the pulled script to run with.
ARGS=()
for arg in "$@"; do
  if [[ "$arg" == --pull ]]; then PULL=1; else ARGS+=("$arg"); fi
done
set -- ${ARGS[@]+"${ARGS[@]}"}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --web) WEB=1; shift ;;
    --build-only) BUILD_ONLY=1; shift ;;
    --config) CONFIG="$2"; shift 2 ;;
    --zeroclaw-src) ZEROCLAW_SRC="$2"; shift 2 ;;
    --zeroclaw-bin) BIN="$2"; shift 2 ;;
    -h|--help) sed -n '2,/^set -euo/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done

# KEY from the [zeroclaw] table of osom-server's settings, if set there.
zeroclaw_setting() {
  [[ -f "$CONFIG" ]] || return 0
  awk -v key="$1" '
    /^[ \t]*\[/ { section = $0; sub(/#.*/, "", section); gsub(/[ \t]/, "", section); next }
    section == "[zeroclaw]" && $0 ~ "^[ \t]*" key "[ \t]*=" {
      sub(/^[^=]*=[ \t]*"?/, ""); sub(/"?[ \t]*(#.*)?$/, ""); print; exit
    }' "$CONFIG"
}

# The target folder cargo uses for the workspace in the current folder.
target_dir() {
  cargo metadata --no-deps --format-version 1 |
    sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p'
}

if [[ "$PULL" -eq 1 ]]; then
  SRC="${ZEROCLAW_SRC/#\~/$HOME}"
  if [[ -e "$SRC/.git" ]]; then
    echo "Pulling $SRC ..."
    git -C "$SRC" pull --rebase
  fi
  echo "Pulling $ROOT ..."
  git -C "$ROOT" pull --rebase
  # The pull may have changed this script (its FEATURES, its steps).
  exec "$ROOT/scripts/osom-server-zeroclaw.sh" ${ARGS[@]+"${ARGS[@]}"}
fi

if [[ ! -f "$CONFIG" ]]; then
  echo "No settings at $CONFIG: osom-server starts with no spaces." >&2
  echo "Add [spaces.<id>] there, or copy them from an old fork's config with" >&2
  echo "osom-server import-zeroclaw." >&2
fi

# osom-web's tools (the wasm target and the pinned dx, built if needed),
# before the long ZeroClaw build rather than after it.
if [[ "$WEB" -eq 1 ]]; then
  "$ROOT/scripts/build-osom-web.sh" --check
fi

URL="$(zeroclaw_setting url)"
URL="${URL:-http://127.0.0.1:42617}"
if [[ "$BUILD_ONLY" -eq 0 ]]; then
  DAEMON="$(zeroclaw_setting daemon)"
  if [[ -n "$DAEMON" && "$DAEMON" != auto ]]; then
    echo "$CONFIG sets [zeroclaw] daemon = \"$DAEMON\": osom-server would not start ZeroClaw." >&2
    echo "Remove it (or set it to \"auto\") to run both from here." >&2
    exit 1
  fi
  if [[ -n "$(zeroclaw_setting binary)" ]]; then
    echo "$CONFIG sets [zeroclaw] binary, which osom-server would start instead of" >&2
    echo "the ZeroClaw built here. Remove it to run this build." >&2
    exit 1
  fi
  if curl -fsS -m 3 -o /dev/null "$URL/health" 2>/dev/null; then
    echo "A ZeroClaw already answers at $URL. osom-server would use it, not this build." >&2
    echo "Stop it first (e.g. systemctl --user stop zeroclaw), or run osom-server alone to keep it." >&2
    exit 1
  fi
fi

if [[ -z "$BIN" ]]; then
  SRC="${ZEROCLAW_SRC/#\~/$HOME}"
  [[ -f "$SRC/Cargo.toml" ]] || {
    echo "No ZeroClaw checkout at $SRC: pass --zeroclaw-src DIR (or set ZEROCLAW_SRC)," >&2
    echo "or --zeroclaw-bin to use a zeroclaw binary." >&2
    exit 1
  }
  echo "Building ZeroClaw in $SRC (release; $(IFS=,; echo "${FEATURES[*]}")) ..."
  (cd "$SRC" && cargo build --locked --release --bin zeroclaw --no-default-features \
    --features "$(IFS=,; echo "${FEATURES[*]}")")
  TARGET_DIR="$(cd "$SRC" && target_dir)"
  BIN="${TARGET_DIR:-$SRC/target}/release/zeroclaw"
fi
[[ -x "$BIN" ]] || { echo "No zeroclaw binary at '$BIN'" >&2; exit 1; }

# Our plugins: build each for wasm32-wasip2, then install it, or update it
# (which keeps its token and settings). An installed plugin is a `●` row of
# `plugin list`. Read the list whole: `plugin list | grep -q` closes the pipe
# on the first match, zeroclaw aborts on the broken pipe, and under pipefail
# that failure reads as "not installed".
SRC="${ZEROCLAW_SRC/#\~/$HOME}"
PLUGINS="$("$BIN" plugin list 2>/dev/null || true)"
for dir in "$SRC"/plugins/*/; do
  [[ -f "$dir/manifest.toml" ]] || continue
  name="$(sed -n 's/^name = "\(.*\)"/\1/p' "$dir/manifest.toml" | head -1)"
  wasm="$(sed -n 's/^wasm_path = "\(.*\)"/\1/p' "$dir/manifest.toml" | head -1)"
  if [[ ! -d "$(rustc --print sysroot)/lib/rustlib/wasm32-wasip2" ]]; then
    echo "Not building plugin $name: Rust has no wasm32-wasip2 target (rustup target add wasm32-wasip2)." >&2
    echo "The installed version stays." >&2
    continue
  fi
  echo "Building plugin $name ..."
  (cd "$dir" && cargo build --locked --release --target wasm32-wasip2)
  cp "$dir/target/wasm32-wasip2/release/$wasm" "$dir/$wasm"
  if grep -qF "● $name v" <<<"$PLUGINS"; then
    "$BIN" plugin update "$name" --from "$dir"
  else
    "$BIN" plugin install "$dir"
  fi
done

source "$ROOT/scripts/lib/osom-skills.sh"
osom_install_skills "$ROOT" "$BIN"

cd "$ROOT"
SERVER_FEATURES=()
if [[ "$WEB" -eq 1 ]]; then
  echo "Building osom-web ..."
  "$ROOT/scripts/build-osom-web.sh"
  SERVER_FEATURES=(--features embed-web)
fi
echo "Building osom-server (release) ..."
cargo build --locked --release -p osom-server ${SERVER_FEATURES[@]+"${SERVER_FEATURES[@]}"}
SERVER_BIN="$(target_dir)/release/osom-server"

if [[ "$BUILD_ONLY" -eq 1 ]]; then
  echo "osom-server: $SERVER_BIN"
  echo "ZeroClaw:    $BIN"
  exit 0
fi

echo ""
echo "Osom server:"
echo "  osom-server:  $SERVER_BIN  ($CONFIG)"
echo "  ZeroClaw:     $BIN  ($URL)"
echo ""

# osom-server starts this ZeroClaw ($ZEROCLAW_BIN) and stops it on Ctrl-C.
export ZEROCLAW_BIN="$BIN"
exec "$SERVER_BIN" --config "$CONFIG" serve
