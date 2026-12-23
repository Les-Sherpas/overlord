**Merge through Écluse.** Every pull request into Overlord's `main`, including release PRs, lands through Écluse
(`.github/ecluse.toml`). For a slotted PR, the owner starts OMP `/review` with `merge_review_start` (`omp-review`),
then records the verified result with `merge_review`. Standalone `/review` does not generate a slot receipt;
managed OCR delegate is unavailable. Fix findings, push, and review the new head and merge base. For a PR without a
slot, the owner runs `/review` or actual `ocr delegate` on the exact head. Once the review is clean and `changes`,
`rust`, `web`, and `leaks` are green on that head, Overlord applies the `queue` label for slotted PRs; admit
others with the label and let Écluse merge them.
Never use `gh pr merge`, GitHub auto-merge, an admin bypass, or `merge_call` on this base.

Test data, screenshots and fixtures are synthetic: every image, recording, capture or fixture a pull request adds (a
`docs/reports/**/*.png` included) carries a sibling `<file>.synthetic` saying how it was made, written by you only after
confirming the data is invented; `just synthetic-data` (run by `just check-light`) names each file missing one and the
command that adds it, as `pr / leaks` (`scripts/synthetic-data.ts`) would after a push.

CI runs on GitHub-hosted runners (`.github/workflows/`): `pr.yml` gates every pull request (`pr / rust`,
`pr / web`, `pr / leaks`), `main.yml` gates main (`main / rust`, `main / web`); each `rust` check aggregates the
parallel jobs of `rust.yml` (lint, declare-eval, one instrumented build, partitioned tests, the coverage floor), and `release.yml`
cuts a release from main and ships it (`release / please` finds a merged release pull request, `release / cut` tags
it and `release / release-pr` opens the next one, then the build `release / deb`
(a matrix: `overlord_X.Y.Z_amd64.deb` on ubuntu-22.04, `overlord_X.Y.Z_arm64.deb` on ubuntu-24.04-arm, each
natively), attaching nothing; beside it `release / servers` (amd64 images) and `release / server-arm64` (arm64
overlord-server) build every layer but the deb's, wait for their deb job, then build and push under `vX.Y.Z-<arch>`;
`release / publish` attaches the debs only once every deb passed, then `release / apt` publishes the amd64 deb to
apt.sherpas.com (`scripts/ci/linux-apt.sh`) and `release /
server-index` assembles overlord-server's linux/amd64 + linux/arm64 index, tags and signs every image with KMS
`alias/overlord-release-signing` (`scripts/ci/linux-server-image.sh`), and `release / images` attaches their digests as
the release's IMAGES asset). The apt Release is signed by the credential broker's oracle, which holds the apt
key and signs only a tag pointing at the commit the job's OIDC token names, on main; its signatures are checked against
the pinned `scripts/ci/sherpas-apt.asc`. No apt, AWS or tailnet key is a GitHub secret. A pull request whose every changed file matches one gate's paths skips that gate (the `changes` job
computes them from the diff). A new push cancels the `pr` or `main` run on the previous head
(`concurrency`); a cancelled main run is no verdict for overlordd's main-CI watch.

A step that runs repository or third-party code (install, build, test, release-please) never holds the GitHub App's key
(`gh_app_id`, `gh_app_pem`). Only a mint step holds it: it runs nothing but a copy of `scripts/gh-app-token.ts` checked
against the sha256 the step pins, in an `env -i` environment, and writes a 1 h token naming its repositories and its
permissions (`--repo`, `--permission contents=read`, the least the consumer needs) to `$GITHUB_WORKSPACE/.ci-tokens/`;
the consumer takes it with `scripts/ci/ci-token.sh`, which deletes the file. The script refuses a token without
repositories or permissions, and any write permission on a `pull_request` event. `scripts/gh-app-token.test.ts` fails
the gate when a step holds the key otherwise or pins a stale hash: after editing the script, update every pin it names.

Every secret lives in the GitHub environment `release`, never in the repository's secrets: it deploys from `main` and
`v*` tags only and has no required reviewer (merging the release pull request is the approval), so the workflow of a
pushed branch gets none. Only the jobs that need a secret run in it (`release / cut` and `release / release-pr`, which
tag and open the release pull request as the release GitHub App, so its pushes start `pr.yml` like any pull request's),
and a secret sits in the `env` of the one step that spends it, never a job's. `release / apt`, `release / servers`,
`release / server-arm64` and `release / server-index` hold no secret but run in it too: their GitHub OIDC token, whose subject is
`repo:Les-Sherpas@80389571/overlord@1494274056:environment:release` only in that environment, proves the credential broker's workload
`overlord-release` (sesame's public listener, `SESAME_AUTH=github-actions`), which vends its AWS roles and read tokens.
`scripts/gha-trust.test.ts` fails the gate when a job references a secret outside it or in its job `env`, when the release workflow restores a cache, and when a release job attaches files without attesting their build provenance. The rust gates run `cargo deny check advisories sources` (`deny.toml`). Everything else uses the workflow's own token, read-only by default, with a
job-level `permissions` where a job writes (`release / publish` and `release / images` attach the release's files).
No workflow opens pull requests with that token, so none needs the repository setting "Allow GitHub Actions to create
and approve pull requests".

The gate, run through `run_process`: `just check`, `just test`, `just web-gate`.

Web buttons: every button of `web/` is `web/src/components/atoms/Button.tsx` (DESIGN.md, Buttons): a `variant` by what it does (`default`, `outline`, `secondary`, `ghost`, `destructive`, `quiet`, `subtle`, `link`, `row`, `bare`) and a `size` by where it sits (`inline`, `dense`, `control`, `hero`, `flush`; `iconOnly` for the square). A native `<button>` or Base UI's button anywhere else fails `components/atoms/buttonGuard.test.ts`; a look no variant has is a new variant on `Button` and its story, not a local class list.

Side panels: every right-side panel, drawer, detail view or side sheet of `web/` opens docked in the right zone as a tab through the right-zone tab host that files and Brief use (one tab per item, reopening focuses it, closed per tab); never a floating or inline side column, an overlay drawer or a panel with its own close button. A modal for a confirmation or a short form is not a side panel. `web/src/features/dock/sidePanelGuard.test.ts` enforces it: fix the change, never loosen the guard.
