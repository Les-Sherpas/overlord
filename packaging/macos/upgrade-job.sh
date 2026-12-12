#!/bin/bash
# The one job of the upgrade LaunchAgent (io.spare-cycles.overlord.upgrade): one `overlord upgrade --apply`, to the release
# overlord asked for. It runs outside the core job, so the core restart the upgrade performs cannot kill it.
#
# The plist runs the copy at $OVERLORD_ROOT/upgrade/upgrade-job.sh, never a file under `current`: packaging/macos/install
# writes it from the tree it installs, and each successful `--apply` replaces it with the copy in the tree whose overlord
# ran that apply (crates/overlord/src/upgrade/run.rs). A release runs the overlord `current` holds; a rollback runs the
# overlord of `previous`, the version that ran before `current`: one that answers /healthz but cannot apply cannot stop
# its rollback. A `previous` from before the cutover (a TS tree, no `bin/overlord`) cannot run a rollback: refused.
#
# The contract with overlord (crates/overlord/src/upgrade/queue.rs), under $OVERLORD_STATE_DIR/upgrade:
#   queue/request  one release version X.Y.Z, or `rollback`, renamed into queue/ by overlord; launchd starts this job while queue/
#                  holds anything. Taken by renaming it out of the queue before anything runs: overlord takes back a
#                  request nobody took within 30 s with the same rename, so exactly one side owns it. A request older
#                  than 10 minutes sat out an overlord that could not take it back: refused, never run, since it would
#                  install an old release.
#   last           "<epoch seconds> <request> <exit code>" once a run with a valid request ends: what overlord reads back.
# Output goes to the job's StandardOutPath ($OVERLORD_STATE_DIR/logs/upgrade.log).
#
# One brace group, read whole before any of it runs: an upgrade replaces the file this is read from.
{
  set -euo pipefail
  state=${OVERLORD_STATE_DIR:-$HOME/.local/state/overlord}/upgrade
  root=${OVERLORD_ROOT:-$HOME/.local/share/overlord}
  queue=$state/queue
  req=$state/taken
  mkdir -p "$queue"

  # launchd starts this job again every 10 s while queue/ is not empty: anything but a request goes.
  find "$queue" -mindepth 1 -maxdepth 1 ! -name request -exec rm -rf {} +
  # No request (overlord took it back first, or a stray woke the job): nothing to run.
  mv "$queue/request" "$req" 2>/dev/null || exit 0

  echo "overlord-upgrade: start $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  stale=$(find "$req" -mmin +10)
  target=$(tr -d '[:space:]' <"$req")
  rm -f "$req"

  record() {
    printf '%s %s %s\n' "$(date +%s)" "$target" "$1" >"$state/last.tmp"
    mv -f "$state/last.tmp" "$state/last"
  }

  if [[ ! $target =~ ^([0-9]+\.[0-9]+\.[0-9]+|rollback)$ ]]; then
    echo "overlord-upgrade: request '$target' is neither a release version (X.Y.Z) nor rollback; refused"
    exit 2
  fi
  if [ -n "$stale" ]; then
    echo "overlord-upgrade: request for $target is older than 10 minutes; refused"
    record 3
    exit 3
  fi

  # Each version runs its own binary (`bin/overlord`).
  tree=$root/current
  if [ "$target" = rollback ] && [ -e "$root/previous" ]; then
    if [ ! -x "$root/previous/bin/overlord" ]; then
      echo "overlord-upgrade: $root/previous has no bin/overlord (a pre-cutover TS tree): no rollback to it; refused"
      record 4
      exit 4
    fi
    tree=$root/previous
  fi
  echo "overlord-upgrade: $tree upgrade --apply $target"
  rc=0
  "$tree/bin/overlord" upgrade --apply "$target" || rc=$?
  record "$rc"
  echo "overlord-upgrade: end $(date -u +%Y-%m-%dT%H:%M:%SZ), exit $rc"
  exit "$rc"
}
