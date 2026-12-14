No workflow holds a personal access token. The GitHub App `les-sherpas-woodpecker-ci` (installed on every
Les-Sherpas repository: Contents, Pull requests and Issues read-write) is the `gh_app_id` and `gh_app_pem` repository
secrets, and only a mint step holds them (AGENTS.md "CI"): `release.yml`'s release-please, macOS, deb, publish and tap jobs
each mint 1 h installation tokens with `scripts/gh-app-token.ts`, each naming its repository and the least permission
its step needs (reading this repository, writing its release, writing `Les-Sherpas/homebrew-tap`), and hand them to
the steps that call GitHub as files those steps delete. No personal access token is involved. GitHub withholds
secrets from a fork pull request's own runs by itself; `scripts/gha-trust.ts` holds the workflows to the rest of the
boundary (AGENTS.md "CI"). `release / please` runs the release-please CLI at the version of the action it replaced,
from the lockfile in `scripts/ci/release-please/`, with a token the App mints, so the pull request it opens carries
CI.
