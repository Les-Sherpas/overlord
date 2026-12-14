# CI migration: Woodpecker → GitHub Actions

Status: approved design (radio approval 2026-12-13: "write the spec, then plan and implement from it").
Scope: everything in one PR — the workflows, the scripts they run, overlordd's `ci_main`/merge-gating
code that reads the CI, and the docs. Woodpecker is fully retired.

Why: Woodpecker runs on self-managed agents and Mac VMs the team keeps alive by hand; GitHub Actions
on the public repo is free and hosted (macOS included), so the agent fleet and the volume/pool/slot
machinery die with the migration.

## 1. Workflow files

Three files under `.github/workflows/`. Every workflow sets an explicit `name:` — the check run name
is `<workflow> / <job>`, and overlordd reads those names.

### 1.1 `pr.yml` (`name: pr`) — pull requests

| job | runner | needs | condition | check name |
|---|---|---|---|---|
| `changes` | ubuntu-24.04 | — | always | `pr / changes` |
| `rust` | ubuntu-24.04 | changes | `always() && changes.outputs.rust == 'true'` | `pr / rust` |
| `oasdiff` | ubuntu-24.04 | changes | `always() && changes.outputs.rust == 'true'` | `pr / oasdiff` |
| `web` | ubuntu-24.04 | changes | `always() && changes.outputs.web == 'true'` | `pr / web` |
| `leaks` | ubuntu-24.04 | — | always | `pr / leaks` |
| `macos` | macos-15 | changes | `always() && changes.outputs.macos == 'true'` | `pr / macos` |
| `test-macos` | macos-15 | changes | `changes.outputs.macos == 'true'` | `pr / test-macos` |

- **`changes`** computes the Woodpecker path semantics GHA's `paths:` cannot express (skip only when
  EVERY changed file matches, default-deny, empty diff runs everything). It checks out with
  `fetch-depth: 0`, computes `merge_base = git merge-base HEAD origin/<base_ref>` and runs
  `scripts/ci/pr-changes.sh`, which writes `merge_base`, `rust`, `web`, `macos` to `$GITHUB_OUTPUT`.
  - `rust=true` unless every changed file is under `web/**` or `packages/**`, except that any changed
    `web/package.json`, `web/bun.lock` or `packages/*/package.json` forces it. Empty diff → `true`.
  - `web=true` unless every changed file is under `crates/**`, with the same shared-manifest escape
    and the same empty-diff rule.
  - `macos=true` when any changed file matches the release-build include list: `packaging/release/**`,
    `packaging/macos/**`, `packaging/pins.lock`, `rust-toolchain.toml`, `Cargo.toml`, `Cargo.lock`,
    `crates/overlord-app/**`, `.github/workflows/release.yml`, `scripts/ci/macos-*`, and the Rust code that runs a
    shell or subprocess (`crates/overlord/src/vault/**`, `crates/overlord/src/processes/**`,
    `crates/overlord/src/models_file.rs`), whose tests meet BSD userland only on macOS, and
    `.github/workflows/pr.yml`, which defines the macOS jobs.
- **`rust`** = the Linux Rust gate (`linux-rust.yaml`'s steps, see §3.1). The oasdiff steps move out
  of it into their own job (§1.2 note).
- **`oasdiff`** = the API/plugin contract diff, as its own job. It needs no Rust build: on a green
  `pr / rust` the committed `openapi.json` IS the generated document (`just test` fails on drift), so
  the job checks out the merge base into `.base/` (from `changes.outputs.merge_base`, sparse: it only
  reads `openapi.json` and `contract/`) and runs `scripts/ci/linux-oasdiff-breaking.sh`, which now
  installs pinned `oasdiff` itself and needs only bun for   `scripts/contract-breaking.ts`. It does not wait for `rust`: like Woodpecker's step (`when: status: [success, failure]`)
  it runs while `rust` may still be failing, and compares committed-base against committed-head.
- **`web`** = the web gate (`linux-web.yaml`): setup-node 24, bun, `just web-gate` with
  `VITEST_FS_MODULE_CACHE_PATH` pointed at a run-scoped temp dir.
- **`leaks`** = `linux-leaks.yaml` unchanged in substance: gitleaks (pinned image digest
  `ghcr.io/gitleaks/gitleaks:v8.30.1`) over `merge_base..HEAD`, then `bun scripts/synthetic-data.ts`
  over the changed-file list. Runs on every PR, any path, no cache, no secret.
- **`macos`** = the release-build dry run (`macos-release.yaml`'s pull_request event): the same build
  and checks, nothing minted, nothing uploaded (`macos-release-source.sh`'s default branch already
  gives `publish=0`; no step references a secret). 40–60 min on the hosted macOS runner; accepted.
- **`test-macos`** = `main.yml`'s `macos` on the pull request, gating (unlike `pr / macos`, which
  `merge.ignored-checks` ignores): the same cache key, tools and `scripts/ci/macos-test.sh build` then
  `test` steps, run in parallel with the dry run.
- `concurrency`: group `pr-${{ github.event.number || github.ref }}`, `cancel-in-progress: true` —
  superseded PR pushes stop the old run.

### 1.2 `main.yml` (`name: main`) — push to main, workflow_dispatch

| job | runner | condition | check name |
|---|---|---|---|
| `rust` | ubuntu-24.04 | always | `main / rust` |
| `web` | ubuntu-24.04 | always | `main / web` |
| `macos` | macos-15 | always | `main / macos` |

- `rust`/`web`: the same gate bodies as `pr.yml`'s, without the changes gate and without the oasdiff
  job (a contract break on main is caught by the PR that made it; main re-runs the gates only).
- `macos` = `macos-rust.yaml`: full workspace `cargo build --all-targets` + `cargo nextest` with
  `CARGO_BUILD_WARNINGS=deny` and `RUSTFLAGS: -A linker_messages` (the `__eh_frame` compact-unwind
  workaround, documented in `scripts/ci/macos-test.sh`, which `pr / test-macos` runs too). No coverage, no
  lints beyond rustc — same as today.
  `workflow_dispatch` keeps Woodpecker's "prove a branch on macOS by hand" (dispatch runs on any ref).

### 1.3 `release.yml` (`name: release`) — push to main, push of `v*.*.*` tags, workflow_dispatch

Inputs on `workflow_dispatch`: `tag` (a `vX.Y.Z` string), `dry_run` (boolean). This replaces
Woodpecker's `TAG=`/`DRY_RUN=1` pipeline variables.

| job | runner | needs | condition | check name |
|---|---|---|---|---|
| `please` | ubuntu-24.04 | — | push to main, or any workflow_dispatch | `release / please` |
| `macos` | macos-15 | please | see below | `release / macos` |
| `deb` | rust:1-bookworm container | please, macos | see below | `release / deb` |
| `apt` | debian:bookworm-slim container | please, deb | see below | `release / apt` |
| `tap` | ubuntu-24.04 | please, macos | see below | `release / tap` |

- Every downstream job's `TAG`/`CI_PIPELINE_EVENT`/`DRY_RUN` env resolves its source: a tag push
  (`CI_PIPELINE_EVENT=tag`, `CI_COMMIT_TAG=github.ref_name`), a dispatch with `tag`
  (`manual`; `DRY_RUN=1` when `inputs.dry_run`), or the `please` job's output
  (`manual`; no `DRY_RUN`).
- **`please`** = `linux-release-please.yaml`: `npm ci --ignore-scripts --prefix scripts/ci/release-please`,
  two minted App tokens (`release-please-github-release`, `release-please-release-pr`; Contents, Pull
  requests, Issues write on this repo only), then `scripts/ci/linux-release-please.sh github-release`
  and `release-pr` in that order. After `github-release` succeeds it fetches tags and outputs
  `tag = $(git tag --points-at HEAD)` — non-empty only when the merged release PR's commit was tagged,
  which is what starts the downstream jobs in this same run (a `GITHUB_TOKEN` tag push cannot trigger
  another workflow; the App token's can, but the needs-chain makes the relay unnecessary).
- Downstream condition (all four): `always() && ( tag-push || dispatch-with-tag || please.outputs.tag != '' )`.
  `always()` so a failed `please` still shows the release jobs as skipped, not dropped.
- Ordering: `macos` first; `deb` → `apt` chained; `tap` parallel to the deb chain, after `macos` —
  the tap never ships before the zip exists (Woodpecker's `depends_on`, preserved).
- `concurrency`: group `release`, `cancel-in-progress: false` — two overlapping main pushes queue;
  the second finds the release already cut (`linux-release-please.sh` logs it) and its
  `please.outputs.tag` is empty, so nothing re-publishes.
- The four build/publish jobs also keep their per-job guards: a `DRY_RUN` run mints the read token
  and uploads nothing (the scripts already branch on `DRY_RUN`).

## 2. Check names, as overlordd reads them

| surface | names |
|---|---|
| PR heads | `pr / rust`, `pr / oasdiff`, `pr / web`, `pr / leaks`, `pr / macos`, `pr / test-macos` |
| main heads | `main / rust`, `main / web`, `main / macos` |
| release | `release / please`, `release / macos`, `release / deb`, `release / apt`, `release / tap` |

- Skipped jobs (a path-gated `pr / rust` on a web-only PR) produce check runs with conclusion
  `SKIPPED`; `merge::ci` already reads `SKIPPED` as green (its test at `merge/ci.rs` ~280).
- `merge::gh::IGNORED_CHECKS_DEFAULT` was `ci/woodpecker/*/macos-*` ("the macOS Woodpecker workflows,
  whose CI agent is down and so not trusted to report"). The new default is `pr/macos-dry-run`-shaped:
  the PR dry run stays non-gating (it is a 40–60 min informational build, as in Woodpecker).
  Exact value: `pr/macos*` — matched by `glob_match`, lowercased.
- `ci_main` reads main's history through `statusCheckRollup` (GHA posts check runs, not commit
  statuses; `RollupItem` in `overlord-core/src/github.rs` already covers both shapes):
  - gate checks: names starting `main / `, plus `release / please` (Woodpecker's `linux-release-please`
    was a push workflow; a red `please` on main's head is a main failure, modulo `already_cut_release`);
  - release-build checks: `release / macos`, `release / deb`, `release / apt`, `release / tap` — red
    ones are told to the main session (the old failed-tag-pipeline path), never gate main's head;
  - `TAG_CONTEXT_PREFIX` dies: the release jobs run on the merge commit, which is main's head, so
    there is no separate tagged-commit surface any more;
  - skipped (`SKIPPED`) and succeeded are green; a head with no gate check at all is neither red nor
    pending (same rule as merge::ci), and `head_is_stale` still fires when nothing ran 20 min after
    the push.
- `overlord-core::github::check_name()` strips prefixes for display: the new `pr / `, `main / `,
  `release / ` join the Woodpecker ones it already strips (old names keep stripping while any history
  shows them).

## 3. Scripts

### 3.1 Moves and rewrites (`scripts/ci/`, all paths relative to the repo root)

| from | to | change |
|---|---|---|
| `.woodpecker/scripts/ci-token.sh` | `scripts/ci/ci-token.sh` | verbatim (`CI_WORKSPACE` env the workflows export) |
| `.woodpecker/scripts/linux-gh.sh` | `scripts/ci/linux-gh.sh` | verbatim |
| `.woodpecker/scripts/linux-oasdiff-breaking.sh` | `scripts/ci/linux-oasdiff-breaking.sh` | drops `linux-env-rust.sh`; downloads pinned oasdiff itself; `.base` from the job's checkout |
| `.woodpecker/scripts/linux-release-deb.sh` | `scripts/ci/linux-release-deb.sh` | source path of `ci-token.sh`; unchanged logic |
| `.woodpecker/scripts/linux-apt.sh` | `scripts/ci/linux-apt.sh` | same |
| `.woodpecker/scripts/linux-homebrew-tap.sh` | `scripts/ci/linux-homebrew-tap.sh` | same |
| `.woodpecker/scripts/linux-release-please.sh` | `scripts/ci/linux-release-please.sh` | `.woodpecker/release-please` → `scripts/ci/release-please` |
| `.woodpecker/scripts/macos-env.sh`, `macos-tools.sh`, `macos-release-env.sh`, `macos-release-source.sh`, `macos-release-tag-tree.sh` | `scripts/ci/macos-*.sh` | verbatim but the `ci-token.sh` source path |
| `.woodpecker/release-please/{package.json,package-lock.json}` | `scripts/ci/release-please/` | verbatim |
| new | `scripts/ci/pr-changes.sh` | the `changes` job's predicate (§1.1) |
| new | `scripts/ci/checked-bun.sh` | the checked-copy runner: holds the sha256 pins (bun linux-x64 and darwin-aarch64, `scripts/gh-app-token.ts`, `scripts/gh-release-asset.ts`) as consts, copies the named script into a temp dir, verifies it, ensures that pinned bun is on PATH, and runs the copy under `env -i` with only `HOME`, `PATH`, `GH_APP_ID`, `GH_APP_PEM`, `CI_PIPELINE_EVENT` passed through |
| new | `scripts/ci/rust-gate.sh` | the Linux Rust gate body (§3.2), one entry point for `pr.yml` and `main.yml` |
| new | `scripts/ci/web-gate.sh` | the Linux web gate body |
| new | `scripts/ci/gha-trust.ts` + `gha-trust.test.ts` | replaces `scripts/woodpecker-trust.ts` (§5) |

The scripts keep the `CI_*` variable names they already read (`CI_PIPELINE_EVENT`, `CI_COMMIT_TAG`,
`CI_REPO`, `CI_WORKSPACE`); the workflows export them from `github.context` values. No script grows a
`GITHUB_*` dependency except where the old name had no meaning.

### 3.2 The Linux Rust gate body (`scripts/ci/rust-gate.sh`)

One script, both workflows: toolchain check (`rustup show active-toolchain` — GitHub runners ship
rustup and resolve `rust-toolchain.toml`), pinned just/nextest/cargo-llvm-cov install (the
`linux-tools.sh` pins and sha checks, minus oasdiff — that moved to the oasdiff job — and minus the
volume/pool/slot machinery), then:

1. `just check-light`
2. `CARGO_BUILD_WARNINGS=deny RUSTC_WORKSPACE_WRAPPER=clippy-driver cargo llvm-cov nextest --locked
   --workspace --no-report -E 'none()' --no-tests=pass` (the workspace lint rides the test build,
   as in `linux-rust.yaml`)
3. `cargo clippy --locked -p overlord-app -- -D warnings`
4. `just test`

The oasdiff steps of the old `linux-rust.yaml` live in the `pr / oasdiff` job instead (§1.1).

Env mirrors `linux-env-rust.sh`'s non-volume parts: `CARGO_INCREMENTAL=1`, `NEXTEST_NO_FAIL_FAST=1`,
`CARGO_PROFILE_DEV_DEBUG`/`CARGO_PROFILE_TEST_DEBUG=line-tables-only`, `CARGO_BUILD_JOBS=4`.
`HOME` stays the runner's (each hosted job has a fresh VM).

The uid-1000 dance, the target-dir pool, the build slots, `tools.lock`, the `owner`/`target`/`release`
steps and `linux-target-rust.sh` die: hosted runners are per-job VMs, non-root natively, and the
tests that needed non-root run as-is.

### 3.3 Caching

- PR jobs may read and write the Actions cache (GHA scopes PR-written caches to the PR's merge ref,
  so a fork PR cannot poison a main-run cache).
- Main jobs read and write the cache; **release jobs (release.yml's five) and the `pr / leaks` job
  read no cache at all** — a release never builds from anything a pull request could have written
  (the old `woodpecker-trust.ts` rule, carried over).
- Rust jobs (pr, main, macos): `Swatinem/rust-cache` (third-party, pinned to a full commit SHA) —
  it caches cargo's registry and the dependency half of `target/`, pruned to fit GHA's 10 GB repo
  cache cap; caching the raw `target/` would not.
- Web job: cache `~/.bun/install/cache` (plain `actions/cache`, pinned SHA) keyed on `web/bun.lock`.
- macOS jobs cache `~/cache` (`macos-env.sh`'s root) keyed on `rust-toolchain.toml` + `Cargo.lock`
  for the main gate; the release macOS job uses no cache.

## 4. Secrets

Repo secrets, same names, moved to GHA repo settings (operator action, §9): `gh_app_id`,
`gh_app_pem`, `apt_signing_key`, `apt_aws_access_key_id`, `apt_aws_secret_access_key`,
`apt_cloudfront_distribution_id`. `APT_BUCKET=sherpas-apt` stays a plain env in `release.yml`.
`WOODPECKER_TOKEN` dies — overlordd no longer reads it (§6).

Mint discipline, unchanged in substance: only the mint step holds `gh_app_id`/`gh_app_pem`; it runs
`scripts/gh-app-token.ts` as the checked copy via `scripts/ci/checked-bun.sh` under `env -i`, and
writes token files under `.ci-tokens/` that `ci-token.sh` consumes-and-deletes. `gh-release-asset.ts`
uploads run the same checked-copy way. `scripts/gh-app-token.ts` and `scripts/gh-release-asset.ts`
are untouched.

## 5. Trust gate: `scripts/gha-trust.ts`

Replaces `scripts/woodpecker-trust.ts`; its test stays a gate test (`bun test`). It parses every
`.github/workflows/*.yml` and fails on:

- **(a) reachability**: any job reachable from a `pull_request` event that references `secrets.*`,
  directly or through a step env — GHA withholds secrets from fork PRs natively, so this one static
  rule replaces the whole old volume/clone matrix (it subsumes the old rule (b): the dry-run jobs in
  `release.yml` prove a workflow may trigger on `pull_request` as long as no PR-reachable job
  references a secret);
- **(c) pinning**: every third-party `uses:` pinned to a full commit SHA (first-party `actions/*`
  and `Swatinem/rust-cache` included); container images digest-pinned where Woodpecker pinned them
  (`oven/bun:*@sha256:…`, gitleaks) — the `rust:1-bookworm` / `debian:bookworm-slim` / hosted-runner
  images stay tag-pinned, as they were;
- **(d) mint shape**: every step that references `gh_app_id`/`gh_app_pem` runs
  `scripts/ci/checked-bun.sh` (the checked-copy + sha-pin + `env -i` shape), verified structurally;
- a release job (`release.yml`'s five) must not restore a cache (`actions/cache`, `rust-cache`).

## 6. overlordd Rust migration (the interlocking core)

`ci_main` reads GHA the way it read Woodpecker: through `gh api` GraphQL as the repository's `gh`
account (`gh_env`), one call, no new secret.

- `crates/overlord/src/ci_main/github.rs`
  - `HISTORY_QUERY`: `status { contexts … }` → `statusCheckRollup { … on CheckRun { name status
    conclusion detailsUrl } … on StatusContext { context state targetUrl } }`, deserialized into the
    existing `RollupItem` union.
  - `PUSH_CONTEXT_PREFIX` → `MAIN_CHECK_PREFIX: &str = "main / "`; `TAG_CONTEXT_PREFIX` deleted;
    add `RELEASE_CHECK_PREFIX: &str = "release / "`.
  - `PipelineRef` (a Woodpecker pipeline number parsed from a status URL) → a GHA run id parsed from
    a check run's `detailsUrl` (`/actions/runs/<id>`); `main_history` loses its `server: &str`
    parameter.
  - `Check`/`Run`/`Commit` keep their shapes; `check(state, …)` now matches by name prefix.
  - `RELEASE_WORKFLOW: &str = "release / please"`.
  - restart: `gh run rerun <id> --failed`; failed job + log excerpt: `gh run view <id> --log-failed`
    (tail kept, as `failed_step_log` kept a tail).
- `crates/overlord/src/ci_main/woodpecker.rs` — deleted. Its `WoodpeckerApi`, `failed_step_log` and
  the restart path are replaced by the `gh`-based equivalents above, in a new `ci_main/actions.rs`
  (same module role, GHA-native).
- `crates/overlord/src/ci_main/pass.rs` — `WOODPECKER_SETTING`, `CiConfig.woodpecker`,
  `woodpecker_server()`, `check_woodpecker()`, `OpenWoodpecker` all deleted; `REPO_SETTING` alone
  gates the watch; the `CiDeps` opener becomes the GHA one.
- `crates/overlord/src/ci_main/{decide,state,body}.rs` — same semantics; the push/tag split becomes
  the gate/release split of §2; `body.rs`'s test fixtures' `/woodpecker/src/…` log paths become GHA
  log excerpts.
- `crates/overlord/src/merge/ci_red.rs`, `merge/post_merge.rs` — drop the WoodpeckerApi imports and
  the `ci-main.woodpecker` error string ("no Woodpecker server is set (ci-main.woodpecker)" → the
  watch needs no second setting; reword to the `ci-main.repo` gate).
- `crates/overlord/src/merge/gh.rs` — `IGNORED_CHECKS_DEFAULT` → `pr/macos*`.
- `crates/overlord/src/config/stored.rs` — the `ci-main.woodpecker` setting row and its
  `check_woodpecker` validator removed.
- `crates/overlord/src/secrets/mod.rs`, `self_service.rs` — `woodpecker_token: SecretRef` and its
  `self_service` use removed.
- `crates/overlord-core/src/github.rs` — `WOODPECKER_PREFIXES` retargeted (§2).
- Test fixtures updated in place: `ci_main/tests/ci_main_pass.rs`, `ci_main/tests/passes.rs`,
  `merge/gh.rs` (its rollup fixtures), `merge/gh_batch.rs`, `merge/ci.rs` (rollup fixtures),
  `merge/ci_red.rs`, `merge/merge_slots/ci.rs`, `merge/merge_slots/passes/callable.rs`,
  `migration_collision.rs`, `overlord-core/src/github.rs` doc comment, `ci_main/pass.rs` doc
  comments. `guard_rules.rs`'s `"ci: woodpecker (#5)"` is a commit-title test string — left alone.

## 7. Docs

- Root `AGENTS.md`: the "CI" section rewritten to GHA (the trust rules of §5, the mint shape, the
  check names, no volumes); the "Test data" section's `.woodpecker/linux-leaks.yaml` reference →
  `.github/workflows/pr.yml`'s leaks job.
- `README.md` "Cut a release": same flow, GHA names (`release / please` …, workflow_dispatch
  `tag`/`dry_run`), the hand-cut path still works (a pushed tag starts `release.yml`).
- `justfile`: the `leaks` recipe's doc comment path; any other `.woodpecker` reference in recipes'
  comments.
- Every remaining `.woodpecker` reference in `docs/` and comments: grep and rewrite to the GHA
  equivalent or drop with the dead sentence.

## 8. Deletions

`.woodpecker/` in its entirety (9 yamls, `scripts/`, `release-please/`), `scripts/woodpecker-trust.ts`
and its test (replaced), `ci_main/woodpecker.rs`, the `WOODPECKER_TOKEN` secret plumbing,
`ci-main.woodpecker` setting.

## 9. Operator actions outside the repo (stated in the PR)

1. Move the six secrets into GHA repo settings (same names).
2. Delete the `WOODPECKER_TOKEN` secret and the `ci-main.woodpecker` setting in live workspaces.
3. Shut the Woodpecker server and agents down after the PR merges.
4. The GitHub App `les-sherpas-woodpecker-ci` keeps its name; only `release / please` and `release / tap` use it.
5. Branch protection: if any required check names the old contexts, retarget them to the §2 names.

## 10. Verification

- `actionlint` over the three workflows (if available; else `yamllint`-level reading).
- `bun test scripts/gha-trust.test.ts` (the gate test) and `bun scripts/ci/gha-trust.ts`.
- `cargo nextest -p overlord` over the `ci_main` and `merge` suites (the interlocking core), then
  `just check-light` (fmt + the light clippy + biome/tsc over scripts/ and extension/ — the moved
  scripts are covered there).
- Web untouched: no `web/` or `packages/` change in the diff.
- `bun test` for any touched script test (gha-trust).
- The workflows themselves prove out only on GitHub after merge — stated as the PR's residual risk,
  with the first main push as the live check.

## 11. Risks

- **First main push after merge is the first real GHA run.** Mitigation: the workflows mirror the
  Woodpecker steps command-for-command; a red `main / *` opens the usual ci_main ticket.
- **Hosted macOS is slower than the Mac VM pool** (40–60 min release build): accepted at design time.
- **Actions cache eviction** (10 GB): rust-cache prunes to dependency artifacts; a cold run is the
  fallback and only costs time.
- **release-please's opened PR must carry CI**: the App token opens it, so it does (a `GITHUB_TOKEN`
  PR would not start `pr.yml`; the App's does).
- **Check-run name drift** if a job is renamed: `ci_main` and `IGNORED_CHECKS_DEFAULT` read exact
  names; the spec's §2 table is the contract, and both sides' tests pin it.
