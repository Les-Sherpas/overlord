#!/usr/bin/env bash
# Ships a release to the Les Sherpas tap (linux-homebrew-tap.yaml, after macos-release attached the zip): uploads
# Overlord-X.Y.Z.zip, the runtime tarball overlord-X.Y.Z-darwin-arm64.tar.gz and their SHA256SUMS to an
# overlord-vX.Y.Z release of Les-Sherpas/homebrew-tap, then writes Casks/overlord.rb from packaging/homebrew/overlord.rb
# to point at the zip. The tap keeps its own copy, so installing the app needs access to the tap only, and so does an
# Overlord on the "Les-Sherpas Homebrew Tap" update channel (`upgrade.channel`), which reads the cask's version and
# downloads the tarball from the tap's release; the first launch of a new Mac still downloads the runtime from this
# repository with gh. The zip on this repository's release is only read, never rebuilt.
#   tag event      the pushed vX.Y.Z tag; publishes.
#   manual         the TAG variable; publishes unless DRY_RUN is set (1). Without TAG there is nothing to ship.
# A dry run checks the zip and prints the cask it would write, and touches nothing in the tap.
# The workflow's mint step left two tokens (ci-token.sh): release-read reads this repository's release, tap-write writes
# the tap. Both files are taken (and deleted) first, so a run that ships nothing leaves neither behind.
set -euo pipefail
. .woodpecker/scripts/ci-token.sh
release_token=$(ci_token release-read)
tap_token=$(ci_token tap-write)

publish=1
case ${CI_PIPELINE_EVENT:?} in
  tag) tag=${CI_COMMIT_TAG:?} ;;
  manual)
    tag=${TAG:-}
    case ${DRY_RUN:-} in '' | 0 | false) ;; *) publish=0 ;; esac
    ;;
  *) echo "FATAL: $CI_PIPELINE_EVENT is no event this ships on" >&2; exit 1 ;;
esac
[ -n "$tag" ] || { echo "no TAG variable: nothing to ship"; exit 0; }
version="${tag#v}"
[[ $tag == v* && $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "FATAL: $tag is not a vX.Y.Z tag" >&2; exit 1; }

repo=$CI_REPO
tap=Les-Sherpas/homebrew-tap

# The agents' images ship without the GitHub CLI: a pinned, checksummed copy goes into a temporary directory. No root.
gh_version=2.106.0
case "$(uname -m)" in
  aarch64 | arm64) arch=arm64; sum=5e8a0c51e1a8345f36bd0b8bb88604b6a5388df16f3ab3e3b9b6d794fa223a67 ;;
  x86_64) arch=amd64; sum=a476449fa9625413c54a3734eded62e9e480e49f421ff08e7f3b3879c059a033 ;;
  *) echo "FATAL: no pinned gh for $(uname -m)" >&2; exit 1 ;;
esac
tools="$(mktemp -d)"
trap 'rm -rf "$tools"' EXIT
name="gh_${gh_version}_linux_${arch}"
curl -fsSLo "$tools/$name.tar.gz" "https://github.com/cli/cli/releases/download/v${gh_version}/$name.tar.gz"
echo "$sum  $tools/$name.tar.gz" | sha256sum --check --strict
tar -xzf "$tools/$name.tar.gz" -C "$tools"
export PATH="$tools/$name/bin:$PATH"

# Both assets' lines are checked against the release's SHA256SUMS, which the tap's copy keeps whole.
zip="Overlord-$version.zip"
tarball="overlord-$version-darwin-arm64.tar.gz"
GH_TOKEN=$release_token gh release download "$tag" --repo "$repo" --dir dist --pattern "$zip" --pattern "$tarball" --pattern SHA256SUMS
(
  cd dist
  for asset in "$zip" "$tarball"; do
    line="$(awk -v n="$asset" '$2 == n || $2 == "*" n' SHA256SUMS)"
    [ -n "$line" ] || { echo "FATAL: SHA256SUMS has no $asset" >&2; exit 1; }
    echo "$line" | sha256sum --check --strict
  done
)
line="$(awk -v n="$zip" '$2 == n || $2 == "*" n' dist/SHA256SUMS)"
sha256="${line%% *}"

# The tap's token: git reads it from its environment (never an argument, which every process list shows), gh from
# GH_TOKEN.
if [ "$publish" = 1 ]; then
  export GH_TOKEN=$tap_token
  export GIT_CONFIG_COUNT=1
  export GIT_CONFIG_KEY_0="http.https://github.com/.extraheader"
  GIT_CONFIG_VALUE_0="AUTHORIZATION: basic $(printf 'x-access-token:%s' "$tap_token" | base64 | tr -d '\n')"
  export GIT_CONFIG_VALUE_0
  git clone --quiet "https://github.com/$tap.git" tap

  # Before the cask moves, so it never points at a missing asset.
  release="overlord-v$version"
  assets=("dist/$zip" "dist/$tarball" dist/SHA256SUMS)
  if gh release view "$release" --repo "$tap" >/dev/null 2>&1; then
    gh release upload "$release" "${assets[@]}" --clobber --repo "$tap"
  else
    gh release create "$release" "${assets[@]}" --repo "$tap" --latest=false \
      --title "Overlord $version" \
      --notes "Overlord.app and the runtime of $repo $tag. Casks/overlord.rb installs the app; overlord upgrade reads the runtime on the Les-Sherpas Homebrew Tap channel."
  fi
else
  mkdir -p tap/Casks
fi

# A dry run has no tap checkout: it writes the cask into an empty directory and prints it whole.
packaging/homebrew/update-cask.sh "$version" "$sha256" packaging/homebrew/overlord.rb tap/Casks/overlord.rb
if [ -d tap/.git ]; then
  git -C tap add Casks/overlord.rb
  git -C tap diff --cached
else
  cat tap/Casks/overlord.rb
fi

if [ "$publish" = 1 ]; then
  if git -C tap diff --cached --quiet; then
    echo "Casks/overlord.rb already ships $version"
    exit 0
  fi
  git -C tap -c user.name="overlord release" -c user.email="noreply@les-sherpas.invalid" commit -m "overlord $version"
  # A mimic or sherpas-dashboard release may have pushed to the tap since the checkout.
  git -C tap pull --rebase
  git -C tap push
fi
