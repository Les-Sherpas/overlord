#!/bin/bash
# `build.sh [--tag vX.Y.Z | --version X.Y.Z] [--vault-helper <file>] <out-dir>`: build the macOS arm64 runtime of this checkout's HEAD into
# <out-dir>/overlord-X.Y.Z-darwin-arm64.tar.gz and <out-dir>/SHA256SUMS (bare file names: release assets download flat).
#
# The tarball holds one directory, overlord-X.Y.Z/, laid out as a runtime version (`<root>/versions/X.Y.Z`) is, and
# nothing else: the commit is built in a scratch checkout (`git archive HEAD`), and only what the runtime reads ships:
#   bin/overlord         the release binary (`cargo build --locked --release -p overlord --bin overlord`)
#   bin/overlord-vault-helper  the node's vault helper, built and signed by packaging/release/vault-helper.sh
#   web/dist/            the SPA bundle
#   packaging/macos/     the installer, the LaunchAgent templates and the jobs' scripts (`running_tree` looks for it)
#   packaging/pins.lock  the tool pins, the bun of the tree's own `.bun` among them
#   version.json         {"version", "tag", "commit"}: the installed version and commit read from the tree alone
#   LICENSE, README.md
# The bun that builds it is the one packaging/pins.lock pins, sha256-checked. The install links the tree's own
# `.bun` to that bun under its root (crates/overlord/src/upgrade/runtime.rs).
#
#   --tag vX.Y.Z      a release build (release.yml's macos job): Cargo.toml's version must be X.Y.Z
#   --version X.Y.Z   a dev build under another version, `tag` null (`just scratch`); default: Cargo.toml's version
#   --vault-helper F  ship F, a helper vault-helper.sh already built and signed (release.yml signs it in a step that
#                     holds the Developer ID secrets, which this build's third-party code never sees); default: run
#                     vault-helper.sh here, which signs with Developer ID only when MACOS_SIGNING_P12 is set
#
# CARGO_TARGET_DIR defaults to this checkout's target/; a relative one is relative to this checkout, as in
# packaging/macos/build-app.sh.
set -euo pipefail

usage() {
  echo "usage: build.sh [--tag vX.Y.Z | --version X.Y.Z] [--vault-helper <file>] <out-dir>" >&2
  exit 2
}

tag=
version=
vault_helper=
out=
while [ $# -gt 0 ]; do
  case $1 in
    --tag)
      [ $# -ge 2 ] || usage
      tag=$2
      shift
      ;;
    --version)
      [ $# -ge 2 ] || usage
      version=$2
      shift
      ;;
    --vault-helper)
      [ $# -ge 2 ] || usage
      vault_helper=$2
      shift
      ;;
    -*) usage ;;
    *)
      [ -z "$out" ] || usage
      out=$1
      ;;
  esac
  shift
done
[ -n "$out" ] || usage
[ -z "$tag" ] || [ -z "$version" ] || usage

repo=$(cd "$(dirname "$0")/../.." && pwd)
cargo_version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' "$repo/Cargo.toml" | head -1)
if [ -n "$tag" ]; then
  version=${tag#v}
  [ "$tag" = "v$version" ] || { echo "build: $tag is not a vX.Y.Z tag" >&2; exit 1; }
  [ "$cargo_version" = "$version" ] || {
    echo "build: Cargo.toml's [workspace.package] version is $cargo_version, the tag $tag" >&2
    exit 1
  }
fi
if [ -n "$vault_helper" ]; then
  [ -f "$vault_helper" ] || { echo "build: --vault-helper $vault_helper is not a file" >&2; exit 1; }
  vault_helper=$(cd "$(dirname "$vault_helper")" && pwd)/$(basename "$vault_helper")
fi
version=${version:-$cargo_version}
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "build: '$version' is not X.Y.Z" >&2; exit 1; }
commit=$(git -C "$repo" rev-parse HEAD)

mkdir -p "$out"
out=$(cd "$out" && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/overlord-build.XXXXXX")
trap 'rm -rf "$work"' EXIT
name=overlord-$version
src=$work/src
tree=$work/$name
mkdir -p "$src" "$tree"
echo "build: $name from $commit"
git -C "$repo" archive --format=tar HEAD | tar -x -C "$src"

# The pinned bun, first on PATH with its `bunx` (web/'s scripts call both by name). With no bun row `read` meets EOF
# and fails, which `set -e` would end on in silence: the next line says why instead.
read -r bun_version bun_sha bun_url < <(awk '$1 == "binary" && $2 == "bun" { print $3, $4, $5 }' "$src/packaging/pins.lock") || true
[ -n "${bun_sha:-}" ] || { echo "build: packaging/pins.lock has no bun row" >&2; exit 1; }
bun_url=${bun_url//\{version\}/$bun_version}
curl -fsSL -o "$work/bun.zip" "$bun_url"
got=$(shasum -a 256 "$work/bun.zip" | cut -d' ' -f1)
[ "$got" = "$bun_sha" ] || { echo "build: $bun_url is $got, pins.lock says $bun_sha" >&2; exit 1; }
unzip -q -o "$work/bun.zip" -d "$work/bun"
bun_dir=$work/bun/$(basename "$bun_url" .zip)
ln -sf bun "$bun_dir/bunx"
export PATH="$bun_dir:$PATH"

(cd "$src/web" && bun install --frozen-lockfile && bun run build)

target=${CARGO_TARGET_DIR:-$repo/target}
case $target in /*) ;; *) target=$repo/$target ;; esac
(cd "$src" && CARGO_TARGET_DIR=$target cargo build --locked --release -p overlord --bin overlord)

mkdir -p "$tree/bin" "$tree/web" "$tree/packaging"
install -m 0755 "$target/release/overlord" "$tree/bin/overlord"
# The vault helper (docs/specs/2026-12-06-privileged-access.md section 3): Touch ID and the login keychain for a node's
# vault grants, next to the binary that runs it.
if [ -z "$vault_helper" ]; then
  vault_helper=$work/overlord-vault-helper
  "$src/packaging/release/vault-helper.sh" "$vault_helper"
fi
codesign --verify --strict "$vault_helper"
install -m 0755 "$vault_helper" "$tree/bin/overlord-vault-helper"
cp -R "$src/web/dist" "$tree/web/dist"
cp -R "$src/packaging/macos" "$tree/packaging/macos"
cp "$src/packaging/pins.lock" "$tree/packaging/pins.lock"
cp "$src/LICENSE" "$src/README.md" "$tree/"

if [ -n "$tag" ]; then
  tag_json="\"$tag\""
else
  tag_json=null
fi
printf '{"version":"%s","tag":%s,"commit":"%s"}\n' "$version" "$tag_json" "$commit" >"$tree/version.json"

# The tree's own CLI starts and reads the tree as its install.
OVERLORD_INSTALL_DIR=$tree "$tree/bin/overlord" version --no-fetch >/dev/null

tarball=$name-darwin-arm64.tar.gz
# No AppleDouble files or extended attributes in the archive.
COPYFILE_DISABLE=1 tar --no-xattrs -C "$work" -czf "$out/$tarball" "$name"
(cd "$out" && shasum -a 256 "$tarball" >SHA256SUMS)
cat "$out/SHA256SUMS"
