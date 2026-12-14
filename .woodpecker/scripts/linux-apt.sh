#!/usr/bin/env bash
# Publishes the overlord deb of one release to the apt repository https://apt.sherpas.com, suite `overlord`
# (.woodpecker/linux-apt.yaml, once .github/workflows/release.yml's publish job attached overlord_X.Y.Z_amd64.deb to the
# release). Twin: spare-cycles/mimic's .woodpecker/scripts/linux-apt.sh, the same logic with SUITE=mimic for
# mimic-proxyd_X.Y.Z_{amd64,arm64}.deb; a change here belongs there too.
#
# The repository is the bucket APT_BUCKET (private, served through CloudFront). Its pool/<suite>/
# holds the debs; this script syncs the pool down, adds the new debs, keeps the newest five versions per package and
# architecture, rebuilds the indexes (Packages, Packages.gz per architecture; Release), has them signed (InRelease, and
# Release.gpg detached and armored), then publishes in an order that never leaves cached indexes pointing at a missing
# deb: the pool without --delete, dists/, a check, the invalidation (waited for), and only then the removal of the pruned
# debs from the pool. A deb already in the pool is replaced, so re-running for the same tag is harmless.
# Two publishes on the same suite at once can each upload indexes that lack the other's deb: after the dists upload the
# script reads back each architecture's Packages from the bucket and fails if the new deb is not listed (a lost race is
# then visible, and re-running the pipeline fixes it).
# Retention sorts versions with sort -V, which assumes plain X.Y.Z versions (release-please's tags).
# Debs are immutable: a deb's name carries its package, version and architecture, so a publish never replaces one, and a
# deb of that name already in the pool with other content fails the run (a packaging change needs a new version). Only
# /dists is invalidated: no pool object changes under a cached index, and the pruned debs are removed only after it.
#   tag event  the pushed vX.Y.Z tag; publishes. The tag lands before release.yml has built and attached the deb, so
#              the script waits for it on the release (DEB_WAIT_SECONDS, default 2700) and fails if it never comes.
#   manual     the TAG variable; publishes unless DRY_RUN is set (1): the pool is read and the indexes built, signed and
#              printed, nothing is uploaded. The deb must already be on the release.
# The credential broker (SESAME_URL, SESAME_HANDLE: the sesame_client secret) mints a 1 h installation token (Contents
# read on this repository) for the wait and the download of the release's deb, which reaches gh alone; then ≤ 1 h
# credentials of the AWS role apt-publisher; and its signing oracle (`sesame apt-sign`) signs Release with the apt key
# (fingerprint below), which never leaves the broker. The handle leaves the environment before anything runs and is
# passed to each of those three broker calls alone. The oracle's InRelease and Release.gpg are checked against the pinned
# public key .woodpecker/sherpas-apt.asc (the one the servers trust) before anything is uploaded, and InRelease must
# carry exactly the Release built here.
# APT_DISTRIBUTION_ID (apt_cloudfront_distribution_id) is the CloudFront distribution in front of the bucket; held at the
# placeholder UNSET it stops a publish before it uploads. A dry run still reads the pool, so it needs the AWS role.
set -euo pipefail

publish=1
wait_seconds=0
case ${CI_PIPELINE_EVENT:?} in
  tag)
    tag=${CI_COMMIT_TAG:?}
    wait_seconds=${DEB_WAIT_SECONDS:-2700}
    ;;
  manual)
    tag=${TAG:-}
    case ${DRY_RUN:-} in '' | 0 | false) ;; *) publish=0 ;; esac
    [ -n "$tag" ] || { echo "FATAL: a manual run needs TAG=vX.Y.Z" >&2; exit 1; }
    ;;
  *) echo "FATAL: $CI_PIPELINE_EVENT is no event this ships on" >&2; exit 1 ;;
esac
version="${tag#v}"
[[ $tag == v* && $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "FATAL: $tag is not a vX.Y.Z tag" >&2; exit 1; }
[[ $wait_seconds =~ ^[0-9]+$ ]] || { echo "FATAL: DEB_WAIT_SECONDS=$wait_seconds is not a number of seconds" >&2; exit 1; }

suite=overlord
package=overlord
arches="amd64"
signing_fpr=A6D2F762384B4A56BE2A6CD5AE031DE1B9198EFD
repo=${CI_REPO:?}
sesame=${CI_WORKSPACE:?}/.sesame/sesame
: "${SESAME_HANDLE:?the sesame_client secret is empty}"
: "${APT_DISTRIBUTION_ID:?the apt_cloudfront_distribution_id secret is empty}"
: "${APT_BUCKET:?APT_BUCKET is empty}"
if [ "$publish" = 1 ]; then
  [ "$APT_DISTRIBUTION_ID" != UNSET ] || { echo "FATAL: the apt_cloudfront_distribution_id secret is the placeholder UNSET: nothing was published" >&2; exit 1; }
fi

# The handle leaves the environment now: each broker call gets it alone, so gh, dpkg-deb, apt-ftparchive and the
# uploads never see it.
handle=$SESAME_HANDLE
unset SESAME_HANDLE

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
. .woodpecker/scripts/linux-gh.sh
# Minted right before the wait and the download; gh gets it per call, nothing else sees it. The wait stays well inside
# the token's hour.
app_token=$(SESAME_HANDLE=$handle "$sesame" mint "$repo")
gh() { GH_TOKEN=$app_token command gh "$@"; }
# A deb not attached yet and a failing gh look alike to the loop, so gh's own error is printed on each try: a token or
# network failure shows in the log instead of only as the final timeout.
deadline=$((SECONDS + wait_seconds))
for arch in $arches; do
  name="${package}_${version}_${arch}.deb"
  until assets=$(gh release view "$tag" --repo "$repo" --json assets --jq '.assets[].name') \
    && grep -qxF "$name" <<<"$assets"; do
    [ "$SECONDS" -lt "$deadline" ] \
      || { echo "FATAL: release $tag lacks $name after ${wait_seconds}s: .github/workflows/release.yml did not attach it; once it has, re-run this pipeline (manual, TAG=$tag)" >&2; exit 1; }
    echo "waiting for $name on release $tag"
    sleep 30
  done
done
mkdir -p "$work/debs"
gh release download "$tag" --repo "$repo" --dir "$work/debs" --pattern "${package}_${version}_*.deb"
unset -f gh
unset app_token
for arch in $arches; do
  deb="$work/debs/${package}_${version}_${arch}.deb"
  [ -s "$deb" ] || { echo "FATAL: release $tag lacks ${package}_${version}_${arch}.deb: .github/workflows/release.yml did not attach it; once it has, re-run this pipeline (manual, TAG=$tag)" >&2; exit 1; }
  [ "$(dpkg-deb -f "$deb" Package)" = "$package" ] || { echo "FATAL: $deb is not $package" >&2; exit 1; }
  [ "$(dpkg-deb -f "$deb" Version)" = "$version" ] || { echo "FATAL: $deb is not version $version" >&2; exit 1; }
  [ "$(dpkg-deb -f "$deb" Architecture)" = "$arch" ] || { echo "FATAL: $deb is not $arch" >&2; exit 1; }
done

aws_env=$(SESAME_HANDLE=$handle "$sesame" aws apt-publisher --export)
eval "$aws_env"
unset aws_env
export AWS_DEFAULT_REGION=eu-west-3

# The public key the servers trust, alone in a throwaway keyring: the oracle's signatures are verified against it.
export GNUPGHOME="$work/gnupg"
mkdir -m 0700 "$GNUPGHOME"
gpg --batch --quiet --import .woodpecker/sherpas-apt.asc
fpr="$(gpg --batch --with-colons --list-keys | awk -F: '$1 == "fpr" { print $10; exit }')"
[ "$fpr" = "$signing_fpr" ] || { echo "FATAL: .woodpecker/sherpas-apt.asc is $fpr, not $signing_fpr" >&2; exit 1; }
# Prints the primary-key fingerprint of each valid signature gpg reports for its arguments, and nothing when gpg fails
# or reports any bad, expired, revoked or unverifiable signature beside them.
signers() {
  local status
  status="$(gpg --batch --status-fd 1 "$@" 2>/dev/null)" || return 0
  awk '$1 == "[GNUPG:]" && $2 ~ /^(BADSIG|ERRSIG|EXPSIG|EXPKEYSIG|REVKEYSIG|NO_PUBKEY)$/ { bad = 1 }
    $1 == "[GNUPG:]" && $2 == "VALIDSIG" { fpr = fpr $12 "\n" }
    END { if (!bad) printf "%s", fpr }' <<<"$status"
}

# The pool: what the bucket holds, plus the new debs. A deb of a name already there must be the same bytes.
sha() { sha256sum "$1" | awk '{ print $1 }'; }
apt_root="$work/apt"
pool="$apt_root/pool/$suite"
mkdir -p "$pool"
aws s3 sync --no-progress "s3://$APT_BUCKET/pool/$suite/" "$pool/"
for deb in "$work/debs/"*.deb; do
  name="$(basename "$deb")"
  if [ -e "$pool/$name" ] && [ "$(sha "$pool/$name")" != "$(sha "$deb")" ]; then
    echo "FATAL: $name is in s3://$APT_BUCKET/pool/$suite/ with other content: debs are immutable, a packaging change needs a new version" >&2
    exit 1
  fi
  cp "$deb" "$pool/"
done

# Retention: the newest five versions of each package and architecture stay, and so does every deb of the version being
# published, so a backfilled older tag keeps its own. The rest leave the local pool now and the bucket after the publish;
# their names go to $work/pruned, NUL-separated.
inventory="$work/inventory"
: > "$inventory"
for deb in "$pool"/*.deb; do
  printf '%s\t%s\t%s\t%s\n' "$(dpkg-deb -f "$deb" Package)" "$(dpkg-deb -f "$deb" Architecture)" \
    "$(dpkg-deb -f "$deb" Version)" "$(basename "$deb")" >> "$inventory"
done
pruned="$work/pruned"
: > "$pruned"
prev="" rank=0
while IFS=$'\t' read -r pkg arch ver name; do
  if [ "$pkg $arch" != "$prev" ]; then prev="$pkg $arch" rank=0; fi
  rank=$((rank + 1))
  if [ "$rank" -gt 5 ] && [ "$ver" != "$version" ]; then
    rm -f -- "$pool/$name"
    printf '%s\0' "$name" >> "$pruned"
  fi
done < <(sort -t$'\t' -k1,1 -k2,2 -k3,3Vr "$inventory")

# Indexes. apt-ftparchive --arch does not filter the pool, so each architecture's Packages is built from a staging tree
# holding that architecture's debs under the same pool path (hard links; the Filename field stays pool/<suite>/...).
cd "$apt_root"
for arch in $arches; do
  stage="$work/stage-$arch"
  mkdir -p "$stage/pool/$suite"
  for deb in "$pool"/*.deb; do
    if [ "$(dpkg-deb -f "$deb" Architecture)" = "$arch" ]; then ln "$deb" "$stage/pool/$suite/"; fi
  done
  dir="dists/$suite/main/binary-$arch"
  mkdir -p "$dir"
  (cd "$stage" && apt-ftparchive packages "pool/$suite") > "$dir/Packages"
  gzip -9 -n -c "$dir/Packages" > "$dir/Packages.gz"
done

# Release lists the indexes' hashes, so it is written after them and outside the tree it hashes. Its Suite and Codename
# are the suite the broker's grant names for this repository: the oracle refuses any other.
(
  cd "dists/$suite"
  apt-ftparchive \
    -o APT::FTPArchive::Release::Origin="Les Sherpas" \
    -o APT::FTPArchive::Release::Label="Les Sherpas $suite" \
    -o APT::FTPArchive::Release::Suite="$suite" \
    -o APT::FTPArchive::Release::Codename="$suite" \
    -o APT::FTPArchive::Release::Architectures="$arches" \
    -o APT::FTPArchive::Release::Components=main \
    release . > "$work/Release"
)
mv "$work/Release" "dists/$suite/Release"
# The broker signs; the private key never reaches this step. A dry run signs too, so it proves the grant.
SESAME_HANDLE=$handle "$sesame" apt-sign apt-signing-key --release "dists/$suite/Release" \
  --inrelease "dists/$suite/InRelease" --release-gpg "dists/$suite/Release.gpg"
unset handle
[ "$(signers --verify "dists/$suite/Release.gpg" "dists/$suite/Release")" = "$signing_fpr" ] \
  || { echo "FATAL: Release.gpg from the oracle is not a valid signature of Release by $signing_fpr" >&2; exit 1; }
[ "$(signers --yes -o "$work/InRelease.text" --decrypt "dists/$suite/InRelease")" = "$signing_fpr" ] \
  || { echo "FATAL: InRelease from the oracle is not validly signed by $signing_fpr" >&2; exit 1; }
cmp -s "$work/InRelease.text" "dists/$suite/Release" \
  || { echo "FATAL: InRelease from the oracle does not carry the Release built here" >&2; exit 1; }
echo "== dists/$suite/Release"
cat "dists/$suite/Release"
echo "== pool/$suite"
ls -l "pool/$suite"

if [ "$publish" = 0 ]; then
  echo "dry run: the indexes of $tag are built and signed, nothing uploaded"
  exit 0
fi
# The pool first, without --delete: a client that reads the new indexes finds their debs already there, and the old
# indexes still cached by CloudFront keep finding theirs.
aws s3 sync --no-progress "pool/$suite/" "s3://$APT_BUCKET/pool/$suite/"
aws s3 sync --no-progress "dists/$suite/" "s3://$APT_BUCKET/dists/$suite/" --delete
# Another publish may have uploaded its own indexes in between: the bucket must list the new debs.
for arch in $arches; do
  listed="$work/listed-$arch"
  aws s3 cp --no-progress "s3://$APT_BUCKET/dists/$suite/main/binary-$arch/Packages" "$listed"
  awk -v RS= -v FS='\n' -v p="$package" -v v="$version" -v a="$arch" '
    { p_ok = v_ok = a_ok = 0
      for (i = 1; i <= NF; i++) {
        if ($i == "Package: " p) p_ok = 1
        if ($i == "Version: " v) v_ok = 1
        if ($i == "Architecture: " a) a_ok = 1
      }
      if (p_ok && v_ok && a_ok) found = 1 }
    END { exit !found }' "$listed" \
    || { echo "FATAL: $package $version ($arch) is not in s3://$APT_BUCKET/dists/$suite/main/binary-$arch/Packages: another publish overwrote the indexes; re-run this pipeline" >&2; exit 1; }
done
invalidation="$(aws cloudfront create-invalidation --distribution-id "$APT_DISTRIBUTION_ID" --paths "/dists/$suite/*" \
  --query Invalidation.Id --output text)"
aws cloudfront wait invalidation-completed --distribution-id "$APT_DISTRIBUTION_ID" --id "$invalidation"
# Only now, with no cached index naming them, do the debs pruned above leave the bucket: exactly those keys, so a deb a
# concurrent publish added survives.
while IFS= read -r -d '' name; do
  aws s3 rm "s3://$APT_BUCKET/pool/$suite/$name"
done < "$pruned"
echo "published $package $version to $suite"
