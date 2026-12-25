No workflow holds a personal access token. The GitHub App `les-sherpas-woodpecker-ci` (installed on every
Les-Sherpas repository: Contents, Pull requests and Issues read-write) is the `gh_app_id` and `gh_app_pem` repository
secrets, and only a mint step holds them (AGENTS.md "CI"): `release.yml`'s cut job
mints a 1 h installation token with `scripts/gh-app-token.ts`, naming its repository and the least permission its step
needs (writing this repository's release), and hands it to the step that calls GitHub as a file that step deletes. No personal access token is involved. GitHub withholds
secrets from a fork pull request's own runs by itself; `scripts/gha-trust.ts` holds the workflows to the rest of the
boundary (AGENTS.md "CI"). `release / please` runs the release-please CLI at the version of the action it replaced,
from the lockfile in `scripts/ci/release-please/`, with a token the App mints, so the pull request it opens carries
CI.

## OMP credential cutover

Update Overlord and its managed OMP release together when dropping the fork's key-file support. Keep the previous
binary, a private SQLite backup of the Overlord agent directory's `agent.db`, and `<overlord root>/omp/credential.key`
until the replacement logins work. Overlord no longer forces an encryption policy; OMP uses its native defaults or
your explicit OMP auth settings. If previously sealed credentials are unreadable, run `/login`, `/mcp reauth <name>`
and, if needed, `/secrets` inside `overlord omp` so the entries go into the Overlord agent directory. See the
[fork's cutover procedure](https://github.com/Les-Sherpas/oh-my-pi/blob/les-sherpas/FORK.md#credential-cutover).

## Retry a release

- To finish a release whose exact package is already served by apt and whose attested `IMAGES` is already
  attached, run `gh workflow run release.yml --ref main -f tag=vX.Y.Z`. This checks the published package and
  image digests without rebuilding or re-signing anything. It can complete an older release, but only the
  highest full version can move `latest`. Add `-F dry_run=true` to build and check without publishing instead.
- If the package or `IMAGES` has not been published, rerun the original guarded release workflow's failed
  jobs or dispatch on the matching tag **only if** it contains the release workflow with the global `release`
  lock and guarded `promote` job: `gh workflow run release.yml --ref vX.Y.Z -f tag=vX.Y.Z`. That ref is needed for
  the apt signing oracle. If the original run and tag predate those guards and the main-ref retry cannot verify
  the published files, release a new version instead.
- Do not select an older workflow revision to retry. GitHub runs the YAML at the selected ref (including on
  job reruns); an older revision can still use its historical publishing path and is not protected by the
  current workflow or its lock.
