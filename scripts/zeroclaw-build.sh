#!/usr/bin/env bash
# Build and install Osom's ZeroClaw with the ctaf feature/app set.
#
# Osom's ZeroClaw is the `main` branch of the fork (cgestes/zeroclaw):
# upstream plus a few commits that have to live inside ZeroClaw (file
# watchers and command hook, Telegram forum topics, atomic file_edit). The
# spaces are not in it; they are osom-server, in this repo. The script keeps
# its own clone, checks out the branch's latest commit and builds. Edit
# FEATURES and APPS below to change what is built.
set -euo pipefail

REPO_URL="${OSOM_ZEROCLAW_REPO:-https://github.com/cgestes/zeroclaw}"
REF="${OSOM_ZEROCLAW_REF:-main}"
SRC="${OSOM_ZEROCLAW_SRC:-${XDG_CACHE_HOME:-$HOME/.cache}/osom/zeroclaw-src}"

# Uncomment a line to enable it. `./install.sh --list-features` in the clone
# shows the full list.
# Added on top of the crate defaults: agent-runtime, default-channels
# (acp-server, webhook, email, telegram, discord, filesystem), acp-bridge,
# gateway, observability-prometheus, schema-export.
FEATURES=(
  # ── Channels ───────────────────────────────────────────────
  channel-slack
  channel-signal
  channel-git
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
  provider-github         # git channel: GitHub provider
  # provider-gitea          # git channel: Gitea provider

  # ── Tools ──────────────────────────────────────────────────
  tool-claude-code
  tool-codex-cli
  tool-google-workspace
  tools-external          # web_search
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
  plugins-wasm-cranelift  # WASM plugins (redact-text)
  # plugins-wasm
  # plugins-wasm-pulley
  # plugins-wasm-runtime-only

  # ── Platform / security ────────────────────────────────────
  # sandbox-landlock
  # sandbox-bubblewrap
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

APPS=(
  zerocode          # terminal UI
  zerorelay         # relay server
  zeroclaw-desktop  # desktop app (apps/tauri)
)

INSTALL_ARGS=(
  --source
  --skip-quickstart
  --no-modify-path
  # --without-gateway        # drop the web gateway/dashboard
  # --with-gateway           # force the gateway on
  # --prefix "$HOME/zc-test" # isolated install root (CARGO_HOME, source, config)
  # --dry-run                # show what would happen, build nothing
)

usage() {
  cat <<EOF
Usage: $(basename "$0") [options]

Build ZeroClaw from \$OSOM_ZEROCLAW_REPO (default $REPO_URL) at
\$OSOM_ZEROCLAW_REF (default $REF), then install it with ZeroClaw's install.sh.

Options:
  --src DIR        Clone to build in (default: \$OSOM_ZEROCLAW_SRC or
                   \${XDG_CACHE_HOME:-~/.cache}/osom/zeroclaw-src).
                   It is checked out detached at the ref on every run.
  --ref REF        Branch, tag or commit to build instead of $REF.
  --no-install     Build the zeroclaw binary only (no apps) and print its path.
  --features A,B   Use these features instead of the FEATURES list in this
                   script. They are added on top of the crate defaults.
  --dev            A quick debug build of the zeroclaw binary with only what
                   Osom needs (agent-runtime, gateway, plugins-wasm-cranelift),
                   no install; prints its path. Used by scripts/dev-osom-zeroclaw.sh.
  -h, --help       Show this help.
EOF
}

die() {
  echo "zeroclaw-build: $*" >&2
  exit 1
}

INSTALL=true
DEV=false
FEATURES_CSV="$(IFS=,; echo "${FEATURES[*]}")"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --src)
      [[ $# -ge 2 ]] || die "--src needs a directory"
      SRC="$2"
      shift 2
      ;;
    --src=*) SRC="${1#*=}"; shift ;;
    --ref)
      [[ $# -ge 2 ]] || die "--ref needs a branch, tag or commit"
      REF="$2"
      shift 2
      ;;
    --ref=*) REF="${1#*=}"; shift ;;
    --no-install) INSTALL=false; shift ;;
    --dev) DEV=true; INSTALL=false; shift ;;
    --features)
      [[ $# -ge 2 ]] || die "--features needs a comma-separated list"
      FEATURES_CSV="$2"
      shift 2
      ;;
    --features=*) FEATURES_CSV="${1#*=}"; shift ;;
    -h | --help) usage; exit 0 ;;
    *) die "unknown option: $1 (see --help)" ;;
  esac
done

# ── Clone ───────────────────────────────────────────────────────
if [[ ! -e "$SRC/.git" ]]; then
  if [[ -d "$SRC" && -n "$(ls -A "$SRC")" ]]; then
    die "$SRC exists but is not a git clone. Remove it or pass --src DIR."
  fi
  echo "Cloning $REPO_URL into $SRC"
  mkdir -p "$(dirname "$SRC")"
  # Blobless clone: full history, but file contents are only downloaded for
  # the commits that get checked out.
  git clone --filter=blob:none --no-checkout "$REPO_URL" "$SRC"
fi

# Every run moves HEAD to the ref, so refuse to touch local work.
GIT_DIR_ABS="$(git -C "$SRC" rev-parse --absolute-git-dir)"
if [[ -d "$GIT_DIR_ABS/rebase-apply" || -d "$GIT_DIR_ABS/rebase-merge" ]]; then
  die "$SRC has a rebase or git am in progress. Finish or abort it first."
fi
# A fresh `--no-checkout` clone has no index yet: nothing to protect.
if [[ -f "$GIT_DIR_ABS/index" && -n "$(git -C "$SRC" status --porcelain)" ]]; then
  die "$SRC has uncommitted changes (git -C '$SRC' status). Commit or discard them, or pass --src DIR."
fi

echo "Fetching $REF from $REPO_URL"
git -C "$SRC" fetch --quiet "$REPO_URL" "$REF" ||
  die "cannot fetch '$REF' from $REPO_URL"
COMMIT="$(git -C "$SRC" rev-parse FETCH_HEAD)"
# Check out only when the commit changed (or nothing is checked out yet):
# the same checkout keeps cargo's build.
if [[ ! -f "$GIT_DIR_ABS/index" || "$(git -C "$SRC" rev-parse HEAD 2>/dev/null || true)" != "$COMMIT" ]]; then
  git -C "$SRC" checkout --quiet --detach "$COMMIT"
fi
echo "Building $REF at $(git -C "$SRC" log -1 --format='%h %s')"

# ── Build ───────────────────────────────────────────────────────
cd "$SRC"
if [[ $INSTALL == true ]]; then
  # install.sh builds from the current directory when it holds ZeroClaw's
  # Cargo.toml, so it uses this checkout instead of fetching its own.
  exec ./install.sh "${INSTALL_ARGS[@]}" \
    --features "$FEATURES_CSV" \
    --apps "$(IFS=,; echo "${APPS[*]}")"
fi

TARGET_DIR="$(cargo metadata --no-deps --format-version 1 |
  sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')"
if [[ $DEV == true ]]; then
  cargo build --locked --bin zeroclaw --no-default-features \
    --features agent-runtime,gateway,plugins-wasm-cranelift
  echo "Built ${TARGET_DIR:-$SRC/target}/debug/zeroclaw"
  exit 0
fi

# Same feature semantics as install.sh: added on top of the crate defaults.
cargo build --release --locked --features "$FEATURES_CSV"
echo "Built ${TARGET_DIR:-$SRC/target}/release/zeroclaw"
