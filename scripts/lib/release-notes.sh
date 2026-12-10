#!/usr/bin/env bash
# The GitHub Release notes for Osom TAG, given the names of its two assets.
# scripts/release-osom.sh and .github/workflows/release-osom.yml both use it.
#
#   scripts/lib/release-notes.sh TAG MACOS_ZIP WEB_TAR
set -euo pipefail
if [[ $# -ne 3 ]]; then
  echo "Usage: $0 TAG MACOS_ZIP WEB_TAR" >&2
  exit 2
fi
tag="$1" macos_zip="$2" web_tar="$3"

cat <<NOTES
## Osom $tag

### macOS app
Download \`$macos_zip\`, unzip, and move **Osom.app** to \`/Applications\`.

### Web app
\`osom-server\` serves it on the machine where ZeroClaw runs (see *Run the server beside ZeroClaw* in docs/server-setup.md). Unpack it there:
\`\`\`sh
mkdir -p ~/osom-web && tar -xzf $web_tar -C ~/osom-web
\`\`\`
Name the folder at the top of \`~/.zeroclaw/osom/server.toml\`, before any \`[table]\`, and restart \`osom-server\`:
\`\`\`toml
web_dir = "~/osom-web"
\`\`\`
\`osom-server\` puts itself on your tailnet when it starts, on HTTPS port 8444 (\`[tailscale] https_port\` in \`server.toml\`; \`0\` turns it off). By hand, it is:
\`\`\`sh
tailscale serve --bg --https=8444 --set-path=/ http://127.0.0.1:8445
\`\`\`
Then open \`https://<your-host>.<tailnet>.ts.net:8444\` and pair with a code from \`zeroclaw gateway get-paircode --new\`.

Earlier releases had \`tailscale serve\` send \`/_zeroclaw\` to ZeroClaw and \`/\` to the folder. \`osom-server\` now answers both, so remove the old mapping: \`tailscale serve --https=8444 --set-path=/_zeroclaw off\`.
NOTES
