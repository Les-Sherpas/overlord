# Plan: migrate CI from Woodpecker to GitHub Actions

Spec: `docs/specs/2026-12-13-github-actions-migration-design.md` (approved). Read it first; this plan
adds the file-by-file order and the slice split. Three slices, disjoint files, run in parallel:

- **A workflows+scripts** — `.github/workflows/`, `scripts/ci/`, `.woodpecker/` (delete),
  `scripts/woodpecker-trust.ts*` (replace).
- **B rust core** — `crates/` only.
- **C docs** — `AGENTS.md`, `README.md`, `justfile`, `docs/` sweep.

No slice commits; the integrator reviews and commits at the join. No slice runs a full build or
suite; the integrator verifies once after the last edit.

## Slice A — workflows, scripts, trust gate

1. **Move** (content-preserving, fix only the internal source paths named):
   `.woodpecker/scripts/{ci-token,linux-gh,linux-release-deb,linux-apt,linux-homebrew-tap,linux-release-please,macos-env,macos-tools,macos-release-env,macos-release-source,macos-release-tag-tree}.sh`
   → `scripts/ci/`; each script's `. .woodpecker/scripts/…` and `"$(dirname …)/ci-token.sh"`
   sources retargeted to `scripts/ci/`. `.woodpecker/release-please/{package.json,package-lock.json}`
   → `scripts/ci/release-please/`.
2. **Rewrite** `scripts/ci/linux-oasdiff-breaking.sh`: drop the `linux-env-rust.sh` source; download
   pinned oasdiff 1.41.0 (sha256 `96365453163118e6503eb71742643d9ee67f91aedbaadd1a1ce9c6213e3b71c7`,
   `oasdiff_1.41.0_linux_amd64.tar.gz`) into a temp dir and put it on PATH; keep the `.base` merge-base
   logic and the plugin-v2 guard verbatim.
3. **New `scripts/ci/bun.sh`**: sourced; puts pinned bun 1.4.4 on PATH — `bun-linux-x64.zip` sha
   `bf8ccbfb2b0b80159e0f9a6d15c55317add8077534dbc6130a3edb52fccb395c`, `bun-darwin-aarch64.zip` sha
   `c240d7f0ccb90c263a849fcdb09b7ee62630d921348ed6aafda86b9d577bc510` — downloaded to a temp dir,
   unpacked, `bun`/`bunx` symlinked into that dir; honours an existing same-version bun.
4. **New `scripts/ci/checked-bun.sh <script.ts> [args…]`**: copies the script into a temp dir, checks
   its sha256 (pins as consts: `gh-app-token.ts` `731d1dfb685f24c2ac45c1301c3a7caea49a0c5e191b201047b319aea455f30e`,
   `gh-release-asset.ts` `1b8eed1f0a917ec70a9b31fee0307559cd185bf483b18e27871a9a3524b5277a`), sources
   `bun.sh`, then `exec env -i HOME=<tmp> PATH=<tmp>/bin:/usr/bin:/bin GH_APP_ID GH_APP_PEM
   CI_PIPELINE_EVENT bun <copy> args…` — the allowlisted env only, the copy never the workspace file.
5. **New `scripts/ci/pr-changes.sh`**: from `BASE_REF` env and a full checkout, writes
   `merge_base`, `rust`, `web`, `macos` to `$GITHUB_OUTPUT` with the spec §1.1 predicates
   (`git diff --name-only --no-renames "$merge_base"…HEAD`; empty diff runs everything; case-globs
   `web/*`, `packages/*`, `crates/*`; shared manifests `web/package.json`, `web/bun.lock`,
   `packages/*/package.json`; the `macos` include list of spec §1.1).
6. **New `scripts/ci/rust-gate.sh`**: spec §3.2 verbatim — pinned just 1.40.0, cargo-llvm-cov 0.9.2,
   nextest (`get.nexte.st/latest/linux`, as today) installs into a per-run bin dir; env
   `CARGO_INCREMENTAL=1 NEXTEST_NO_FAIL_FAST=1 CARGO_PROFILE_DEV_DEBUG=line-tables-only
   CARGO_PROFILE_TEST_DEBUG=line-tables-only CARGO_BUILD_JOBS=4`; steps check-light →
   `CARGO_BUILD_WARNINGS=deny RUSTC_WORKSPACE_WRAPPER=clippy-driver cargo llvm-cov nextest --locked
   --workspace --no-report -E 'none()' --no-tests=pass` → `cargo clippy --locked -p overlord-app --
   -D warnings` → `just test`.
7. **New `scripts/ci/web-gate.sh`**: `bun.sh`, pinned just, `VITEST_FS_MODULE_CACHE_PATH` to a
   run-scoped dir, `just web-gate`.
8. **New `scripts/ci/macos-release.sh build`**: sources `macos-release-env.sh`, then the old
   `macos-release.yaml` steps build-runtime → check-tarball → build-app → check-app → checksums as
   one script honouring `PUBLISHED`/`PUBLISH` guards exactly as the steps did.
9. **Write `.github/workflows/{pr,main,release}.yml`** per spec §1; job and step bodies mirror the
   Woodpecker yamls command-for-command. Third-party `uses:` resolved to full commit SHAs at write
   time — `gh api repos/<owner>/<repo>/commits/<tag> --jq .sha`, the account's token scoped to that
   one command only (global AGENTS.md GitHub rule; never the global active account) — for
   actions/checkout, actions/cache, actions/setup-node, Swatinem/rust-cache; tag kept in a trailing
   comment. Mint steps call `checked-bun.sh` with `GH_APP_ID`/`GH_APP_PEM` from
   `secrets:`; token files under `.ci-tokens/` consumed by `ci-token.sh`.
   - `pr.yml`: changes → rust/oasdiff/web/leaks/macos per spec §1.1. `leaks`: gitleaks via
     `docker run` of `ghcr.io/gitleaks/gitleaks:v8.30.1@sha256:` + its digest (from
     `.woodpecker/linux-leaks.yaml`), synthetic-data via `bun.sh`; both diff against
     `needs.changes.outputs.merge_base`.
   - `main.yml`: rust/web/macos per spec §1.2, plus `workflow_dispatch`.
   - `release.yml`: please/macos/deb/apt/tap per spec §1.3. `deb` in `container: rust:1-bookworm`
     (rustup toolchain install + `bun.sh` inside); `apt` in `container: debian:bookworm-slim`
     (the old apt-get install line plus `unzip`); `tap` on the ubuntu runner.
10. **Write `scripts/ci/gha-trust.ts` + `gha-trust.test.ts`** per spec §5, mirroring
    `woodpecker-trust.ts`'s shape (`Bun.YAML.parse`, unit tests on made-up workflow objects, one test
    over `.github/workflows/*.yml`): (a) reachability of `secrets.*` from `pull_request`, (c) SHA
    pins + image digests, (d) mint shape (a step holding `gh_app_id`/`gh_app_pem` runs
    `checked-bun.sh`), release jobs restore no cache.
11. **Delete** `scripts/woodpecker-trust.ts`, `scripts/woodpecker-trust.test.ts`, then `git rm -r
    .woodpecker`.

## Slice B — the Rust core

Files, per spec §6 (all of them, no partial delivery):
`crates/overlord-core/src/github.rs`;
`crates/overlord/src/ci_main/{github.rs,pass.rs,decide.rs,state.rs,body.rs,mod.rs}` + new
`crates/overlord/src/ci_main/actions.rs` replacing `woodpecker.rs`;
`crates/overlord/src/merge/{ci_red.rs,post_merge.rs,gh.rs}`;
`crates/overlord/src/config/stored.rs`; `crates/overlord/src/secrets/mod.rs`;
`crates/overlord/src/self_service.rs`;
test fixtures: `ci_main/tests/ci_main_pass.rs`, `ci_main/tests/passes.rs`, `merge/gh.rs`,
`merge/gh_batch.rs`, `merge/ci.rs`, `merge/ci_red.rs`, `merge/merge_slots/ci.rs`,
`merge/merge_slots/passes/callable.rs`, `migration_collision.rs`.

Contract (what the integrator's checks will hold):
- `statusCheckRollup` in `HISTORY_QUERY`; `RollupItem` reused; check runs matched by name prefix
  `main / ` (gates) and `release / ` (release machinery), `release / please` also a gate; skipped =
  green; no Woodpecker prefix survives in production code paths (display stripping keeps the old
  prefixes).
- restart = `gh run rerun <id> --failed`; logs = `gh run view <id> --log-failed` tail, via the same
  `Exec` + `gh_env` account pattern; run id parsed from `detailsUrl`.
- `ci-main.woodpecker`, `WOODPECKER_TOKEN`, `OpenWoodpecker`, `woodpecker_server`,
  `check_woodpecker` gone; every deleted symbol's references, tests and fixtures updated in the same
  change; `IGNORED_CHECKS_DEFAULT = "pr/macos*"`.

## Slice C — docs

- Root `AGENTS.md` "CI" section → GHA (§5 rules, mint shape, §2 check names, no volumes);
  "Test data" section's workflow reference → `pr.yml`'s leaks job.
- `README.md` "Cut a release" → GHA names and the workflow_dispatch inputs; hand-cut tag path intact.
- `justfile`: `leaks` doc path; drop the `CI_RUN_ROOT`/`linux-target-rust.sh check-stale` line in
  `coverage-rust-report` (the pool is gone); sweep other `.woodpecker` comments.
- `grep -rn woodpecker docs/ crates/ web/ packages/ extension/ scripts/ justfile README.md AGENTS.md`
  and rewrite or drop every remaining reference except: historical dates in changelogs, the
  `guard_rules.rs` commit-title test string, and the App's own name.

## Join (integrator)

1. Review the three diffs against the spec's contracts (§2 check names, §5 rules, §6 symbols).
2. Verify: `bun scripts/ci/gha-trust.ts` (exit 0), `bun test scripts/ci/gha-trust.test.ts`,
   `cargo nextest -p overlord -p overlord-core` over the `ci_main`+`merge`+core-github filters,
   `just check-light`. Fix, then re-run only what failed.
3. Commit (eval commit namespace), push, open the PR.
