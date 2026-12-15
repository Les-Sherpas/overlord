CI runs on GitHub-hosted runners (`.github/workflows/`): `pr.yml` gates every pull request (`pr / rust`,
`pr / isolation`, `pr / web`, `pr / leaks`), `main.yml` gates main (`main / rust`, `main / web`), and `release.yml`
cuts a release from main and ships it (`release / please` finds a merged release pull request, `release / cut` tags
it and `release / release-pr` opens the next one, then the builds `release / macos` and `release / deb` in parallel
(`deb` a matrix: `overlord_X.Y.Z_amd64.deb` on ubuntu-22.04, `overlord_X.Y.Z_arm64.deb` on ubuntu-24.04-arm, each
natively), attaching nothing; `release / publish` attaches their files only once all passed, then `release / tap` and
`release / servers`, which publishes the amd64 deb to apt.sherpas.com (`scripts/ci/linux-apt.sh`) and builds the amd64 server images
from it, pushes them to private ECR and signs them with KMS `alias/overlord-release-signing`
(`scripts/ci/linux-server-image.sh`)). The apt Release is signed by the credential broker's oracle, which holds the apt
key and signs only a tag pointing at the commit the job's OIDC token names, on main; its signatures are checked against
the pinned `scripts/ci/sherpas-apt.asc`. No apt, AWS or tailnet key is a GitHub secret. `.woodpecker/` holds only the
former image pipeline, which goes once a release has gone through `release / servers`; apt is published by
`release / servers` alone. A pull request whose every changed file matches one gate's paths skips that gate (the `changes` job
computes them from the diff). `release / macos` is the only macOS job (it builds and signs what Macs install): no
pull request or push to main runs on macOS. A new push cancels the `pr` or `main` run on the previous head
(`concurrency`); a cancelled main run is no verdict for overlordd's main-CI watch.

A step that runs repository or third-party code (install, build, test, release-please) never holds the GitHub App's key
(`gh_app_id`, `gh_app_pem`). Only a mint step holds it: it runs nothing but a copy of `scripts/gh-app-token.ts` checked
against the sha256 the step pins, in an `env -i` environment, and writes a 1 h token naming its repositories and its
permissions (`--repo`, `--permission contents=read`, the least the consumer needs) to `$GITHUB_WORKSPACE/.ci-tokens/`;
the consumer takes it with `scripts/ci/ci-token.sh`, which deletes the file. The script refuses a token without
repositories or permissions, and any write permission on a `pull_request` event. `scripts/gh-app-token.test.ts` fails
the gate when a step holds the key otherwise or pins a stale hash: after editing the script, update every pin it names.

Every secret lives in the GitHub environment `release`, never in the repository's secrets: it deploys from `main` and
`v*` tags only, after Loup approves each job, so the workflow of a pushed branch gets none. Only the jobs that need a
secret runs in it (`release / cut`, `release / macos` for the Developer ID and the notary key,
`release / tap`), and a secret sits in the `env` of the one step that spends it, never a job's. `release / servers`
holds no secret but runs in it too: its GitHub OIDC token, whose subject is
`repo:Les-Sherpas@80389571/overlord@1494274056:environment:release` only in that environment, proves the credential broker's workload
`overlord-release` (sesame's public listener, `SESAME_AUTH=github-actions`), which vends its AWS roles and read tokens.
`scripts/gha-trust.test.ts` fails the gate when a job references a secret outside it or in its job `env`, when the
release signs ad hoc, or builds Overlord.app without `notarize.sh`, `stapler validate` and `spctl --assess` each as a bare
script line in that order (a branch, wrapper, `&&`/`||`, `|| true` or `if` around them is refused: a textual check, not
a proof that no other path exists), and when a release job attaches files without attesting their
build provenance. The rust gates run `cargo deny check advisories sources` (`deny.toml`). Everything else uses the workflow's own token, read-only by default, with a
job-level `permissions` where a job writes (`release / release-pr` opens the release pull request with it, so the
repository setting "Allow GitHub Actions to create and approve pull requests" stays on; `release / release-gates`
dispatches `pr.yml` on its branch, since a pull request that token opens starts no workflow; `release / publish`
attaches the release's files).
