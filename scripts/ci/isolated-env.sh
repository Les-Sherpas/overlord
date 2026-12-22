#!/usr/bin/env bash
# Run a command the way every Rust test runs: in a throwaway home, with none of the caller's own overlord, omp or
# notification variables. `isolated-env.sh <command> [args...]`.
#
# Used by the nextest wrapper (.config/nextest.toml: every test process), `just test`, `just coverage`, `just mutants`
# and the bless recipes, so no way of running the tests (plain, filtered, per-test, mutated) can write the host's live
# state (~/.local/state/overlord, ~/.local/share/overlord, ~/.config, mimic's key file...).
#
# HOME, XDG_CONFIG_HOME, XDG_DATA_HOME, XDG_STATE_HOME, XDG_CACHE_HOME and TMPDIR point into one fresh dir, removed when
# the command ends. OVERLORD_*, NTFY_*, OMP_* and PI_* are unset. The toolchain keeps its real homes (CARGO_HOME,
# RUSTUP_HOME) so a nested cargo or rustup still works.
set -euo pipefail

if [ "$#" -eq 0 ]; then
  echo "isolated-env.sh: no command given; usage: isolated-env.sh <command> [args...]" >&2
  exit 2
fi

real_home="$(cd ~ && pwd)"
: "${CARGO_HOME:=$real_home/.cargo}" "${RUSTUP_HOME:=$real_home/.rustup}"
export CARGO_HOME RUSTUP_HOME

while read -r name; do unset "$name"; done < <(compgen -e | grep -E '^(OVERLORD|NTFY|OMP|PI)_' || true)

# macOS supplies TMPDIR with a trailing slash. Join with exactly one separator.
tmp_base="${TMPDIR:-/tmp}"
while [[ "$tmp_base" == */ ]]; do tmp_base="${tmp_base%/}"; done
root="$(mktemp -d "$tmp_base/overlord-isolated-XXXXXX")"
trap 'rm -rf "$root"' EXIT
mkdir -p "$root/home" "$root/config" "$root/data" "$root/state" "$root/cache" "$root/tmp"

# One variable per sub-directory, set from a table: the variable names stay in data, not in assignments.
for pair in HOME:home XDG_CONFIG_HOME:config XDG_DATA_HOME:data XDG_STATE_HOME:state XDG_CACHE_HOME:cache TMPDIR:tmp; do
  export "${pair%%:*}=$root/${pair#*:}"
done

# Not exec: the trap removes the dir once the command ends. Forward the signals nextest and cargo-mutants send on a timeout.
"$@" <&0 &
child=$!
trap 'kill -TERM "$child" 2>/dev/null || true' TERM INT
status=0
wait "$child" || status=$?
# A forwarded signal interrupts the first wait; wait again for the real exit status.
wait "$child" 2>/dev/null || status=$?
exit "$status"
