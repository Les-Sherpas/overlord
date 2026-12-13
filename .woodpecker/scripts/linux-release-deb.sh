#!/usr/bin/env bash
# `linux-release-deb.sh prepare|build`: builds overlord_X.Y.Z_amd64.deb (linux-release-deb.yaml), one phase per step; the
# workflow's attach step uploads it with the checked copy of scripts/gh-release-asset.ts, never with this file.
#   tag event      the pushed vX.Y.Z tag, built from the workspace Woodpecker cloned at it; publishes.
#   manual         the TAG variable; publishes unless DRY_RUN is set (1). Without TAG there is nothing to build.
# The binary and the web bundle are compiled from the tag's own source tree, so a run from any branch (a tag cut before
# packaging/linux/ existed, say) ships exactly that release, version.json included. The packaging itself, packaging/linux/,
# and these scripts come from this pipeline's checkout; on a tag event both are the same commit.
# A deb is immutable once attached: a rebuilt binary is not byte-identical, and apt.sherpas.com refuses a deb of a name it
# already holds with other content. A release that already carries overlord_X.Y.Z_amd64.deb is therefore not built at all:
# the attached deb is the release's, and this succeeds. Nothing is ever replaced (no --clobber).
#
# No phase holds the broker handle: the workflow's mint steps write the tokens with sesame (ci-token.sh, AGENTS.md "CI").
#   prepare  takes release-read (contents read): looks at the release, and on a manual run fetches the tag's tree into
#            dist/tag-tree. A release that carries its deb leaves dist/deb/carried.
#   build    no token at all. Runs third-party code (bun install, cargo build.rs and proc macros) without the clone's
#            credentials, from an empty toolchain, registry, bun cache and target dir: it mounts no cache volume, as
#            one a pull request can write must never reach a release. A deb to publish leaves dist/deb/ready, the only
#            case in which the workflow mints release-write.
set -euo pipefail

phase=${1:?usage: linux-release-deb.sh prepare|build}
publish=1
case ${CI_PIPELINE_EVENT:?} in
  tag) tag=${CI_COMMIT_TAG:?} ;;
  manual)
    tag=${TAG:-}
    case ${DRY_RUN:-} in '' | 0 | false) ;; *) publish=0 ;; esac
    ;;
  *) echo "FATAL: $CI_PIPELINE_EVENT is no event this builds on" >&2; exit 1 ;;
esac
[ -n "$tag" ] || { echo "no TAG variable: nothing to build"; exit 0; }
version="${tag#v}"
[[ $tag == v* && $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "FATAL: $tag is not a vX.Y.Z tag" >&2; exit 1; }

repo=$CI_REPO
here=$PWD
deb_name="overlord_${version}_amd64.deb"
out="$here/dist/deb"
tree=$here
if [ "$CI_PIPELINE_EVENT" = manual ]; then tree="$here/dist/tag-tree"; fi
. .woodpecker/scripts/ci-token.sh

case $phase in
  prepare)
    token=$(ci_token release-read)
    rm -rf "$out"
    mkdir -p "$out"
    . .woodpecker/scripts/linux-gh.sh
    # Immutable: a release that carries its deb keeps it. A failed gh call stops the run: it is not an answer.
    assets="$(GH_TOKEN=$token gh release view "$tag" --repo "$repo" --json assets --jq '.assets[].name')" \
      || { echo "FATAL: cannot list the assets of $tag" >&2; exit 1; }
    if grep -qxF "$deb_name" <<<"$assets"; then
      echo "$tag already carries $deb_name: it is the release's deb, nothing is built or replaced"
      touch "$out/carried"
      exit 0
    fi
    # The tag's own tree. The clone is partial: checking the tag out fetches its files, so the header stays set for
    # both, in this subshell only. git reads it from its environment: an argument would show the token to every process
    # list.
    if [ "$tree" != "$here" ]; then
      (
        export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0="http.https://github.com/.extraheader"
        GIT_CONFIG_VALUE_0="AUTHORIZATION: basic $(printf 'x-access-token:%s' "$token" | base64 | tr -d '\n')"
        export GIT_CONFIG_VALUE_0
        rm -rf "$tree"
        git fetch --no-tags origin "+refs/tags/$tag:refs/tags/$tag"
        git worktree add --detach "$tree" "refs/tags/$tag"
      )
    fi
    stamped="$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$tree/Cargo.toml" | head -1)"
    [ "$stamped" = "$version" ] || { echo "FATAL: $tag's Cargo.toml says $stamped" >&2; exit 1; }
    echo "building $tag ($(git -C "$tree" rev-parse HEAD))"
    ;;

  build)
    if [ -e "$out/carried" ]; then echo "$tag already carries $deb_name: nothing to build"; exit 0; fi
    commit="$(git -C "$tree" rev-parse HEAD)"
    tools="$(mktemp -d)"
    trap 'rm -rf "$tools"' EXIT
    apt-get update -qq
    apt-get install -y -qq --no-install-recommends cmake pkg-config unzip >/dev/null
    # What a build, which runs code of its dependencies, must not see: any GitHub token, and the credentials the clone
    # left in the environment.
    clean=(env -u GH_TOKEN -u GITHUB_TOKEN -u GIT_CONFIG_COUNT -u GIT_CONFIG_KEY_0 -u GIT_CONFIG_VALUE_0
      -u CI_NETRC_USERNAME -u CI_NETRC_PASSWORD -u CI_NETRC_MACHINE)

    # bun, at the version packaging/pins.lock pins for the macOS runtime (same build of it).
    bun=1.4.4
    bun_sha256=bf8ccbfb2b0b80159e0f9a6d15c55317add8077534dbc6130a3edb52fccb395c
    pinned="$(awk '$1 == "binary" && $2 == "bun" { print $3 }' "$tree/packaging/pins.lock")"
    [ "$pinned" = "$bun" ] || { echo "FATAL: $tag pins bun $pinned, this script installs $bun: add its linux sha256" >&2; exit 1; }
    curl -fsSLo "$tools/bun.zip" "https://github.com/oven-sh/bun/releases/download/bun-v$bun/bun-linux-x64.zip"
    echo "$bun_sha256  $tools/bun.zip" | sha256sum --check --strict
    unzip -q -o "$tools/bun.zip" -d "$tools"
    install -m 0755 "$tools/bun-linux-x64/bun" "$tools/bun"
    # The web build's code generation runs `bunx`.
    ln -sf bun "$tools/bunx"
    export PATH="$tools:$PATH"

    # The tag's own toolchain, installed into the image's rustup for this container alone.
    channel="$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$tree/rust-toolchain.toml")"
    export RUSTUP_TOOLCHAIN="$channel" CARGO_TARGET_DIR="$tools/target" TREE="$tree"
    export PATH="/usr/local/cargo/bin:$PATH"
    # shellcheck disable=SC2016 # the script is bash's own to expand
    "${clean[@]}" bash -euc '
      (cd "$TREE/web" && bun install --frozen-lockfile && bun run build)
      cd "$TREE"
      rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --no-self-update
      cargo build --locked --release -p overlord --bin overlord
      install -m 0755 "$CARGO_TARGET_DIR/release/overlord" "$1"
    ' _ "$tools/overlord"

    # The archive's timestamps are the tag commit's, not the build's.
    SOURCE_DATE_EPOCH="$(git -C "$tree" log -1 --format=%ct)"
    export SOURCE_DATE_EPOCH
    packaging/linux/build-deb.sh "$tag" "$commit" "$tools/overlord" "$tree/web/dist" "$out"
    deb="$out/$deb_name"
    dpkg-deb -I "$deb"
    dpkg-deb -c "$deb"
    [ "$(dpkg-deb -f "$deb" Version)" = "$version" ] || { echo "FATAL: the package's version is not $version" >&2; exit 1; }
    # What the package installs under version.json is what the binary says it is.
    dpkg-deb --fsys-tarfile "$deb" | tar -xO ./opt/overlord/version.json | tee "$tools/version.json"
    grep -q "\"commit\":\"$commit\"" "$tools/version.json"
    if [ "$publish" != 1 ]; then echo "dry run: $deb built, nothing attached to $tag"; exit 0; fi
    touch "$out/ready"
    ;;

  *) echo "FATAL: unknown phase $phase: prepare or build" >&2; exit 2 ;;
esac
