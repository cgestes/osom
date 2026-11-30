# shellcheck shell=bash
# The Dioxus CLI (`dx`) at the Dioxus revision the workspace pins in
# Cargo.lock, for the scripts that build, bundle or serve Osom with it.
#
#   source "$root/scripts/lib/dx.sh"
#   dx="$(osom_dx "$root")"
#
# A dx on PATH from that revision is used as is. Otherwise the CLI is built
# once from the same pinned Dioxus source (cargo reuses the git checkout it
# fetched for the workspace) into ~/.cache/osom/dx-<rev>, shared by every
# checkout; $OSOM_DX_DIR overrides that folder. A dx from another revision
# could build a bundle that does not match the app's code.

# The Dioxus revision Cargo.lock pins.
osom_dioxus_rev() {
  sed -n 's|^source = "git+https://github.com/DioxusLabs/dioxus.git?rev=\([0-9a-f]*\)#.*|\1|p' "$1/Cargo.lock" | head -1
}

# Print the path of a dx at the pinned revision, building it if needed.
osom_dx() {
  local root="$1" rev cache
  rev="$(osom_dioxus_rev "$root")"
  if [[ -z "$rev" ]]; then
    echo "No Dioxus revision in $root/Cargo.lock" >&2
    return 1
  fi
  if command -v dx >/dev/null 2>&1 && dx --version 2>/dev/null | grep -q "${rev:0:7}"; then
    command -v dx
    return 0
  fi
  cache="${OSOM_DX_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/osom/dx-${rev:0:7}}"
  if [[ ! -x "$cache/bin/dx" ]]; then
    echo "Building the Dioxus CLI at ${rev:0:7}, the revision Cargo.lock pins, into $cache (once) ..." >&2
    cargo install --locked --git https://github.com/DioxusLabs/dioxus --rev "$rev" dioxus-cli \
      --root "$cache" >&2 || return 1
  fi
  echo "$cache/bin/dx"
}
