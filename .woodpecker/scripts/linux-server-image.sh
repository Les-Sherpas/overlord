#!/usr/bin/env bash
# The server images of one release (.woodpecker/linux-server-image.yaml), in two steps:
#   context  waits for release.yml to attach overlord_X.Y.Z_amd64.deb, unpacks its /opt/overlord into docker/server/dist/,
#            and fetches the private releases docker/server/Dockerfile pins into docker/server/vendor/
#            (docker/server/fetch-vendor), each with a 1 h token for that repository alone
#   publish  pushes the kaniko tarballs to ECR under vX.Y.Z and latest (role image-push-overlord), signs each pushed
#            digest with the KMS key and attests its SLSA provenance (role overlord-signer), prints the digests
# The credential broker's handle (SESAME_HANDLE: sesame_client_publish, client overlord:publish, tag events only) leaves
# the environment first and is handed to each broker call alone; no fetched credential is printed or written to the
# workspace (the registry login lives in a temporary DOCKER_CONFIG outside it).
set -euo pipefail

[ "${CI_PIPELINE_EVENT:?}" = tag ] || { echo "FATAL: only a tag pipeline publishes the server images" >&2; exit 1; }
tag=${CI_COMMIT_TAG:?}
sha=${CI_COMMIT_SHA:?}
version=${tag#v}
[[ $tag == v* && $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "FATAL: $tag is not a vX.Y.Z tag" >&2; exit 1; }
[[ $sha =~ ^[0-9a-f]{40}$ ]] || { echo "FATAL: commit $sha is not a SHA-1" >&2; exit 1; }
repo=${CI_REPO:?}
sesame=${CI_WORKSPACE:?}/.sesame/sesame
handle=${SESAME_HANDLE:?the sesame_client_publish secret is empty}
unset SESAME_HANDLE
images="overlord-server overlord-chrome"
ctx=docker/server

context() {
  . .woodpecker/scripts/linux-gh.sh
  local wait_seconds=${DEB_WAIT_SECONDS:-2700} deadline name token work
  deadline=$((SECONDS + wait_seconds))
  name="overlord_${version}_amd64.deb"
  token=$(SESAME_HANDLE=$handle "$sesame" mint "$repo")
  until assets=$(GH_TOKEN=$token gh release view "$tag" --repo "$repo" --json assets --jq '.assets[].name') \
    && grep -qxF "$name" <<<"$assets"; do
    [ "$SECONDS" -lt "$deadline" ] \
      || { echo "FATAL: release $tag lacks $name after ${wait_seconds}s; once release.yml attached it, restart this tag pipeline" >&2; exit 1; }
    echo "waiting for $name on release $tag"
    sleep 30
  done
  work=$(mktemp -d)
  GH_TOKEN=$token gh release download "$tag" --repo "$repo" --dir "$work" --pattern "$name"
  [ "$(dpkg-deb -f "$work/$name" Package)/$(dpkg-deb -f "$work/$name" Version)" = "overlord/$version" ] \
    || { echo "FATAL: $name is not overlord $version" >&2; exit 1; }
  dpkg-deb -x "$work/$name" "$work/root"
  rm -rf "$ctx/dist" && mkdir -p "$ctx/dist"
  cp -a "$work/root/opt/overlord/." "$ctx/dist/"
  test -x "$ctx/dist/bin/overlord" && test -f "$ctx/dist/version.json"
  echo "dist: $(cat "$ctx/dist/version.json")"
  GH_TOKEN=$(SESAME_HANDLE=$handle "$sesame" mint mimic) "$ctx/fetch-vendor" proxyd
  GH_TOKEN=$(SESAME_HANDLE=$handle "$sesame" mint vigie) "$ctx/fetch-vendor" vigie
  GH_TOKEN=$(SESAME_HANDLE=$handle "$sesame" mint homebrew-tap) "$ctx/fetch-vendor" omp
}

# provenance <artifact>: the SLSA v1 provenance predicate of this build.
provenance() {
  jq -n --arg repo "https://github.com/$repo" --arg tag "$tag" --arg sha "$sha" --arg artifact "$1" \
    --arg run "${CI_PIPELINE_URL:-}" '{
    buildDefinition: {
      buildType: "https://github.com/Les-Sherpas/overlord/blob/main/.woodpecker/linux-server-image.yaml",
      externalParameters: { repository: $repo, ref: ("refs/tags/" + $tag), workflow: ".woodpecker/linux-server-image.yaml", artifact: $artifact },
      resolvedDependencies: [ { uri: ("git+" + $repo + "@refs/tags/" + $tag), digest: { gitCommit: $sha } } ]
    },
    runDetails: { builder: { id: "https://woodpecker.sherpas.com" }, metadata: { invocationId: $run } }
  }'
}

publish() {
  apt-get update -qq && apt-get install -y -qq --no-install-recommends jq >/dev/null
  local tools work
  tools=$(mktemp -d) work=$(mktemp -d)
  fetch() { curl -fsSL --retry 3 -o "$work/$3" "$1"; echo "$2  $work/$3" | sha256sum -c --quiet -; }
  fetch https://github.com/sigstore/cosign/releases/download/v3.1.6/cosign-linux-amd64 \
    318a99ade4156a0c4113aa983b46c0a0830fa7896a096c63121ee47b610a94c6 cosign
  install -m 0755 "$work/cosign" "$tools/cosign"
  fetch https://github.com/google/go-containerregistry/releases/download/v0.22.1/go-containerregistry_Linux_x86_64.tar.gz \
    0ab7a1d6932a213aed964ce97666c3077fe691c8606413674a8b3e0b9ec4cda0 crane.tar.gz
  tar -xzf "$work/crane.tar.gz" -C "$tools" crane
  export PATH="$tools:$PATH" DOCKER_CONFIG="$work/docker"
  mkdir -p "$DOCKER_CONFIG"
  local creds registry
  creds=$(SESAME_HANDLE=$handle "$sesame" aws overlord-signer --duration 900 --export)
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
  SESAME_HANDLE=$handle "$sesame" ecr-login image-push-overlord --password-only >"$DOCKER_CONFIG/ecr"
  unset handle
  crane auth login "$registry" -u AWS --password-stdin <"$DOCKER_CONFIG/ecr"
  rm -f "$DOCKER_CONFIG/ecr"
  local sign=(--key awskms:///alias/overlord-release-signing --signing-config "$work/signing-config.json" --yes)
  echo '{"mediaType":"application/vnd.dev.sigstore.signingconfig.v0.2+json","rekorTlogConfig":{},"tsaConfig":{}}' \
    >"$work/signing-config.json"
  local name pushed digest ref
  for name in $images; do
    pushed=$(crane push "dist-images/$name.tar" "$registry/$name:$tag")
    digest=${pushed##*@}
    [[ $digest =~ ^sha256:[0-9a-f]{64}$ ]] || { echo "FATAL: crane push of $name printed $pushed, not a digest" >&2; exit 1; }
    ref=$registry/$name@$digest
    cosign sign "${sign[@]}" "$ref"
    provenance "$ref" >"$work/$name.provenance.json"
    cosign attest "${sign[@]}" --type slsaprovenance1 --predicate "$work/$name.provenance.json" "$ref"
    crane tag "$ref" latest
    echo "$name:$tag $ref"
  done
}

case ${1:-} in
  context) context ;;
  publish) publish ;;
  *) echo "usage: linux-server-image.sh context|publish" >&2; exit 2 ;;
esac
