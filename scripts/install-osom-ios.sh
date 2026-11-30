#!/usr/bin/env bash
# Build Osom for iPhone and iPad and install it on a paired device with this
# Mac's Osom connection settings, then open it there.
#
#   scripts/install-osom-ios.sh                    # the one paired iPhone or iPad
#   scripts/install-osom-ios.sh DEVICE             # this one (xcrun devicectl list devices)
#   scripts/install-osom-ios.sh DEVICE --app APP   # install a signed build of dx's instead
#
# The build needs an Apple Development profile for dev.margin.osom that
# includes the device.
set -euo pipefail
device=""
build=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --app) build="$2"; shift 2 ;;
    -h|--help) sed -n '2,/^set -euo/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
    -*) echo "Unknown option: $1" >&2; exit 2 ;;
    *) [[ -z "$device" ]] || { echo "Usage: $0 [DEVICE] [--app SIGNED_OSOM_APP]" >&2; exit 2; }
       device="$1"; shift ;;
  esac
done
root="$(cd "$(dirname "$0")/.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}"
out="$target/osom-iphone"
mkdir -p "$out"
stage="$(mktemp -d "$out/build.XXXXXX")"
trap 'rm -rf "$stage"' EXIT
app="$stage/Osom.app"

if [[ -z "$device" ]]; then
  xcrun devicectl list devices --json-output "$stage/devices.json" >/dev/null
  device="$(python3 - "$stage/devices.json" <<'PY'
import json
import sys

devices = [
    d for d in json.load(open(sys.argv[1]))["result"]["devices"]
    if d.get("hardwareProperties", {}).get("platform") == "iOS"
    # devicectl also lists simulators, which say they are paired.
    and d.get("hardwareProperties", {}).get("reality") != "simulated"
    and d.get("connectionProperties", {}).get("pairingState") == "paired"
]
if len(devices) != 1:
    for d in devices:
        print(f"  {d['identifier']}  {d.get('deviceProperties', {}).get('name', '')}", file=sys.stderr)
    sys.exit(f"{len(devices)} paired iPhones and iPads: name one as DEVICE." if devices
             else "No paired iPhone or iPad: pair one in Xcode (Window > Devices and Simulators).")
print(devices[0]["identifier"])
PY
)"
fi
# Reach it before a build of several minutes.
xcrun devicectl device info details --device "$device" --timeout 30 >/dev/null || {
  echo "Cannot reach $device: unlock it, and keep it on this Mac's network or cable." >&2
  exit 1
}

if [[ -z "$build" ]]; then
  build="$target/dx/osom/release/ios/Osom.app"
  # shellcheck source=lib/dx.sh
  . "$root/scripts/lib/dx.sh"
  dx="$(osom_dx "$root")"
  (cd "$root" && RUSTC_WRAPPER= "$dx" build --locked --release --ios --renderer native --package osom \
    --target aarch64-apple-ios --device "$device" --codesign true)
fi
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
import os
import plistlib
import shutil
import subprocess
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
    # Only the gateway URL belongs in connection settings; spaces and agents come from the server.
    endpoints = {"gateway_storage_version": 2}
    if settings.get("zeroclaw"):
        url = urlsplit(settings["zeroclaw"])
        if not url.hostname or url.scheme not in ("http", "https") or url.username is not None or url.query or url.fragment:
            raise SystemExit("zeroclaw must be a base URL without credentials, a query, or a fragment")
        endpoints["zeroclaw"] = settings["zeroclaw"]
    (app / "config.json").write_text(json.dumps(endpoints, indent=2) + "\n")

# iOS cannot run the Tailscale CLI. Supply DNS names from the installing Mac
# so the phone can check Osom's discovery/health endpoint itself, even before pairing.
cli = shutil.which("tailscale") or "/Applications/Tailscale.app/Contents/MacOS/Tailscale"
def tailscale(*args):
    return json.loads(subprocess.check_output([cli, *args, "--json"], timeout=5,
                      env={**os.environ, "TAILSCALE_BE_CLI": "1"}, stderr=subprocess.DEVNULL))

names = set()
services = []
serve_urls = []
try:
    status = tailscale("status")
    if status.get("BackendState") == "Running":
        peers = [status.get("Self"), *(status.get("Peer") or {}).values()]
        names.update(p.get("DNSName", "") for p in peers if p)
        try:
            services = [{"Hostname": s["Hostname"], "Ports": s.get("Ports", [])}
                        for s in tailscale("service", "list") if s.get("Hostname", "").endswith(".ts.net")]
        except (OSError, ValueError, subprocess.SubprocessError):
            pass
        try:
            serve = tailscale("serve", "status")
            for host_port in (serve.get("Web") or {}).keys():
                host, _, port = host_port.rpartition(":")
                if host.endswith(".ts.net") and port.isdigit() and int(port) > 0:
                    url = f"https://{host}" if int(port) == 443 else f"https://{host}:{port}"
                    serve_urls.append([url, host])
        except (OSError, ValueError, subprocess.SubprocessError):
            pass
except (OSError, ValueError, subprocess.SubprocessError):
    pass  # No CLI or disconnected.
hosts = sorted({name.rstrip(".") for name in names if name and name.rstrip(".").endswith(".ts.net")})
(app / "tailnet-hosts.json").write_text(json.dumps({"hosts": hosts, "services": services, "serve_urls": serve_urls}) + "\n")
PY

codesign --force --sign "$identity" --entitlements "$stage/entitlements.plist" \
  --generate-entitlement-der "$app"
codesign --verify --deep --strict "$app"
rm -rf "$out/Osom.app"
mv "$app" "$out/Osom.app"
xcrun devicectl device install app --device "$device" "$out/Osom.app"
xcrun devicectl device process launch --device "$device" dev.margin.osom
