#!/usr/bin/env bash
# `build-deb.sh <tag> <commit> <binary> <ecluse-binary> <web-dist> <out-dir>`: packs a built overlord (the release
# binary, écluse's, and the web bundle's dist/) into <out-dir>/overlord_X.Y.Z_<arch>.deb with nfpm
# (packaging/linux/nfpm.yaml), <arch> the binary's
# own (amd64 or arm64, read from its ELF header). The version is the
# tag's, and /opt/overlord/version.json says it with the tag and the commit, as macOS's runtime tree does. nfpm is a
# pinned, checksummed download into a temporary directory unless the pinned version is on PATH. The archive's
# timestamps follow SOURCE_DATE_EPOCH when it is set.
set -euo pipefail
[ $# -eq 6 ] || { echo "usage: build-deb.sh <vX.Y.Z> <commit> <binary> <ecluse-binary> <web-dist> <out-dir>" >&2; exit 2; }
tag=$1 commit=$2 binary=$3 ecluse=$4 web=$5 out=$6
version=${tag#v}
[[ $tag == v* && $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "FATAL: $tag is not a vX.Y.Z tag" >&2; exit 1; }
[[ $commit =~ ^[0-9a-f]{40}$ ]] || { echo "FATAL: $commit is not a 40-hex commit" >&2; exit 1; }
[ -x "$binary" ] && [ -x "$ecluse" ] && [ -d "$web" ] || { echo "FATAL: $binary, $ecluse or $web is missing" >&2; exit 1; }
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# e_machine, the ELF header's little-endian u16 at offset 18: 62 x86-64, 183 AArch64.
case "$(od -An -tu2 -j18 -N2 "$binary" | tr -d ' ')" in
  62) deb_arch=amd64 ;;
  183) deb_arch=arm64 ;;
  *) echo "FATAL: $binary is neither an x86-64 nor an AArch64 ELF" >&2; exit 1 ;;
esac

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
nfpm_version=2.43.0
# An nfpm on PATH is used only at the pinned version; any other is replaced by the pinned, checksummed download.
if ! { command -v nfpm >/dev/null && nfpm --version 2>/dev/null | grep -qF "$nfpm_version"; }; then
  case "$(uname -m)" in
    x86_64) arch=x86_64; sum=a80d5f724ed70b192ffa8a2bde469c013cef559c8afa3441eb51dd9a918beb6b ;;
    aarch64 | arm64) arch=arm64; sum=cfafa3bee852c45a52f2ebbfb063d715235f934d082dc64301a1b9957f3a4032 ;;
    *) echo "FATAL: no pinned nfpm for $(uname -m)" >&2; exit 1 ;;
  esac
  name="nfpm_${nfpm_version}_Linux_${arch}.tar.gz"
  curl -fsSLo "$tmp/$name" "https://github.com/goreleaser/nfpm/releases/download/v${nfpm_version}/$name"
  echo "$sum  $tmp/$name" | sha256sum --check --strict
  tar -xzf "$tmp/$name" -C "$tmp" nfpm
  export PATH="$tmp:$PATH"
fi

printf '{"version":"%s","tag":"%s","commit":"%s"}\n' "$version" "$tag" "$commit" >"$tmp/version.json"
mkdir -p "$out"
# nfpm reads the config as written: the paths are substituted here, not left to its environment expansion.
sed -e "s|\${OVERLORD_VERSION}|$version|" \
  -e "s|\${OVERLORD_ARCH}|$deb_arch|" \
  -e "s|\${OVERLORD_BIN}|$(realpath "$binary")|" \
  -e "s|\${ECLUSE_BIN}|$(realpath "$ecluse")|" \
  -e "s|\${OVERLORD_WEB}|$(realpath "$web")|" \
  -e "s|\${OVERLORD_VERSION_JSON}|$tmp/version.json|" \
  -e "s|\${OVERLORD_UNIT}|$here/overlord.service|" \
  -e "s|\${OVERLORD_UPGRADE_SCRIPT}|$here/overlord-upgrade.sh|" \
  -e "s|\${OVERLORD_UPGRADE_SERVICE}|$here/overlord-upgrade.service|" \
  -e "s|\${OVERLORD_UPGRADE_PATH}|$here/overlord-upgrade.path|" \
  -e "s|\${OVERLORD_POSTINST}|$here/overlord.postinst|" \
  -e "s|\${OVERLORD_PRERM}|$here/overlord.prerm|" \
  "$here/nfpm.yaml" >"$tmp/nfpm.yaml"
nfpm package --config "$tmp/nfpm.yaml" --packager deb --target "$out/overlord_${version}_${deb_arch}.deb"
