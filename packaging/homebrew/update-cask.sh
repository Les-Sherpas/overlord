#!/usr/bin/env bash
# Writes the tap's Casks/overlord.rb for Overlord <version>: the template (packaging/homebrew/overlord.rb) with its
# one version line and its one sha256 line filled in.
#
#   update-cask.sh <version> <sha256> <template> <path to Casks/overlord.rb>
set -euo pipefail

usage="usage: update-cask.sh <version> <sha256> <template> <cask>"
version="${1:?$usage}"
sum="${2:?$usage}"
template="${3:?$usage}"
cask="${4:?$usage}"

[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "FATAL: $version is not X.Y.Z" >&2; exit 1; }
[[ "$sum" =~ ^[0-9a-f]{64}$ ]] || { echo "FATAL: $sum is not a sha256" >&2; exit 1; }
# Anything else and the cask's shape changed under this script: rewriting it blind could point it anywhere.
[ "$(grep -cE '^  version "[^"]*"$' "$template")" = 1 ] \
  && [ "$(grep -cE '^  sha256 "[0-9a-f]{64}"$' "$template")" = 1 ] \
  || { echo "FATAL: $template needs exactly one version line and one sha256 line" >&2; exit 1; }

# A dispatch for an older tag must not walk every Mac back to it. No cask yet: the first release creates it.
if [ -f "$cask" ]; then
  current="$(sed -nE 's/^  version "([^"]*)"$/\1/p' "$cask")"
  [ -n "$current" ] || { echo "FATAL: $cask has no version line" >&2; exit 1; }
  [ "$(printf '%s\n%s\n' "$current" "$version" | sort -V | tail -n1)" = "$version" ] \
    || { echo "FATAL: $cask ships $current, newer than $version" >&2; exit 1; }
fi

mkdir -p "$(dirname "$cask")"
sed -E \
  -e "s/^  version \"[^\"]*\"$/  version \"$version\"/" \
  -e "s/^  sha256 \"[0-9a-f]{64}\"$/  sha256 \"$sum\"/" \
  "$template" >"$cask.new"
mv "$cask.new" "$cask"
grep -nE '^  (version|sha256) ' "$cask"
