#!/bin/sh
# The C compiler `just check-macos` gives the C dependencies' build scripts (libsqlite3-sys, zstd-sys, aws-lc-sys) for
# aarch64-apple-darwin on Linux, where there is no Apple SDK: it writes an empty object for `-o <file>`, `-o<file>` or
# `-Fo<file>` and answers the `cc` crate's `-E` family probe as clang. `cargo check` never links, so those objects are
# never read; every Rust crate is still type-checked for the macOS target. Never use it for a build.
out=""
prev=""
for arg in "$@"; do
  case "$arg" in
    -o?*) out="${arg#-o}" ;;
    -Fo?*) out="${arg#-Fo}" ;;
  esac
  [ "$prev" = "-o" ] && out="$arg"
  prev="$arg"
done
case " $* " in
  *" -E "*)
    echo '#pragma message "clang"'
    echo clang >&2
    exit 0
    ;;
esac
[ -n "$out" ] && : >"$out"
exit 0
