# Beta release channel: implementation plan

Implements [the beta release channel spec](../design/beta-release-channel/README.md) once the owner approves it. Decision IDs
(D1…D18) and risks (R1…R4) refer to the spec. Four tickets; T2 and T3 are independent, T1 and T4 come after both.

## Order and rollout

1. T2 (build and tap) and T3 (updater and settings) in parallel. Neither changes what any Mac sees: no beta tag exists
   yet, and old runtimes ignore prereleases.
2. A stable release carrying T2 and T3 (today's flow), so every Mac that will choose `beta` runs code that understands
   it.
3. T1 (release-please) and T4 (docs) together, merged right after a stable release, so no stable release PR is open
   when the push step starts producing beta PRs. From then on, merging the release PR cuts a beta.
4. The first beta proves the tag trigger ([INFERENCE] in the spec, §4) and R3; the first `RELEASE=stable` run proves R4.

## T1. release-please config and workflow

Files:

- `release-please-config.json`: add the extra file `{"type": "json", "path": ".release-please-manifest.beta.json",
  "jsonpath": "$['.']"}`.
- `release-please-config.beta.json` (new): the stable config plus `"prerelease": true` and, in `packages["."]`,
  `"skip-changelog": true`; no `versioning`, no `prerelease-type`, same `extra-files` as stable minus the beta manifest.
- `.release-please-manifest.beta.json` (new): `{".": "<the current stable version>"}`.
- `.woodpecker/scripts/release-please-pr.js` (new, CommonJS, run by the `node:24-bookworm` step):
  - `release-please-pr.js beta|stable`, contract in spec §2.2; library from `.woodpecker/release-please/node_modules`
    (`require('release-please')`, `Manifest`, `GitHub`, `build/src/version`), logger set to stderr so stdout is one JSON
    object; `GH_TOKEN`, `CI_REPO`, `DRY_RUN` from the environment as `linux-release-please.sh` reads them.
  - Exports the pure `nextBetaVersion(stable: string, lastBeta: string): string` (`S-beta.N`), and
    `isPromotionPending(openPullRequests)` (label `release: stable` on the release branch's open PR).
- `scripts/release-please-pr.test.ts` (new, run by `bun test scripts` in `just test`): `nextBetaVersion` for a first
  beta, the next beta of the same `S`, a new `S` after a `feat`, a new major, the line after a stable; an invalid
  `lastBeta` throws naming it; `isPromotionPending` true/false.
- `.woodpecker/scripts/linux-release-please.sh`: `github-release` runs with `release-please-config.beta.json` and
  `.release-please-manifest.beta.json` (D6); the `release-pr` command is replaced by `node
  .woodpecker/scripts/release-please-pr.js "$mode"`, `mode` = `stable` when the manual variable `RELEASE=stable`, else
  `beta`.
- `.woodpecker/linux-release-please.yaml`: header comment rewritten for the two modes; steps and secrets unchanged.

Interfaces produced: the JSON printed by `release-please-pr.js` (spec §2.2); the label `release: stable`; the two
manifests' meaning.

Acceptance:

- `bun test scripts/release-please-pr.test.ts` green.
- A manual Woodpecker run `DRY_RUN=1` on the PR branch prints `{"action":"dry-run",…,"release_as":"X.Y.Z-beta.1"}` for
  `beta` and the stable version for `RELEASE=stable` (or the D7 refusal), and creates nothing.
- After merge: the next push to `main` opens `chore(main): release X.Y.Z-beta.1`; merging it creates the GitHub
  prerelease `vX.Y.Z-beta.1` and GitHub's Latest stays the last stable.
- The first `RELEASE=stable` run opens `chore(main): release X.Y.Z` labelled `release: stable`; a push while it is open
  logs `{"action":"skip",…}`; merging it creates `vX.Y.Z` as Latest, not prerelease (closes R4), `CHANGELOG.md` gains
  one folded section, both manifests read `X.Y.Z`.
- The beta script logs release-please's stderr and exits non-zero with its message on any failure; no output is
  discarded.

## T2. Build and tap

Files:

- `.woodpecker/scripts/macos-release-source.sh:28`, `packaging/release/build.sh:62` (and `:55`'s tag check): accept
  `X.Y.Z-beta.N` (`^[0-9]+\.[0-9]+\.[0-9]+(-beta\.[1-9][0-9]*)?$`).
- `.woodpecker/macos-release.yaml`: no logic change; the comment's `vX.Y.Z` mentions cover the beta form. Info.plist
  stamping per D16; the "check the app" step compares against the same stamped values.
- `packaging/homebrew/overlord@beta.rb` (new): spec §4; `packaging/homebrew/overlord.rb`: `conflicts_with cask:
  "overlord@beta"`.
- `packaging/homebrew/update-cask.sh`: accept the beta form; the never-walk-back guard compares SemVer with prerelease
  (core numerically, then a release above its betas, then N numerically), no `sort -V`; refuse a prerelease version when
  the template's `cask "<token>"` is `overlord`.
- `.woodpecker/scripts/linux-homebrew-tap.sh`: accept the beta form; tap release `--prerelease --latest=false` for a beta;
  beta → `Casks/overlord@beta.rb` only; stable → `Casks/overlord.rb` and `Casks/overlord@beta.rb`, one commit.
- Tests: none new. The shell scripts cannot be unit-tested without spawning them (AGENTS.md, "Tests"); their beta
  handling is proven by the acceptance runs below. The unit-tested ordering is the Rust one (T3).

Interfaces produced: asset and tag names (D18); `Casks/overlord@beta.rb` with `version "X.Y.Z[-beta.N]"`.

Acceptance:

- A pull-request run of `macos-release` with `Cargo.toml` set to `10.1.0-beta.1` builds and checks
  `overlord-10.1.0-beta.1-darwin-arm64.tar.gz` and `Overlord-10.1.0-beta.1.zip`; the unzipped app passes `codesign
  --verify --strict` and opens on a Mac (closes R3, or apply D16's reversal).
- `linux-homebrew-tap` manual run `TAG=<a beta tag> DRY_RUN=1` prints only `Casks/overlord@beta.rb`; `TAG=<a stable tag>
  DRY_RUN=1` prints both casks (once a beta tag exists, i.e. after T1).
- `update-cask.sh 10.1.0-beta.1 <sha> packaging/homebrew/overlord.rb <tmp>` exits non-zero naming the refusal;
  `update-cask.sh 10.1.0-beta.1 … overlord@beta.rb <cask at 10.1.0>` refuses the walk-back; `10.1.0` over
  `10.1.0-beta.2` passes.

## T3. Updater and settings

Files:

- `crates/overlord-core/src/version.rs`: `SemVer { major, minor, patch, pre: Option<Prerelease> }`, `enum Prerelease {
  Beta(NonZeroU64) }`, hand-written `Ord`, `parse`/`Display`/`of_tag`/`tag` for the beta form, `is_prerelease()`.
  Every struct literal of `SemVer` gains `pre: None` (run `lsp` references first).
- `crates/overlord/src/upgrade/stability.rs` (new) and `mod.rs`: spec §3.3.
- `crates/overlord/src/config/stored.rs`: `UPGRADE_STABILITY = "upgrade.stability"` and its `StoredSpec` (two options,
  Section::Upgrade, default `stable`); `crates/overlord/src/config/settings.rs`: its row after `upgrade.channel`.
- `crates/overlord/src/upgrade/release.rs`: `release_of(r, channel, stability)` with D11, `latest_of(json, stability)`,
  `fetch_latest(…, stability)` with `per_page=100` and the two tap casks, `release_in` with D11 only, `Latest.stability`,
  `cached(state, channel, stability)`, `check(…, stability, …)`.
- `crates/overlord/src/upgrade/channel.rs`: `TAP_BETA_CASK = "Casks/overlord@beta.rb"`.
- Callers of `check`/`cached`/`fetch_latest` (`advise.rs`, `cli/upgrade.rs`, `panel.rs`, `run.rs`): pass
  `host_stability` beside `host_channel`.
- `packaging/macos/upgrade` (regex, `newer()`), `packaging/macos/upgrade-job.sh:44` (regex).
- `packaging/macos/install`: D15 (the app's `CFBundleVersion` when it is a beta; `overlord config set --id
  upgrade.stability --value beta` after the daemon answers; confirm `config set` of this id is accepted from the
  installer's shell, not only from the main session).
- Tests next to the code: `SemVer` parse/display/order (`10.1.0-beta.1 < 10.1.0-beta.2 < 10.1.0-beta.10 < 10.1.0 <
  10.1.1-beta.1`; `10.1.0-beta`, `10.1.0-beta.0`, `10.1.0-rc.1`, `10.1.0-beta.01` unparsable); `release_of` for each
  (flag, version, stability) combination; `latest_of` under `beta` returning the stable once it passes the beta, under
  `stable` never a beta; the tap reading both casks under `beta`; `cached` ignoring another stability; `is_newer`
  across a beta; `version_of_tarball` and `is_version_dir` for a beta name; the stored setting's default and unknown
  value.

Interfaces produced: `Stability`, `SemVer::pre`, `Latest.stability` in `latest.json`, the `upgrade.stability` setting row.

Acceptance: `just check`; `cargo nextest run -p overlord-core -E 'test(version)'` and `cargo nextest run -p overlord
-E 'test(upgrade)'` green; `just web-gate` green (the settings row is server-driven; no web change expected); coverage
floors hold.

## T4. Docs

Files:

- `README.md`, "Upgrade overlord": a **Stability** paragraph beside **Update channel** (values, default, what each is
  offered, the return to stable, `--ref` of a beta, switching never downgrades); the first install of the beta cask.
- `README.md` (or wherever the release flow is documented; `linux-release-please.yaml`'s header is the reference
  today): the two modes, the promotion run `RELEASE=stable`, the D7 refusal, the hotfix sequence (spec §2.3), the
  `release: stable` label.
- `packaging/homebrew/overlord@beta.rb` caveats: switching casks (`brew uninstall --cask overlord && brew install
  --cask overlord@beta`, and back).

Acceptance: every statement matches T1–T3 as merged; no history or narration (AGENTS.md conventions).

## Not in this plan

- Release branches or a `beta` branch (D1).
- Timed promotions (D17's reversal).
- Changing `linux-release-please.sh`'s existing log grep for `Duplicate release tag:`.
- `scripts/release/` (hand releases).
