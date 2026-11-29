#!/usr/bin/env bash
# Build Osom.app and install it on this Mac in /Applications, replacing the
# one there, then open it.
#
#   scripts/install-osom-mac.sh             # build, install, open
#   scripts/install-osom-mac.sh --no-open   # build and install only
#   scripts/install-osom-mac.sh --dir DIR   # install in DIR instead
#
# It signs with this Mac's Apple Development identity ($OSOM_SIGN_IDENTITY
# names another). The app then keeps one identity from build to build, and
# the Keychain keeps trusting it with the device token: allow it once, on
# the first launch. Without an identity the app is signed ad hoc, and the
# Keychain asks again after every install.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
dir=/Applications
open_app=1

while [[ $# -gt 0 ]]; do
  case "$1" in
    --no-open) open_app=0; shift ;;
    --dir) dir="$2"; shift 2 ;;
    -h|--help) sed -n '2,/^set -euo/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
done
dir="$(cd "$dir" && pwd)"
[[ -w "$dir" ]] || { echo "Cannot write to $dir." >&2; exit 1; }
installed="$dir/Osom.app"

identity="${OSOM_SIGN_IDENTITY:-}"
[[ -n "$identity" ]] || identity="$(security find-identity -v -p codesigning |
  sed -n 's/.*"\(Apple Development: [^"]*\)".*/\1/p' | head -1)"
if [[ -z "$identity" ]]; then
  echo "No Apple Development identity on this Mac: signing ad hoc, so the" >&2
  echo "Keychain will ask for the device token again after each install." >&2
fi

app="$(OSOM_SIGN_IDENTITY="$identity" "$root/scripts/bundle-osom.sh")"

# The Osom running from there, and only that one: a dx build has the same
# bundle id.
running() { pgrep -f "^$installed/Contents/MacOS/osom( |\$)" || true; }
# Quit it as Cmd-Q does, so it saves what it holds.
for pid in $(running); do
  osascript -l JavaScript -e "ObjC.import('AppKit');
    var app = \$.NSRunningApplication.runningApplicationWithProcessIdentifier($pid);
    if (app) app.terminate;" >/dev/null
done
tries=0
while [[ -n "$(running)" ]]; do
  if (( ++tries > 50 )); then
    echo "Osom is still running from $installed: quit it, then run this again." >&2
    exit 1
  fi
  sleep 0.2
done

rm -rf "$installed"
ditto "$app" "$installed"

version="$(plutil -extract CFBundleShortVersionString raw "$installed/Contents/Info.plist")"
echo "Installed Osom $version in $installed (signed: ${identity:-ad hoc})."
if [[ "$open_app" -eq 1 ]]; then
  open "$installed"
fi
