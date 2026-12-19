#!/usr/bin/env bash
# `linux-release-deb.sh prepare|build`: builds overlord_X.Y.Z_<arch>.deb, one phase per step; the workflow's publish job
# attaches it, once every build passed, with the checked copy of scripts/gh-release-asset.ts, never with this file.
# <arch> is DEB_ARCH (amd64 or arm64), the runner's own when unset. Both build on arm64 runners: arm64 natively, amd64
# cross-compiled (x86_64-unknown-linux-gnu, Ubuntu's x86-64 cross gcc and glibc) on ubuntu-22.04-arm, whose glibc 2.35
# is the one the native ubuntu-22.04 build linked against, at half the time (GitHub's x64 runners compile at about half
# the speed of its arm64 ones, v15.3.0: 9m22s against 4m25s). A cross-built binary is run under qemu-user before it is
# packed, and the amd64 server image runs it natively again (scripts/ci/linux-server-image.sh).
# The workflow checks the tag out, so the binary and the web bundle are compiled from the tag's own source tree:
# version.json included. A dry run (DRY_RUN set) builds and checks, nothing attached, even for a release that carries its
# debs (it measures and proves the build; its deb only feeds the run's dry image builds).
# A deb is immutable once attached: a rebuilt binary is not byte-identical, and apt.sherpas.com refuses a deb of a name it
# already holds with other content. A release that already carries overlord_X.Y.Z_<arch>.deb is therefore not built at all
# outside a dry run: the attached deb is the release's, and this succeeds. Nothing is ever replaced (no --clobber).
#
# No phase holds the GitHub App's key.
#   prepare  takes the workflow's read-only token in GH_TOKEN: looks at the release. A release that carries its deb
#            leaves dist/deb/carried.
#   build    no token at all. Runs third-party code (bun install, cargo build.rs and proc macros) without the clone's
#            credentials: the workflow's checkout action leaves none in the environment, and the step adds no token.
#            A deb it built leaves dist/deb/ready, the only case in which the workflow hands it to publish and to the image
#            jobs (publish attaches nothing on a dry run). The web bundle builds beside cargo, its log printed after.
set -euo pipefail

phase=${1:?usage: linux-release-deb.sh prepare|build}
publish=1
case ${CI_PIPELINE_EVENT:?} in
  tag)
    tag=${CI_COMMIT_TAG:?}
    case ${DRY_RUN:-} in '' | 0 | false) ;; *) publish=0 ;; esac
    ;;
  *) echo "FATAL: $CI_PIPELINE_EVENT is no event this builds on" >&2; exit 1 ;;
esac
version="${tag#v}"
[[ $tag == v* && $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "FATAL: $tag is not a vX.Y.Z tag" >&2; exit 1; }

repo=$CI_REPO
here=$PWD
# bun, at the version packaging/pins.lock pins, per runner architecture.
bun=1.4.4
case "$(uname -m)" in
  x86_64) host=amd64 bun_arch=x64 bun_sha256=bf8ccbfb2b0b80159e0f9a6d15c55317add8077534dbc6130a3edb52fccb395c ;;
  aarch64) host=arm64 bun_arch=aarch64 bun_sha256=baa6bb36f51d6e58561e02bbea825038a9df454f673d6d776e8bbf86f8c7850e ;;
  *) echo "FATAL: no deb is built on $(uname -m) (x86_64, aarch64)" >&2; exit 1 ;;
esac
arch=${DEB_ARCH:-$host}
# cross: the Rust target and the Debian cross toolchain's triple when <arch> is not the runner's; empty when native.
case $host/$arch in
  amd64/amd64 | arm64/arm64) cross="" ;;
  # cross_gnu names the tools (x86_64-linux-gnu-gcc) and the sysroot, cross_deb the Debian packages (gcc-x86-64-linux-gnu).
  arm64/amd64) cross=x86_64-unknown-linux-gnu cross_gnu=x86_64-linux-gnu cross_deb=x86-64-linux-gnu cross_pkg=amd64 ;;
  *) echo "FATAL: no $arch deb is built on an $host runner (amd64 natively, arm64 natively or amd64 from arm64)" >&2; exit 1 ;;
esac
deb_name="overlord_${version}_${arch}.deb"
out="$here/dist/deb"
tree=$here

case $phase in
  prepare)
    : "${GH_TOKEN:?prepare reads the release with the workflow token in GH_TOKEN}"
    rm -rf "$out"
    mkdir -p "$out"
    # Immutable: a release that carries its deb keeps it. A failed gh call stops the run: it is not an answer.
    assets="$(gh release view "$tag" --repo "$repo" --json assets --jq '.assets[].name')" \
      || { echo "FATAL: cannot list the assets of $tag" >&2; exit 1; }
    if [ "$publish" = 1 ] && grep -qxF "$deb_name" <<<"$assets"; then
      echo "$tag already carries $deb_name: it is the release's deb, nothing is built or replaced"
      touch "$out/carried"
      exit 0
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
    # Root in a container, the runner user on GitHub's: either can install.
    sudo="" ; [ "$(id -u)" = 0 ] || sudo=sudo
    $sudo apt-get update -qq
    $sudo apt-get install -y -qq --no-install-recommends cmake pkg-config unzip >/dev/null
    if [ -n "$cross" ]; then
      $sudo apt-get install -y -qq --no-install-recommends "gcc-$cross_deb" "g++-$cross_deb" "libc6-dev-$cross_pkg-cross" \
        qemu-user >/dev/null
    fi
    # What a build, which runs code of its dependencies, must not see: any GitHub token, and the credentials the clone
    # left in the environment.
    clean=(env -u GH_TOKEN -u GITHUB_TOKEN -u GIT_CONFIG_COUNT -u GIT_CONFIG_KEY_0 -u GIT_CONFIG_VALUE_0
      -u CI_NETRC_USERNAME -u CI_NETRC_PASSWORD -u CI_NETRC_MACHINE)

    pinned="$(awk '$1 == "binary" && $2 == "bun" { print $3 }' "$tree/packaging/pins.lock")"
    [ "$pinned" = "$bun" ] || { echo "FATAL: $tag pins bun $pinned, this script installs $bun: add its linux sha256s" >&2; exit 1; }
    curl -fsSLo "$tools/bun.zip" "https://github.com/oven-sh/bun/releases/download/bun-v$bun/bun-linux-$bun_arch.zip"
    echo "$bun_sha256  $tools/bun.zip" | sha256sum --check --strict
    unzip -q -o "$tools/bun.zip" -d "$tools"
    install -m 0755 "$tools/bun-linux-$bun_arch/bun" "$tools/bun"
    # The web build's code generation runs `bunx`.
    ln -sf bun "$tools/bunx"
    export PATH="$tools:$PATH"

    # The tag's own toolchain, installed into the image's rustup for this container alone.
    channel="$(sed -n 's/^channel = "\(.*\)"$/\1/p' "$tree/rust-toolchain.toml")"
    export RUSTUP_TOOLCHAIN="$channel" CARGO_TARGET_DIR="$tools/target" TREE="$tree" CROSS="$cross"
    export PATH="/usr/local/cargo/bin:$PATH"
    built="$CARGO_TARGET_DIR/release/overlord"
    if [ -n "$cross" ]; then
      # cc-rs (aws-lc-sys, ring, sqlite, zstd) and the link take the cross gcc; build scripts and proc macros stay native.
      target_env=$(tr '[:lower:]-' '[:upper:]_' <<<"$cross")
      export "CARGO_TARGET_${target_env}_LINKER=$cross_gnu-gcc" "CC_${cross//-/_}=$cross_gnu-gcc" \
        "CXX_${cross//-/_}=$cross_gnu-g++" "AR_${cross//-/_}=$cross_gnu-ar"
      built="$CARGO_TARGET_DIR/$cross/release/overlord"
    fi
    # The web bundle (single-threaded JS, under a minute) builds beside cargo, which keeps every core busy.
    # shellcheck disable=SC2016 # the script is bash's own to expand
    "${clean[@]}" bash -euc 'cd "$TREE/web" && bun install --frozen-lockfile && bun run build' >"$tools/web.log" 2>&1 &
    web=$!
    # shellcheck disable=SC2016 # the script is bash's own to expand
    "${clean[@]}" bash -euc '
      cd "$TREE"
      rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --no-self-update ${CROSS:+--target "$CROSS"}
      cargo build --locked --release -p overlord --bin overlord ${CROSS:+--target "$CROSS"}
    '
    install -m 0755 "$built" "$tools/overlord"
    web_status=0
    wait "$web" || web_status=$?
    echo "--- web build"
    cat "$tools/web.log"
    [ "$web_status" = 0 ] || { echo "FATAL: the web build failed ($web_status)" >&2; exit 1; }

    # The archive's timestamps are the tag commit's, not the build's.
    SOURCE_DATE_EPOCH="$(git -C "$tree" log -1 --format=%ct)"
    export SOURCE_DATE_EPOCH
    packaging/linux/build-deb.sh "$tag" "$commit" "$tools/overlord" "$tree/web/dist" "$out"
    deb="$out/$deb_name"
    dpkg-deb -I "$deb"
    dpkg-deb -c "$deb"
    [ "$(dpkg-deb -f "$deb" Version)" = "$version" ] || { echo "FATAL: the package's version is not $version" >&2; exit 1; }
    [ "$(dpkg-deb -f "$deb" Architecture)" = "$arch" ] || { echo "FATAL: the package's architecture is not $arch" >&2; exit 1; }
    # What the package installs under version.json is what the binary says it is.
    dpkg-deb --fsys-tarfile "$deb" | tar -xO ./opt/overlord/version.json | tee "$tools/version.json"
    grep -q "\"commit\":\"$commit\"" "$tools/version.json"
    # The binary runs and reads the version.json it is packed with: natively, or a cross-built one under qemu-user
    # with the cross toolchain's libc.
    run=()
    if [ -n "$cross" ]; then run=("qemu-${cross%%-*}" -L "/usr/$cross_gnu"); fi
    smoke=$(OVERLORD_VERSION_FILE="$tools/version.json" "${run[@]}" "$tools/overlord" version --no-fetch)
    echo "$smoke"
    [ "$(jq -r .installed <<<"$smoke")" = "$version" ] \
      || { echo "FATAL: the built overlord does not say it is $version" >&2; exit 1; }
    if [ "$publish" != 1 ]; then echo "dry run: $deb built, nothing attached to $tag"; fi
    touch "$out/ready"
    ;;

  *) echo "FATAL: unknown phase $phase: prepare or build" >&2; exit 2 ;;
esac
