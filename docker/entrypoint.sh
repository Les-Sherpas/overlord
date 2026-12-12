#!/bin/bash
# The container's one process: prepare what `overlord daemon` reads, then run it as given. The container's restart
# policy is the supervisor (packaging/macos/supervise.sh does that under launchd).
set -euo pipefail

state=${OVERLORD_STATE_DIR:?}
mkdir -p "$state" "$OVERLORD_ROOT"

# Mimic's key is a file the daemon reads (`<state>/mimic-key`, 0600). It comes from the `mimic_key` Docker secret, else
# from OVERLORD_MIMIC_KEY; an empty source leaves the file as it is.
key=
if [ -s /run/secrets/mimic_key ]; then
  key=$(cat /run/secrets/mimic_key)
elif [ -n "${OVERLORD_MIMIC_KEY:-}" ]; then
  key=$OVERLORD_MIMIC_KEY
fi
if [ -n "$key" ]; then
  (umask 077 && printf '%s' "$key" >"$state/mimic-key")
fi
unset OVERLORD_MIMIC_KEY key

# The mounted workspaces belong to the host user, not to this one.
git config --global --replace-all safe.directory '*'
if [ -n "${GH_TOKEN:-${GITHUB_TOKEN:-}}" ]; then
  gh auth setup-git >/dev/null 2>&1 || true
fi

exec "$@"
