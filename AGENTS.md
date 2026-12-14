CI runs on GitHub Actions (`.github/workflows/`): `pr.yml` gates every pull request (`pr / rust`, `pr / web`,
`pr / leaks`, `pr / macos`), `main.yml` gates main (`main / rust`, `main / web`, `main / macos`), and `release.yml`
cuts a release from main and ships it (`release / please`, then the builds `release / macos` and `release / deb` in
parallel, attaching nothing; `release / publish` attaches their files only once both passed, then `release / tap`).
The apt repository is the one step on Woodpecker: `.woodpecker/linux-apt.yaml` (events tag and manual, never a pull
request) waits for the release's deb and publishes it through the credential broker (sesame), whose signing oracle
holds the apt key; its signatures are checked against the pinned `.woodpecker/sherpas-apt.asc`. No apt, AWS or tailnet
key is a GitHub secret. A pull request whose every changed file matches one gate's paths skips that gate (the `changes` job
computes them from the diff); `pr / macos`, the release packaging's dry run, is informational (`merge.ignored-checks`
ignores it by default).

A step that runs repository or third-party code (install, build, test, release-please) never holds the GitHub App's key
(`gh_app_id`, `gh_app_pem`). Only a mint step holds it: it runs nothing but a copy of `scripts/gh-app-token.ts` checked
against the sha256 the step pins, in an `env -i` environment, and writes a 1 h token naming its repositories and its
permissions (`--repo`, `--permission contents=read`, the least the consumer needs) to `$GITHUB_WORKSPACE/.ci-tokens/`;
the consumer takes it with `scripts/ci/ci-token.sh`, which deletes the file. The script refuses a token without
repositories or permissions, and any write permission on a `pull_request` event. `scripts/gh-app-token.test.ts` fails
the gate when a step holds the key otherwise or pins a stale hash: after editing the script, update every pin it names.
