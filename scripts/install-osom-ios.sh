#!/usr/bin/env bash
# Install the device build produced by dx, using this Mac's Osom connection settings.
set -euo pipefail
if [[ $# -lt 1 || $# -gt 2 ]]; then
  echo "Usage: $0 DEVICE [SIGNED_OSOM_APP]" >&2
  exit 2
fi
device="$1"
root="$(cd "$(dirname "$0")/.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}"
build="${2:-$target/dx/osom/release/ios/Osom.app}"
out="$target/osom-iphone"
mkdir -p "$out"
stage="$(mktemp -d "$out/build.XXXXXX")"
trap 'rm -rf "$stage"' EXIT
app="$stage/Osom.app"
ditto "$build" "$app"
if [[ "$(plutil -extract CFBundleIdentifier raw "$app/Info.plist")" != dev.margin.osom || ! -f "$app/embedded.mobileprovision" ]]; then
  echo "Expected the signed iPhone build of Osom." >&2
  exit 1
fi
codesign --verify --strict "$app"
codesign -d --extract-certificates="$stage/cert" "$app"
identity="$(openssl x509 -inform DER -in "${stage}/cert0" -noout -fingerprint -sha1 | sed 's/.*=//;s/://g')"
codesign -d --entitlements - --xml "$app" > "$stage/entitlements.plist"

icons="$stage/Icons.xcassets/AppIcon.appiconset"
mkdir -p "$icons"
swift "$root/scripts/lib/osom-icon.swift" --ios "$icons/Osom.png"
cat > "$icons/Contents.json" <<'JSON'
{"images":[{"filename":"Osom.png","idiom":"universal","platform":"ios","size":"1024x1024"}],"info":{"author":"xcode","version":1}}
JSON
xcrun actool --compile "$app" --platform iphoneos --minimum-deployment-target 17.0 \
  --target-device iphone --target-device ipad --app-icon AppIcon \
  --output-partial-info-plist "$stage/icons.plist" "$stage/Icons.xcassets" >/dev/null

# This Mac's Osom settings, found as the app finds them (`Endpoints::load`).
config="${OSOM_CONFIG:-${MARGIN_TOPICS_CONFIG:-}}"
if [[ -z "$config" ]]; then
  config="$HOME/.config/osom/config.json"
  [[ -f "$config" ]] || config="$HOME/.config/margin/topics.json"
fi
if [[ ! -f "$config" ]]; then
  echo "No Osom settings at $config: the phone will open without a gateway. Run \`osom setup\` first." >&2
fi

python3 - "$app" "$stage/icons.plist" "$config" <<'PY'
import json
import plistlib
import sys
from pathlib import Path
from urllib.parse import urlsplit

app, icons, config = map(Path, sys.argv[1:])
info = plistlib.loads((app / "Info.plist").read_bytes())
info.update(plistlib.loads(icons.read_bytes()))
# The dx template names a storyboard it does not bundle. Use UIKit's launch screen.
info.pop("UILaunchStoryboardName", None)
info["UILaunchScreen"] = {}
info["NSLocalNetworkUsageDescription"] = "Osom connects to your space and agent on your private network."
(app / "Info.plist").write_bytes(plistlib.dumps(info))
if config.is_file():
    settings = json.loads(config.read_text())
    # The fields of `Endpoints`. The pairing token stays on each device.
    keys = ("space", "zeroclaw", "agent", "comment_agent")
    endpoints = {key: settings[key] for key in keys if key in settings}
    if endpoints.get("zeroclaw"):
        url = urlsplit(endpoints["zeroclaw"])
        if not url.hostname or url.scheme not in ("http", "https") or url.username is not None or url.query or url.fragment:
            raise SystemExit("zeroclaw must be a base URL without credentials, a query, or a fragment")
    (app / "config.json").write_text(json.dumps(endpoints, indent=2) + "\n")
PY

codesign --force --sign "$identity" --entitlements "$stage/entitlements.plist" \
  --generate-entitlement-der "$app"
codesign --verify --deep --strict "$app"
rm -rf "$out/Osom.app"
mv "$app" "$out/Osom.app"
xcrun devicectl device install app --device "$device" "$out/Osom.app"
xcrun devicectl device process launch --device "$device" dev.margin.osom
