#!/usr/bin/env bash
# The run's own target/, taken from and given back to a pool of warm ones, and the agent's few build slots:
# `linux-target-rust.sh claim|prune-stale|check-stale <log>|release|slot <command…>`.
#
# Runs of linux-rust.yaml build at the same time on one agent, so no two of them may write one target/. The pool,
# $CI_TARGET_POOL, holds warm target dirs nobody uses. `claim` (before the tools step) moves the newest one to the run's
# $CARGO_TARGET_DIR with one rename, which only one run can win (ext4 has no reflinks, and copying the whole target/ on
# every run would cost disk writes and time); with none free, the run starts from an empty target/ and adds one to the
# pool. `release` (last step) moves it back, or deletes it when the pool is full, the dir has grown past the cap or the
# disk has less than its free floor left, so an agent never fills its disk. A killed run never releases: `claim`'s
# janitor deletes run dirs older than three hours.
#
# Freshness: cargo calls a workspace crate fresh when its sources are older than its last build. A pooled target/ can
# hold a build of another branch made after this run's clone (the clone waits in the queue), so `claim` touches every
# source file of the checkout: they are then newer than anything in the claimed target/, and every workspace crate is
# rebuilt from this run's sources, incrementally. Registry crates are keyed by version and checksum, never by mtime.
#
# Coverage objects: `cargo llvm-cov report` reads every executable of a workspace target it finds under
# target/llvm-cov-target (deps/ and, in cargo's build-dir layout, debug/build/<package>/<hash>/out/), and
# `cargo llvm-cov nextest --no-report` (the build and test steps) never cleans the old ones. A pooled target/ keeps the
# test executables of every earlier tree it built (build/overlord/<old hash>/out/overlord-<old hash>), and each adds
# never-hit lines and functions to the report (a dir 5 GiB large measured 72150 lines, one of 13 GiB with three
# generations 75196: coverage 88.2% then 83.8% on one tree), and the next run claims that dir and keeps them. `claim`
# stamps the claim; `prune-stale`, run once the build is done, deletes every executable older than the stamp named like
# one built after it (hash and extension left out): the build relinked every workspace target from the sources `claim`
# touched, and registry crates, never rebuilt, never match. `check-stale <log>`, run by `just coverage-rust-report` in CI
# on the report's verbose log, reads the objects the report itself was given and fails naming any older than the stamp.
#
# Slots: an agent has 16 threads and up to 8 workflows; four Rust gates building and testing at once pushed r1's load to
# 37 and made a timing test flake. Every cargo step runs through `slot`, which holds one of $slots flock files on the
# volume for exactly that command, so at most $slots gate steps run at once on an agent and the others wait in the queue.
# A lock lives as long as its process, and each step is its own container: a run holds a slot per step, never across.
set -euo pipefail
. .woodpecker/scripts/linux-env-rust.sh

pool_max=6
cap_gib=40
free_floor_gib=100
slots=3
trash="$CI_CACHE_ROOT/trash"

# Deleting a dir another run could claim first renames it into the trash, so a claim never gets a half-deleted one.
discard() {
  local away
  away="$trash/$(basename "$1").$$.$RANDOM"
  mv "$1" "$away" 2>/dev/null && rm -rf "$away"
  return 0
}

claim() {
  mkdir -p "$CI_TARGET_POOL" "$CI_CACHE_ROOT/runs" "$trash"
  # Two janitors can race on one dir: a vanished file is no failure.
  find "$CI_CACHE_ROOT/runs" "$trash" -mindepth 1 -maxdepth 1 -mmin +180 -exec rm -rf {} + 2>/dev/null || true
  # Releases race on the pool's size; the oldest past the cap go here.
  ls -1t "$CI_TARGET_POOL" | tail -n +$((pool_max + 1)) | while read -r old; do discard "$CI_TARGET_POOL/$old"; done

  # The single shared target/ of the serialized workflow joins the pool. A branch still on that workflow holds
  # /cache/rust/lock through each cargo step and recreates target/ when it is gone: the move happens only while nobody
  # holds that lock (never waiting for one), and that branch's next step starts empty (correct, only slower).
  if [ -d "$CI_CACHE_ROOT/target" ]; then
    flock -n "$CI_CACHE_ROOT/lock" mv -T "$CI_CACHE_ROOT/target" "$CI_TARGET_POOL/legacy-$CI_PIPELINE_NUMBER" 2>/dev/null || true
  fi

  rm -rf "$CI_RUN_ROOT"
  mkdir -p "$HOME"
  local claimed=""
  for warm in $(ls -1t "$CI_TARGET_POOL"); do
    if mv -T "$CI_TARGET_POOL/$warm" "$CARGO_TARGET_DIR" 2>/dev/null; then claimed=$warm; break; fi
  done
  if [ -n "$claimed" ]; then
    echo "target/: warm, from the pool's $claimed ($(ls -1 "$CI_TARGET_POOL" | wc -l) left in the pool)"
  else
    echo "target/: cold, the pool has no free target dir"
    mkdir -p "$CARGO_TARGET_DIR"
  fi
  forget_coverage
  touch "$CI_RUN_ROOT/claimed"

  git ls-files -z --cached --others --exclude-standard | xargs -0 -r touch -c --
}

# cargo-llvm-cov writes one .profraw per test process (about 5 GiB a run) and `just test` never deletes them: kept, they
# would fill every pooled target/ and count an earlier run's coverage in the next run's report.
forget_coverage() {
  find "$CARGO_TARGET_DIR" -name '*.profraw' -delete
}

claim_stamp() {
  local stamp="$CI_RUN_ROOT/claimed"
  [ -f "$stamp" ] || { echo "no claim stamp at $stamp: the target step did not run" >&2; return 2; }
  echo "$stamp"
}

# Executables under llvm-cov-target older than the stamp whose name, without hash, extension or lib prefix, is the name of
# one built after it. Build scripts are left alone: every crate has one, and the report does not read them.
stale_executables() {
  local stamp objects="$CARGO_TARGET_DIR/llvm-cov-target"
  stamp=$(claim_stamp)
  [ -d "$objects" ] || { echo "no $objects: build with cargo llvm-cov first" >&2; return 2; }
  { find "$objects" \( -name incremental -o -name .fingerprint \) -prune -o -type f -perm -u+x -newer "$stamp" -printf 'new %p\n'
    find "$objects" \( -name incremental -o -name .fingerprint \) -prune -o -type f -perm -u+x ! -newer "$stamp" -printf 'old %p\n'
  } | awk '
    { name = $2; sub(/.*\//, "", name); sub(/\..*/, "", name); sub(/-[0-9a-f]+$/, "", name); sub(/^lib/, "", name) }
    name ~ /^build[-_]script[-_]/ { next }
    $1 == "new" { built[name] = 1; next }
    { old[$2] = name }
    END { for (path in old) if (old[path] in built) print path }'
}

prune_stale() {
  local stale
  stale=$(stale_executables)
  echo "$stale" | sed '/^$/d' | wc -l | xargs echo "stale instrumented executables deleted:"
  echo "$stale" | sed '/^$/d' | xargs -r rm -f --
}

# Fails when the coverage report read an object this run did not build: a message, not a coverage mystery. <log> holds
# `cargo llvm-cov report -v`'s output, whose llvm-cov command line names each object after `-object`.
check_stale() {
  local log=${1:?usage: check-stale <cargo llvm-cov report -v log>} stamp objects stale
  stamp=$(claim_stamp)
  objects=$(tr -s ' \t`"'"'" '\n' < "$log" | awk 'take { print; take = 0 } $0 == "-object" { take = 1 }' | sort -u)
  [ -n "$objects" ] || { echo "no -object in $log: cannot tell which objects the coverage report read" >&2; return 1; }
  echo "$objects" | wc -l | xargs echo "objects the coverage report read:"
  stale=$(echo "$objects" | while read -r file; do [ "$file" -nt "$stamp" ] || echo "$file"; done)
  [ -z "$stale" ] && return 0
  echo "the coverage report read objects this run did not build (older than the claim stamp $stamp):" >&2
  echo "$stale" >&2
  echo "a pooled target/ must not carry an earlier tree's objects into the report: prune-stale missed these" >&2
  return 1
}

release() {
  [ -d "$CARGO_TARGET_DIR" ] || { rm -rf "$CI_RUN_ROOT"; return 0; }
  local used_gib in_pool free_gib
  forget_coverage
  used_gib=$(( $(du -sk "$CARGO_TARGET_DIR" | cut -f1) / 1024 / 1024 ))
  in_pool=$(ls -1 "$CI_TARGET_POOL" | wc -l)
  free_gib=$(( $(df -Pk "$CI_CACHE_ROOT" | awk 'NR == 2 { print $4 }') / 1024 / 1024 ))
  echo "target/: ${used_gib} GiB (cap ${cap_gib} GiB); pool: ${in_pool} of ${pool_max}; disk: ${free_gib} GiB free (floor ${free_floor_gib} GiB)"
  if [ "$used_gib" -lt "$cap_gib" ] && [ "$in_pool" -lt "$pool_max" ] && [ "$free_gib" -ge "$free_floor_gib" ]; then
    touch "$CARGO_TARGET_DIR"
    mv -T "$CARGO_TARGET_DIR" "$CI_TARGET_POOL/$CI_PIPELINE_NUMBER"
    echo "back in the pool as $CI_PIPELINE_NUMBER"
  else
    echo "deleted: over the cap, the pool is full or the disk is under its free floor"
  fi
  rm -rf "$CI_RUN_ROOT"
}

# Runs "$@" holding one of the agent's slots. `flock -o` keeps the lock in flock's own process, so a process the command
# leaves behind cannot hold the slot after the command ends.
slot() {
  local start=$SECONDS told="" i rc
  while :; do
    for i in $(seq 1 "$slots"); do
      rc=0
      flock -n -o -E 211 "$CI_CACHE_ROOT/slot.$i" \
        bash -c 'echo "slot $1 of $2 after $3 s waiting: ${*:4}"; exec "${@:4}"' _ "$i" "$slots" "$((SECONDS - start))" "$@" \
        || rc=$?
      [ "$rc" -eq 211 ] || return "$rc"
    done
    [ -n "$told" ] || { echo "all $slots Rust slots of this agent are busy: waiting for one"; told=1; }
    sleep 5
  done
}

case "${1:-}" in
  claim) claim ;;
  release) release ;;
  prune-stale) prune_stale ;;
  check-stale) shift; check_stale "$@" ;;
  slot) shift; slot "$@" ;;
  *) echo "usage: linux-target-rust.sh claim|prune-stale|check-stale <log>|release|slot <command…>" >&2; exit 2 ;;
esac
