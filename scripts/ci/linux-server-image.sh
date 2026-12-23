#!/usr/bin/env bash
# The server images of one release (.github/workflows/release.yml, jobs `servers`, `server-arm64` and `server-index`;
# docs/specs/2026-12-15-server-compose-stack.md), in private ECR (eu-west-3), each under the vX.Y.Z tag and `latest`:
#   overlord-server  one multi-arch index of linux/amd64 (the servers) and linux/arm64 (Mac nodes,
#                    docs/specs/2026-12-15-mac-node-compose.md), each built natively on a runner of its architecture
#   overlord-chrome  linux/amd64 alone (Chrome ships no linux arm64 deb)
# Each published digest (overlord-server's index, and its two per-architecture manifests too) is signed with the KMS key
# alias/overlord-release-signing (no transparency log) and attested with its SLSA provenance. Servers and Mac nodes pull
# a tag and verify the digest docker records for it (an index's own digest; the engine picks its platform's manifest)
# with `overlord-stack upgrade` / `overlord-mac-node pull` against the key overlord-ansible installs
# (roles/stack/files/cosign.pub). The release's IMAGES asset lists the published digests, one `<image>@sha256:…` line
# per image (overlord-server's is the index), without the registry (whose account number lives in no public file).
#   sesame        copies the sesame client out of its pinned image (multi-arch) to $RUNNER_TEMP/sesame
#   vendor        fetches the releases docker/server/Dockerfile pins for this runner's architecture into
#                 docker/server/vendor/ (docker/server/fetch-vendor): the private ones (proxyd, omp) each with a 1 h
#                 sesame token reading that repository alone, the public Vigie with the workflow's read token (GH_TOKEN)
#   prebuild      builds the Dockerfile's server-base (everything but dist/) into the runner's BuildKit cache, while the
#                 deb job still compiles: build then only adds dist/ and the stack's files; holds no credential
#   await-deb     waits until this run's `deb (<arch>)` job passed (the workflow's token, actions: read, in GH_TOKEN): the
#                 image jobs start beside the deb build, and nothing but this wait ties them to it
#   dist          unpacks this runner's architecture's release deb's /opt/overlord into docker/server/dist/ (the image's
#                 overlordd is the apt release's) and runs its overlord; verifies any attached deb against its exact
#                 tag commit before reading it; no credential but the workflow's read token
#   build         builds this runner's architecture's images (amd64: server, chrome; arm64: server) to docker-archive
#                 tarballs dist-images/<image>-<arch>.tar, overlord-server checked by mac-node-image-check.sh; holds no credential
#   push          pushes every tarball in dist-images/ under <image>:vX.Y.Z-<arch> (role image-push-overlord), and writes
#                 each digest to $GITHUB_OUTPUT as <server|chrome>_<arch>; nothing is signed or tagged vX.Y.Z yet
#   publish       if the workflow supplied the attested CARRIED_IMAGES, checks those exact bytes against the current
#                 ECR version digests, without publishing or claiming new provenance. Otherwise checks that the
#                 digests the push jobs handed over match the vX.Y.Z-<arch> tags, assembles the server index, tags
#                 both images vX.Y.Z, signs and attests each (role overlord-signer), and writes dist-images/IMAGES
#                 as the `images` step output for attachment.
#   promote       tags the digests of the newest completed release latest, after verifying its attested RELEASE_IMAGES
#                 against both version tags. The workflow alone chooses the release while holding its global lock.
#   A dry run (DRY_RUN=1) builds without pushing, publishing, or promoting.
# Credentials come from the credential broker's public listener (SESAME_URL, SESAME_AUTH=github-actions): the job's
# GitHub OIDC token proves the sesame workload overlord-release, whose registry entry federates exactly the subject
# repo:Les-Sherpas@80389571/overlord@1494274056:environment:release, so only a job in the `release` environment gets
# them. No fetched credential is printed or written to the workspace (the registry login lives in a
# DOCKER_CONFIG under RUNNER_TEMP). Nothing private leaves a job but the pushed images: no vendor file or image is ever a
# run artifact (this repository is public).
set -euo pipefail

[ "${CI_PIPELINE_EVENT:?}" = tag ] || { echo "FATAL: only a tag run publishes the server images" >&2; exit 1; }
tag=${CI_COMMIT_TAG:?}
version=${tag#v}
[[ $tag == v* && $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "FATAL: $tag is not a vX.Y.Z tag" >&2; exit 1; }
repo=${CI_REPO:?}
sesame=${RUNNER_TEMP:?}/sesame
# The sesame client of release v0.1.13, its linux/amd64 + linux/arm64 index (scripts/verify-release.sh in
# Les-Sherpas/sesame checks a new pin).
sesame_image=public.ecr.aws/q8n4g4f2/sesame@sha256:1465c88e0ceaf573f653eaff1de82916a30c00a0436a040f8f4a931243bd5f8c
ctx=docker/server
# cosign v3.1.6 and crane v0.22.1 (go-containerregistry), per architecture.
case $(uname -m) in
  x86_64)
    arch=amd64 images="overlord-server overlord-chrome"
    cosign_asset=cosign-linux-amd64 cosign_sha256=318a99ade4156a0c4113aa983b46c0a0830fa7896a096c63121ee47b610a94c6
    crane_asset=go-containerregistry_Linux_x86_64.tar.gz
    crane_sha256=0ab7a1d6932a213aed964ce97666c3077fe691c8606413674a8b3e0b9ec4cda0
    ;;
  aarch64)
    arch=arm64 images="overlord-server"
    cosign_asset=cosign-linux-arm64 cosign_sha256=bbb2ebc765f483cf9fac42da8763dddc2b55b350ee12ea0c44a520a6d6d52334
    crane_asset=go-containerregistry_Linux_arm64.tar.gz
    crane_sha256=898c0cff975f898a33e8c4580bdafb0e7c02c7faa33374e946762f97c4ab7110
    ;;
  *) echo "FATAL: no server image is built on $(uname -m)" >&2; exit 1 ;;
esac

install_sesame() {
  local id
  docker pull -q "$sesame_image" >/dev/null
  id=$(docker create "$sesame_image")
  docker cp "$id:/usr/local/bin/sesame" "$sesame"
  docker rm "$id" >/dev/null
  "$sesame" whoami
}

dist() {
  local name work commit
  name="overlord_${version}_${arch}.deb"
  work=$(mktemp -d)
  # The deb this run built, or the one the release already carries (a rebuild of a published tag attaches none).
  if [ -f "dist/deb/$name" ]; then
    cp "dist/deb/$name" "$work/"
  else
    commit=$(git rev-parse HEAD)
    gh release download "$tag" --repo "$repo" --dir "$work" --pattern "$name"
    gh attestation verify "$work/$name" --repo "$repo" \
      --signer-workflow "$repo/.github/workflows/release.yml" --source-digest "$commit"
  fi
  [ "$(dpkg-deb -f "$work/$name" Package)/$(dpkg-deb -f "$work/$name" Version)/$(dpkg-deb -f "$work/$name" Architecture)" \
    = "overlord/$version/$arch" ] || { echo "FATAL: $name is not overlord $version for $arch" >&2; exit 1; }
  dpkg-deb -x "$work/$name" "$work/root"
  rm -rf "$ctx/dist" && mkdir -p "$ctx/dist"
  cp -a "$work/root/opt/overlord/." "$ctx/dist/"
  test -x "$ctx/dist/bin/overlord" && test -f "$ctx/dist/version.json"
  echo "dist: $(cat "$ctx/dist/version.json")"
  local said
  said=$(OVERLORD_VERSION_FILE="$ctx/dist/version.json" "$ctx/dist/bin/overlord" version --no-fetch | jq -r .installed)
  [ "$said" = "$version" ] || { echo "FATAL: $name's overlord says it is $said, not $version" >&2; exit 1; }
  echo "dist: its overlord runs here and says $said"
}

# The deb job of this run for this architecture, once it passed; a deb job that failed or was cancelled fails this.
# Its upload step ends before the job does, so its artifact (deb-<arch>, when it built one) is there once it passed.
await_deb() {
  local job="deb ($arch)" state i
  : "${GH_TOKEN:?await-deb reads the jobs of this run with the workflow token in GH_TOKEN}"
  for ((i = 0; i < 360; i++)); do
    # filter=latest: a re-run of failed jobs lists the deb job of the attempt that passed.
    state=$(gh api "repos/$repo/actions/runs/${GITHUB_RUN_ID:?}/jobs?filter=latest&per_page=100" \
      --jq ".jobs[] | select(.name == \"$job\") | \"\(.status)/\(.conclusion)\"") || state="unread"
    case $state in
      completed/success) echo "$job passed"; return ;;
      completed/*) echo "FATAL: $job ended $state: no image is built without its deb" >&2; exit 1 ;;
    esac
    [ $((i % 6)) != 0 ] || echo "waiting for $job (${state:-not started})"
    sleep 10
  done
  echo "FATAL: $job did not end within an hour" >&2
  exit 1
}

# image_build <target> [docker build args...]: one build of the Dockerfile's <target>, with the arguments every build of
# this release shares, so prebuild's layers are the ones build reuses.
image_build() {
  local target=$1
  shift
  # BUILDKIT_SYNTAX pins the Dockerfile frontend its `# syntax=docker/dockerfile:1.7` line would pull by tag.
  docker build "$ctx" --file "$ctx/Dockerfile" --target "$target" --build-arg REQUIRE_VENDOR=1 \
    --build-arg BUILDKIT_SYNTAX=docker/dockerfile:1.7@sha256:a57df69d0ea827fb7266491f2813635de6f17269be881f696fbfdf2d83dda33e \
    "$@"
}

prebuild() {
  image_build server-base
}

# vendor <arch>: the private releases with sesame read tokens, the public Vigie with the step's GH_TOKEN.
vendor() {
  GH_TOKEN=$("$sesame" mint mimic) "$ctx/fetch-vendor" --arch "$1" proxyd
  GH_TOKEN=${GH_TOKEN:?} "$ctx/fetch-vendor" --arch "$1" vigie
  GH_TOKEN=$("$sesame" mint homebrew-tap) "$ctx/fetch-vendor" --arch "$1" omp
}

build() {
  local sha name
  sha=$(git rev-parse HEAD)
  rm -rf dist-images && mkdir -p dist-images
  for name in $images; do
    image_build "${name#overlord-}" \
      --label "org.opencontainers.image.source=https://github.com/$repo" \
      --label "org.opencontainers.image.version=$tag" \
      --label "org.opencontainers.image.revision=$sha" \
      --tag "$name:$tag-$arch"
    [ "$name" != overlord-server ] || scripts/ci/mac-node-image-check.sh "$name:$tag-$arch"
    docker save --output "dist-images/$name-$arch.tar" "$name:$tag-$arch"
  done
  ls -l dist-images
}

# provenance <artifact>: the SLSA v1 provenance predicate of this build.
provenance() {
  jq -n --arg repo "https://github.com/$repo" --arg tag "$tag" --arg sha "$(git rev-parse HEAD)" --arg artifact "$1" \
    --arg run "${GITHUB_SERVER_URL:?}/$repo/actions/runs/${GITHUB_RUN_ID:?}/attempts/${GITHUB_RUN_ATTEMPT:?}" '{
    buildDefinition: {
      buildType: "https://github.com/Les-Sherpas/overlord/blob/main/.github/workflows/release.yml",
      externalParameters: { repository: $repo, ref: ("refs/tags/" + $tag), workflow: ".github/workflows/release.yml", artifact: $artifact },
      resolvedDependencies: [ { uri: ("git+" + $repo + "@refs/tags/" + $tag), digest: { gitCommit: $sha } } ]
    },
    runDetails: { builder: { id: "https://github.com/actions/runner" }, metadata: { invocationId: $run } }
  }'
}

dry_run() {
  case ${DRY_RUN:-} in '' | 0 | false) return 1 ;; *) echo "dry run: nothing pushed or signed for $tag" ;; esac
}

# login: crane on PATH, AWS credentials of the signing role in the environment, crane logged in to the
# registry (in $registry) in a DOCKER_CONFIG under $work.
login() {
  work=$(mktemp -d "$RUNNER_TEMP/overlord-release.XXXXXXXX")
  trap 'rm -rf "$work"' EXIT
  tools="$work/bin"
  mkdir "$tools"
  fetch() { curl -fsSL --retry 3 -o "$work/$3" "$1"; echo "$2  $work/$3" | sha256sum -c --quiet -; }
  fetch "https://github.com/google/go-containerregistry/releases/download/v0.22.1/$crane_asset" "$crane_sha256" crane.tar.gz
  tar -xzf "$work/crane.tar.gz" -C "$tools" crane
  export PATH="$tools:$PATH" DOCKER_CONFIG="$work/docker"
  mkdir -p "$DOCKER_CONFIG"
  local creds
  creds=$("$sesame" aws overlord-signer --duration 900 --export)
  eval "$creds"
  unset creds
  export AWS_REGION=eu-west-3
  # The registry is the signing role's account, read from STS: no account number lives in this repository.
  registry=$(printf 'user = "%s:%s"\nheader = "x-amz-security-token: %s"\n' "$AWS_ACCESS_KEY_ID" "$AWS_SECRET_ACCESS_KEY" \
      "$AWS_SESSION_TOKEN" | curl -fsS -K - --aws-sigv4 aws:amz:eu-west-3:sts \
      --data 'Action=GetCallerIdentity&Version=2011-06-15' https://sts.eu-west-3.amazonaws.com/ \
    | sed -n 's:.*<Account>\([0-9]\{12\}\)</Account>.*:\1:p').dkr.ecr.eu-west-3.amazonaws.com
  [[ $registry =~ ^[0-9]{12}\. ]] || { echo "FATAL: STS named no account" >&2; exit 1; }
  # Through a file, not a pipe: a failed get must stop here, not log in with an empty password.
  "$sesame" ecr-login image-push-overlord --password-only >"$DOCKER_CONFIG/ecr"
  crane auth login "$registry" -u AWS --password-stdin <"$DOCKER_CONFIG/ecr"
  rm -f "$DOCKER_CONFIG/ecr"
}

digest_of() {
  [[ $2 =~ ^sha256:[0-9a-f]{64}$ ]] || { echo "FATAL: $1 is $2, not a digest" >&2; exit 1; }
  printf %s "$2"
}

# Each dist-images/<image>-<arch>.tar under <image>:vX.Y.Z-<arch>; a `<server|chrome>_<arch>=<digest>` line on
# stdout each.
push() {
  dry_run && return
  local tar base name a pushed digest
  login
  for tar in dist-images/*.tar; do
    base=$(basename "$tar" .tar) name=${base%-*} a=${base##*-}
    pushed=$(crane push "$tar" "$registry/$name:$tag-$a")
    digest=$(digest_of "crane push of $base" "${pushed##*@}")
    echo "${name#overlord-}_$a=$digest" | tee -a "${GITHUB_OUTPUT:-/dev/null}"
  done
}

# handed <image> <arch> <variable>: the digest the push job handed over in <variable>, once it is what
# <image>:vX.Y.Z-<arch> holds.
handed() {
  local digest
  digest=$(digest_of "$3 (from the push job's outputs)" "${!3:-}")
  [ "$(crane digest "$registry/$1:$tag-$2")" = "$digest" ] \
    || { echo "FATAL: $3 is $digest, not what $1:$tag-$2 holds" >&2; exit 1; }
  printf %s "$digest"
}

# attest <ref>: signs <ref> (a digest reference) with the KMS key and attests its SLSA provenance.
# shellcheck disable=SC2154 # login sets work, publish sets sign
attest() {
  cosign sign "${sign[@]}" "$1"
  provenance "$1" >"$work/provenance.json"
  cosign attest "${sign[@]}" --type slsaprovenance1 --predicate "$work/provenance.json" "$1"
}

# release <image> <digest>: signs and attests <image>@<digest> (already under vX.Y.Z) and lists it in IMAGES.
# shellcheck disable=SC2154 # login sets registry
release() {
  local ref=$registry/$1@$2
  attest "$ref"
  echo "$1@$2" >>dist-images/IMAGES
  echo "$1:$tag $ref"
  echo "- \`$1:$tag\` \`$ref\`" >>"${GITHUB_STEP_SUMMARY:-/dev/null}"
}

# shellcheck disable=SC2154 # login sets registry
verified_digests() {
  local server chrome
  server=$(crane digest "$registry/overlord-server:$tag")
  chrome=$(crane digest "$registry/overlord-chrome:$tag")
  server=$(digest_of "overlord-server:$tag" "$server")
  chrome=$(digest_of "overlord-chrome:$tag" "$chrome")
  if ! printf 'overlord-server@%s\noverlord-chrome@%s\n' "$server" "$chrome" | cmp -s "$1" -; then
    echo "FATAL: $tag's attached IMAGES disagrees with ECR version tags: not republishing or promoting" >&2
    return 1
  fi
  printf '%s %s\n' "$server" "$chrome"
}

# shellcheck disable=SC2154 # login sets registry
promote() {
  dry_run && return
  local pair server chrome
  login
  pair=$(verified_digests "${RELEASE_IMAGES:?attested RELEASE_IMAGES is required}")
  read -r server chrome <<<"$pair"
  crane tag "$registry/overlord-server@$server" latest
  crane tag "$registry/overlord-chrome@$chrome" latest
}

publish() {
  dry_run && return
  local server_amd64 server_arm64 chrome index platforms
  login
  # Check before any registry write: the attached bytes cannot be replaced if the rebuild yields new digests.
  if [ -n "${CARRIED_IMAGES:-}" ]; then
    verified_digests "$CARRIED_IMAGES" >/dev/null
    echo "$tag's attached IMAGES matches both ECR version tags"
    echo "verified_carried=true" >>"${GITHUB_OUTPUT:-/dev/null}"
    return
  fi
  fetch "https://github.com/sigstore/cosign/releases/download/v3.1.6/$cosign_asset" "$cosign_sha256" cosign
  install -m 0755 "$work/cosign" "$tools/cosign"
  sign=(--key awskms:///alias/overlord-release-signing --signing-config "$work/signing-config.json" --yes)
  echo '{"mediaType":"application/vnd.dev.sigstore.signingconfig.v0.2+json","rekorTlogConfig":{},"tsaConfig":{}}' \
    >"$work/signing-config.json"
  server_amd64=$(handed overlord-server amd64 SERVER_AMD64)
  server_arm64=$(handed overlord-server arm64 SERVER_ARM64)
  chrome=$(handed overlord-chrome amd64 CHROME_AMD64)
  # crane takes each manifest's platform from its image config. Under vX.Y.Z before its signature, as every image always
  # was: overlord-stack refuses an unsigned digest.
  index=$(crane index append --docker-empty-base -t "$registry/overlord-server:$tag" \
    -m "$registry/overlord-server@$server_amd64" -m "$registry/overlord-server@$server_arm64")
  index=$(digest_of "crane index append" "${index##*@}")
  platforms=$(crane manifest "$registry/overlord-server@$index" \
    | jq -r '[.manifests[] | .platform.os + "/" + .platform.architecture] | sort | join(" ")')
  [ "$platforms" = "linux/amd64 linux/arm64" ] \
    || { echo "FATAL: overlord-server's index holds $platforms, not linux/amd64 linux/arm64" >&2; exit 1; }
  # The per-architecture manifests too, for an engine that records the platform's digest rather than the index's.
  attest "$registry/overlord-server@$server_amd64"
  attest "$registry/overlord-server@$server_arm64"
  crane tag "$registry/overlord-chrome@$chrome" "$tag"
  mkdir -p dist-images && : >dist-images/IMAGES
  release overlord-server "$index"
  release overlord-chrome "$chrome"
  cat dist-images/IMAGES
  { echo 'images<<IMAGES'; cat dist-images/IMAGES; echo IMAGES; } >>"${GITHUB_OUTPUT:-/dev/null}"
}

case ${1:-} in
  sesame) install_sesame ;;
  vendor) vendor "$arch" ;;
  prebuild) prebuild ;;
  await-deb) await_deb ;;
  dist) dist ;;
  build) build ;;
  push) push ;;
  publish) publish ;;
  promote) promote ;;
  *) echo "usage: linux-server-image.sh sesame|vendor|prebuild|await-deb|dist|build|push|publish|promote" >&2; exit 2 ;;
esac
