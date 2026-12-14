#!/usr/bin/env bash
# The macOS test gate, one convention for `main / macos` (main.yml) and `pr / test-macos` (pr.yml): `macos-test.sh
# build`, then `macos-test.sh test` as a separate step, so a broken build stops before the test run. Both run under the
# same RUSTFLAGS, so the test step reuses the build's artifacts.
#
# RUSTFLAGS: the `overlord` lib test binary's __eh_frame passes the 16 MB limit of Apple's compact unwind table, so ld
# prints `__eh_frame section too large`, which rustc reports as the linker_messages lint. Unwinding still works (the
# `-no_compact_unwind` flag broke it: SIGABRT in tests that panic on purpose). The lint has no finer switch, so this
# allows every linker warning on macOS; Linux keeps denying them.
set -euo pipefail
. "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/macos-env.sh"
export RUSTFLAGS="-A linker_messages"

case "${1:-}" in
  build) CARGO_BUILD_WARNINGS=deny cargo build --locked --workspace --all-targets ;;
  test) cargo nextest run --locked --workspace --no-fail-fast ;;
  *) echo "usage: macos-test.sh build|test" >&2; exit 2 ;;
esac
