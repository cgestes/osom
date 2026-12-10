# shellcheck shell=bash
# Install this checkout's skills (each skills/<name>/, such as osom-space)
# into ZeroClaw's `osom` skill bundle, which the agents that write to a
# space list in their `skill_bundles`.
#
#   source "$root/scripts/lib/osom-skills.sh"
#   osom_install_skills "$root" "$zeroclaw_bin"
#
# It works on the ZeroClaw in ~/.zeroclaw, or in $ZEROCLAW_CONFIG_DIR. A
# skill whose installed copy matches the checkout is left alone. One that
# differs is audited first: one ZeroClaw's audit refuses keeps its installed
# copy, with a warning. Otherwise the old copy is removed, which ZeroClaw
# archives under shared/skills/_deleted/, and the new one installed. With no
# `osom` bundle it says so and installs nothing: adding a bundle changes
# ZeroClaw's config, which stays the person's.
osom_install_skills() {
  local root="$1" bin="$2" show bundle_dir src name dest audit
  # Read the output whole: `| head` would close the pipe, and zeroclaw aborts
  # on the broken pipe.
  show="$("$bin" skills bundle show osom 2>/dev/null || true)"
  bundle_dir="$(sed -n 's/^osom -> //p' <<<"$show")"
  if [[ -z "$bundle_dir" ]]; then
    echo "ZeroClaw has no osom skill bundle, so its agents don't get this checkout's skills/." >&2
    echo "Add it once (docs/server-setup.md, \"Run the server beside ZeroClaw\")." >&2
    return 0
  fi
  for src in "$root"/skills/*/; do
    src="${src%/}"
    [[ -f "$src/SKILL.md" ]] || continue
    name="$(basename "$src")"
    dest="$bundle_dir/$name"
    if [[ -d "$dest" ]] && diff -rq "$src" "$dest" >/dev/null; then
      continue
    fi
    if ! audit="$("$bin" skills audit "$src" 2>&1)"; then
      echo "$audit" >&2
      echo "Not installing skill $name: ZeroClaw's audit refuses it. The agents keep the installed copy." >&2
      continue
    fi
    echo "Installing skill $name into the osom bundle ..."
    if [[ -d "$dest" ]]; then
      "$bin" skills remove "$name" --bundle osom
    fi
    "$bin" skills install "$src" --bundle osom --no-tier-banner
  done
}
