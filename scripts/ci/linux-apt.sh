#!/usr/bin/env bash
# Publishes the overlord deb of one release to the apt repository https://apt.sherpas.com, suite `overlord`
# (.github/workflows/release.yml, job `apt`, once publish attached overlord_X.Y.Z_amd64.deb to the release). Twin:
# Les-Sherpas/mimic's linux-apt.sh, the same logic with SUITE=mimic for mimic-proxyd_X.Y.Z_{amd64,arm64}.deb; a change
# here belongs there too.
#
# The repository is the bucket APT_BUCKET (private, served through CloudFront). Its pool/<suite>/
# holds the debs; this script syncs the pool down, adds the new debs, keeps the newest five versions per package and
# architecture, rebuilds the indexes (Packages, Packages.gz per architecture; Release), and has them signed (InRelease,
# and Release.gpg detached and armored). It uploads the pool and immutable by-hash indexes before publishing the new
# signed metadata. Old by-hash index generations are kept. Then it checks the upload, waits for invalidation, and only
# then removes the pruned debs from the pool.
# Two publishes on the same suite at once can each upload indexes that lack the other's deb: after the dists upload the
# script reads back each architecture's Packages from the bucket and fails if the new deb is not listed (a lost race is
# then visible, and re-running the job fixes it).
# Retention sorts versions with sort -V, which assumes plain X.Y.Z versions (release-please's tags).
# Debs are immutable: a deb's name carries its package, version and architecture, so a publish never replaces one, and a
# deb of that name already in the pool with other content fails the run (a packaging change needs a new version). Only
# /dists is invalidated: no pool object changes under a cached index, and the pruned debs are removed only after it.
# The credential broker's public listener (SESAME_URL, SESAME_AUTH=github-actions: the job's OIDC token proves the
# workload overlord-release, federated to the `release` environment's subject) vends ≤ 1 h credentials of the AWS role
# apt-publisher, and its signing oracle (`sesame apt-sign`) signs Release with the apt key (fingerprint below), which
# never leaves the broker. The oracle takes the repository and the commit from the OIDC token and the tag from --tag,
# and signs only when GitHub shows that tag pointing at that commit on protected main: a run's token names the tag's
# commit on the push to main that cut it, and on a workflow_dispatch from the tag ref, never on one from a branch.
# The oracle's InRelease and Release.gpg are checked against the pinned public key scripts/ci/sherpas-apt.asc (the one
# the servers trust) before anything is uploaded, and InRelease must carry exactly the Release built here.
# APT_DISTRIBUTION_ID is the CloudFront distribution in front of the bucket (the release environment's variable
# APT_CLOUDFRONT_DISTRIBUTION_ID). A dry run (DRY_RUN=1) checks the deb and stops before any credential.
set -euo pipefail

[ "${CI_PIPELINE_EVENT:?}" = tag ] || { echo "FATAL: $CI_PIPELINE_EVENT is no event this ships on: only a tag run publishes" >&2; exit 1; }
tag=${CI_COMMIT_TAG:?}
version="${tag#v}"
[[ $tag == v* && $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "FATAL: $tag is not a vX.Y.Z tag" >&2; exit 1; }
if [ "${GITHUB_EVENT_NAME:?}" = workflow_dispatch ] && [ "${GITHUB_REF:?}" != "refs/tags/$tag" ]; then
  echo "FATAL: this run was dispatched on $GITHUB_REF: the apt oracle signs a dispatched run only from the tag ref; dispatch release.yml on refs/tags/$tag" >&2
  exit 1
fi
# The oracle reads the commit from the OIDC token; a CI_COMMIT_SHA would reach `sesame apt-sign` as --commit.
unset CI_COMMIT_SHA

suite=overlord
package=overlord
arches="amd64"
signing_fpr=A6D2F762384B4A56BE2A6CD5AE031DE1B9198EFD
repo=${CI_REPO:?}
sesame=${RUNNER_TEMP:?}/sesame
: "${APT_DISTRIBUTION_ID:?the release environment variable APT_CLOUDFRONT_DISTRIBUTION_ID is empty}"
: "${APT_BUCKET:?APT_BUCKET is empty}"
publish=1
case ${DRY_RUN:-} in '' | 0 | false) ;; *) publish=0 ;; esac

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# The deb this run built (publish attached it), or the one the release already carries.
mkdir -p "$work/debs"
for arch in $arches; do
  name="${package}_${version}_${arch}.deb"
  if [ -f "dist/deb/$name" ]; then
    cp "dist/deb/$name" "$work/debs/"
  else
    gh release download "$tag" --repo "$repo" --dir "$work/debs" --pattern "$name"
  fi
  deb="$work/debs/$name"
  [ -s "$deb" ] || { echo "FATAL: release $tag lacks $name" >&2; exit 1; }
  [ "$(dpkg-deb -f "$deb" Package)" = "$package" ] || { echo "FATAL: $deb is not $package" >&2; exit 1; }
  [ "$(dpkg-deb -f "$deb" Version)" = "$version" ] || { echo "FATAL: $deb is not version $version" >&2; exit 1; }
  [ "$(dpkg-deb -f "$deb" Architecture)" = "$arch" ] || { echo "FATAL: $deb is not $arch" >&2; exit 1; }
done
if [ "$publish" != 1 ]; then echo "dry run: $package $version checked, nothing published to $suite"; exit 0; fi

aws_env=$("$sesame" aws apt-publisher --export)
eval "$aws_env"
unset aws_env
export AWS_DEFAULT_REGION=eu-west-3

# The public key the servers trust, alone in a throwaway keyring: the oracle's signatures are verified against it.
export GNUPGHOME="$work/gnupg"
mkdir -m 0700 "$GNUPGHOME"
gpg --batch --quiet --import scripts/ci/sherpas-apt.asc
fpr="$(gpg --batch --with-colons --list-keys | awk -F: '$1 == "fpr" { print $10; exit }')"
[ "$fpr" = "$signing_fpr" ] || { echo "FATAL: scripts/ci/sherpas-apt.asc is $fpr, not $signing_fpr" >&2; exit 1; }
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
    -o APT::FTPArchive::Release::Acquire-By-Hash=yes \
    release . > "$work/Release"
)
mv "$work/Release" "dists/$suite/Release"
# The broker signs, only once it has checked on GitHub that the tag points at the OIDC token's commit on main; the
# private key never reaches this step.
"$sesame" apt-sign apt-signing-key --tag "$tag" --release "dists/$suite/Release" \
  --inrelease "dists/$suite/InRelease" --release-gpg "dists/$suite/Release.gpg"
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

# The pool first, without --delete: a client that reads the new indexes finds their debs already there, and the old
# indexes still cached by CloudFront keep finding theirs.
aws s3 sync --no-progress "pool/$suite/" "s3://$APT_BUCKET/pool/$suite/"
dist="s3://$APT_BUCKET/dists/$suite"
# Upload both hashes modern APT clients can select, without deleting objects a cached Release may still reference.
for arch in $arches; do
  dir="main/binary-$arch"
  for name in Packages Packages.gz; do
    index="dists/$suite/$dir/$name"
    hash256=$(sha "$index")
    hash512=$(sha512sum "$index" | awk '{ print $1 }')
    aws s3 cp --no-progress "$index" "$dist/$dir/by-hash/SHA256/$hash256"
    aws s3 cp --no-progress "$index" "$dist/$dir/by-hash/SHA512/$hash512"
  done
done
# Keep the stable index URLs for clients that do not use by-hash. Publish the signed metadata last.
for arch in $arches; do
  dir="main/binary-$arch"
  for name in Packages Packages.gz; do
    aws s3 cp --no-progress "dists/$suite/$dir/$name" "$dist/$dir/$name"
  done
done
for name in Release Release.gpg InRelease; do
  aws s3 cp --no-progress "dists/$suite/$name" "$dist/$name"
done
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
    || { echo "FATAL: $package $version ($arch) is not in s3://$APT_BUCKET/dists/$suite/main/binary-$arch/Packages: another publish overwrote the indexes; re-run this job" >&2; exit 1; }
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
