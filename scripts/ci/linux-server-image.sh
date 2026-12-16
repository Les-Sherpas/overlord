#!/usr/bin/env bash
# The server images of one release (.github/workflows/release.yml, job `servers`;
# docs/specs/2026-12-15-server-compose-stack.md): overlord-server, overlord-chrome and overlord-ecluse (the merge queue,
# for the shared GKE cluster: crates/ecluse/README.md), linux/amd64, in private ECR
# (eu-west-3), each under the vX.Y.Z tag and `latest`, its pushed digest signed with the KMS key
# alias/overlord-release-signing (no transparency log) and attested with its SLSA provenance. Servers pull and verify
# them with `overlord-stack upgrade` against the key overlord-ansible installs (roles/stack/files/cosign.pub). The
# phases also build and push this runner's architecture on arm64 (overlord-server alone), for the linux/arm64 image Mac
# nodes will run (docs/specs/2026-12-15-mac-node-compose.md), which the release does not run yet.
#   sesame        copies the sesame client out of its pinned image to $RUNNER_TEMP/sesame
#   dist          unpacks this runner's architecture's release deb's /opt/overlord into docker/server/dist/ (the image's
#                 overlordd is the apt release's); no credential but the workflow's read token
#   vendor        fetches the releases docker/server/Dockerfile pins for this runner's architecture into
#                 docker/server/vendor/ (docker/server/fetch-vendor): the private ones (proxyd, omp) each with a 1 h
#                 sesame token reading that repository alone, the public Vigie with the workflow's read token (GH_TOKEN)
#   context       dist, then vendor
#   build         builds this runner's architecture's images (amd64: server, chrome, ecluse; arm64: server) to docker-archive
#                 tarballs dist-images/<image>-<arch>.tar; holds no credential
#   push          pushes every tarball in dist-images/ under <image>:vX.Y.Z-<arch> (role image-push-overlord), and writes
#                 each digest to $GITHUB_OUTPUT as <server|chrome|ecluse>_<arch>; nothing is signed or tagged vX.Y.Z yet
#   publish       pushes every tarball in dist-images/ under <image>:vX.Y.Z, signs each pushed digest with the KMS key
#                 and attests its SLSA provenance (role overlord-signer), then tags it latest
#   A dry run (DRY_RUN=1) builds, and stops before push and publish.
# Credentials come from the credential broker's public listener (SESAME_URL, SESAME_AUTH=github-actions): the job's
# GitHub OIDC token proves the sesame workload overlord-release, whose registry entry federates exactly the subject
# repo:Les-Sherpas@80389571/overlord@1494274056:environment:release, so only a job Loup approved in the `release`
# environment gets them. No fetched credential is printed or written to the workspace (the registry login lives in a
# DOCKER_CONFIG under RUNNER_TEMP). Nothing private leaves a job but the pushed images: no vendor file or image is ever a
# run artifact (this repository is public).
set -euo pipefail

[ "${CI_PIPELINE_EVENT:?}" = tag ] || { echo "FATAL: only a tag run publishes the server images" >&2; exit 1; }
tag=${CI_COMMIT_TAG:?}
version=${tag#v}
[[ $tag == v* && $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "FATAL: $tag is not a vX.Y.Z tag" >&2; exit 1; }
repo=${CI_REPO:?}
sesame=${RUNNER_TEMP:?}/sesame
# The sesame client of release v0.1.12 (scripts/verify-release.sh in Les-Sherpas/sesame checks a new pin).
sesame_image=public.ecr.aws/q8n4g4f2/sesame@sha256:dcb75f506b1a6751540265a6800f3d6deb8cf222e20f9a5b3e2043a7f9210954
ctx=docker/server
# cosign v3.1.6 and crane v0.22.1 (go-containerregistry), per architecture.
case $(uname -m) in
  x86_64)
    arch=amd64 images="overlord-server overlord-chrome overlord-ecluse"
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
  local name work
  name="overlord_${version}_${arch}.deb"
  work=$(mktemp -d)
  # The deb this run built, or the one the release already carries (a rebuild of a published tag attaches none).
  if [ -f "dist/deb/$name" ]; then
    cp "dist/deb/$name" "$work/"
  else
    gh release download "$tag" --repo "$repo" --dir "$work" --pattern "$name"
  fi
  [ "$(dpkg-deb -f "$work/$name" Package)/$(dpkg-deb -f "$work/$name" Version)/$(dpkg-deb -f "$work/$name" Architecture)" \
    = "overlord/$version/$arch" ] || { echo "FATAL: $name is not overlord $version for $arch" >&2; exit 1; }
  dpkg-deb -x "$work/$name" "$work/root"
  rm -rf "$ctx/dist" && mkdir -p "$ctx/dist"
  cp -a "$work/root/opt/overlord/." "$ctx/dist/"
  test -x "$ctx/dist/bin/overlord" && test -f "$ctx/dist/version.json"
  echo "dist: $(cat "$ctx/dist/version.json")"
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
    # BUILDKIT_SYNTAX pins the Dockerfile frontend its `# syntax=docker/dockerfile:1.7` line would pull by tag.
    docker build "$ctx" --file "$ctx/Dockerfile" --target "${name#overlord-}" --build-arg REQUIRE_VENDOR=1 \
      --build-arg BUILDKIT_SYNTAX=docker/dockerfile:1.7@sha256:a57df69d0ea827fb7266491f2813635de6f17269be881f696fbfdf2d83dda33e \
      --label "org.opencontainers.image.source=https://github.com/$repo" \
      --label "org.opencontainers.image.version=$tag" \
      --label "org.opencontainers.image.revision=$sha" \
      --tag "$name:$tag-$arch"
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

# login: cosign and crane on PATH, AWS credentials of the signing role in the environment, crane logged in to the
# registry (in $registry) in a DOCKER_CONFIG under $work.
login() {
  tools=$(mktemp -d) work=$(mktemp -d -p "$RUNNER_TEMP")
  fetch() { curl -fsSL --retry 3 -o "$work/$3" "$1"; echo "$2  $work/$3" | sha256sum -c --quiet -; }
  fetch "https://github.com/sigstore/cosign/releases/download/v3.1.6/$cosign_asset" "$cosign_sha256" cosign
  install -m 0755 "$work/cosign" "$tools/cosign"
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

# push_tarballs [per-arch]: each dist-images/<image>-<arch>.tar under <image>:vX.Y.Z (per-arch: vX.Y.Z-<arch>);
# `<server|chrome>_<arch>=<digest>` lines on stdout.
push_tarballs() {
  local tar base name a pushed digest
  for tar in dist-images/*.tar; do
    base=$(basename "$tar" .tar) name=${base%-*} a=${base##*-}
    pushed=$(crane push "$tar" "$registry/$name:$tag${1:+-$a}")
    digest=$(digest_of "crane push of $base" "${pushed##*@}")
    echo "${name#overlord-}_$a=$digest"
  done
}

push() {
  dry_run && return
  login
  push_tarballs per-arch | tee -a "${GITHUB_OUTPUT:-/dev/null}"
  rm -rf "$work"
}

# release <image> <digest>: signs and attests <image>@<digest> (pushed under vX.Y.Z), then tags it latest.
# shellcheck disable=SC2154 # login sets registry and work, publish sets sign
release() {
  local ref=$registry/$1@$2
  cosign sign "${sign[@]}" "$ref"
  provenance "$ref" >"$work/$1.provenance.json"
  cosign attest "${sign[@]}" --type slsaprovenance1 --predicate "$work/$1.provenance.json" "$ref"
  crane tag "$ref" latest
  echo "$1:$tag $ref"
  echo "- \`$1:$tag\` \`$ref\`" >>"${GITHUB_STEP_SUMMARY:-/dev/null}"
}

publish() {
  dry_run && return
  local pushed line name
  login
  sign=(--key awskms:///alias/overlord-release-signing --signing-config "$work/signing-config.json" --yes)
  echo '{"mediaType":"application/vnd.dev.sigstore.signingconfig.v0.2+json","rekorTlogConfig":{},"tsaConfig":{}}' \
    >"$work/signing-config.json"
  pushed=$(push_tarballs)
  for line in $pushed; do
    name=overlord-${line%%_*}
    release "$name" "${line#*=}"
  done
  rm -rf "$work"
}

case ${1:-} in
  sesame) install_sesame ;;
  dist) dist ;;
  vendor) vendor "$arch" ;;
  context) dist && vendor "$arch" ;;
  build) build ;;
  push) push ;;
  publish) publish ;;
  *) echo "usage: linux-server-image.sh sesame|dist|vendor|context|build|push|publish" >&2; exit 2 ;;
esac
