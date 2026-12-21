#!/bin/bash
# The one job of overlord-upgrade.service (root, started by overlord-upgrade.path): install the overlord release the web
# app's Upgrade now asked for, with apt, then let the package's postinst restart overlord.service on it.
#
# The contract with overlord (crates/overlord/src/upgrade/queue.rs, `UpgradeJob::Apt`), under /var/lib/overlord-upgrade
# (root's; overlord.postinst makes it):
#   queue/request  one release version X.Y.Z, renamed into queue/ by overlordd (user overlord, which owns queue/ and
#                  nothing else here). Taken by renaming it out of the queue before anything runs: overlord takes back a
#                  request nobody took within 30 s with the same rename, so exactly one side owns it. A request older
#                  than 10 minutes sat out an overlord that could not take it back: refused, never run.
#   last           "<epoch seconds> <request> <exit code>" once a run with a valid request ends: what overlord reads back.
#   upgrade.log    this run's output (StandardOutput=truncate:), which the web app shows while it runs or once it failed.
#
# queue/ is written by an unprivileged user: the request is judged only once it sits in root's directory (a regular
# file, no symlink), at most 64 bytes of it are read, and only a version string is ever used.
#
# apt-get sees the Sherpas sources alone, for the refresh and for the install: select by URI from
# /etc/apt/sources.list.d/*.list and *.sources. So `overlord=<request>` resolves only to a version that origin
# publishes: another configured origin offering a package named overlord is never asked (an apt pin cannot stop it, an
# explicit `pkg=version` overrides a -1 priority). apt refuses a downgrade under -y, and an older or unpublished version
# fails here with apt's own words in the log. The package's postinst restarts overlord.service on the new version.
#
# A node (overlord-ansible's overlord_node role) runs its central's release, older or newer, and holds the package at
# it: its node daemon asks here for the central's release (crates/overlord/src/node/follow.rs) and restarts itself once
# this run ends. Root marks such a host with the file `follow-central` in this directory, which the unprivileged user
# cannot write: there, and only there, the install may go down and may change the held package.
#
# One brace group, read whole before any of it runs: the install replaces the file this is read from.
{
  set -euo pipefail
  dir=${OVERLORD_UPGRADE_DIR:-/var/lib/overlord-upgrade}
  sources=${OVERLORD_UPGRADE_SOURCES:-/etc/apt/sources.list.d}
  queue=$dir/queue
  req=$dir/taken

  rm -rf "$req"
  # No request (overlord took it back first, or a stray start): nothing to run.
  mv -T "$queue/request" "$req" 2>/dev/null || exit 0
  if [ -L "$req" ] || [ ! -f "$req" ]; then
    echo "overlord-upgrade: queue/request is not a regular file; refused"
    rm -rf "$req"
    exit 2
  fi

  echo "overlord-upgrade: start $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  stale=$(find "$req" -mmin +10)
  target=$(head -c 64 "$req" | tr -d '[:space:]')
  rm -f "$req"

  record() {
    printf '%s %s %s\n' "$(date +%s)" "$target" "$1" >"$dir/last.tmp"
    mv -f "$dir/last.tmp" "$dir/last"
  }

  if [[ ! $target =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "overlord-upgrade: the request is not a release version (X.Y.Z); refused"
    exit 2
  fi
  if [ -n "$stale" ]; then
    echo "overlord-upgrade: request for $target is older than 10 minutes; refused"
    record 3
    exit 3
  fi

  parts=$(mktemp -d)
  trap 'rm -rf "$parts"' EXIT
  origin='^https?://apt[.]sherpas[.]com(:[0-9]+)?(/|$)'
  for f in "$sources"/*.list; do
    [ -f "$f" ] || continue
    awk -v origin="$origin" '
      {
        entry = $0
        sub(/#.*/, "", entry)
        if (!sub(/^[[:space:]]*deb[[:space:]]+/, "", entry)) next
        if (entry ~ /^\[/ && !sub(/^\[[^]]*\][[:space:]]+/, "", entry)) next
        split(entry, fields)
        if (tolower(fields[1]) ~ origin) print
      }
    ' "$f" >>"$parts/sherpas.list"
  done
  for f in "$sources"/*.sources; do
    [ -f "$f" ] || continue
    # URIs can share a field and continue onto later lines. Retain the stanza's
    # other fields (notably Signed-By), but emit only matching URI tokens.
    awk -v origin="$origin" '
      function retain(line,    items, count, i) {
        count = split(line, items)
        for (i = 1; i <= count; i++)
          if (tolower(items[i]) ~ origin) uris = uris " " items[i]
      }
      function flush() {
        if (uris != "") printf "%sURIs:%s\n\n", body, uris
        body = uris = ""
        in_uris = 0
      }
      { sub(/\r$/, "") }
      /^[[:space:]]*$/ { flush(); next }
      /^#/ { next }
      tolower($0) ~ /^uris:/ {
        retain(substr($0, index($0, ":") + 1))
        in_uris = 1
        next
      }
      /^[ \t]/ && in_uris { retain($0); next }
      { in_uris = 0; body = body $0 "\n" }
      END { flush() }
    ' "$f" >>"$parts/sherpas.sources"
  done
  find "$parts" -type f -empty -delete
  if [ -z "$(ls -A "$parts")" ]; then
    echo "overlord-upgrade: no source in $sources names apt.sherpas.com; refused"
    record 4
    exit 4
  fi

  export DEBIAN_FRONTEND=noninteractive
  only_sherpas=(-o Dir::Etc::SourceList=/dev/null -o Dir::Etc::SourceParts="$parts")
  follow=()
  if [ -f "$dir/follow-central" ] && [ ! -L "$dir/follow-central" ]; then
    follow=(--allow-downgrades --allow-change-held-packages)
    echo "overlord-upgrade: a node following its central: $target may be older, and the package may be held"
  fi
  rc=0
  echo "overlord-upgrade: apt-get update, apt.sherpas.com alone"
  apt-get -q -o DPkg::Lock::Timeout=600 "${only_sherpas[@]}" -o APT::Get::List-Cleanup=0 update || rc=$?
  if [ "$rc" -eq 0 ]; then
    echo "overlord-upgrade: apt-get install overlord=$target, from apt.sherpas.com alone"
    apt-get -q -y -o DPkg::Lock::Timeout=600 "${only_sherpas[@]}" \
      -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold \
      install --no-install-recommends "${follow[@]}" "overlord=$target" || rc=$?
  fi
  record "$rc"
  echo "overlord-upgrade: end $(date -u +%Y-%m-%dT%H:%M:%SZ), exit $rc"
  exit "$rc"
}
