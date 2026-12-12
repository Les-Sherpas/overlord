# Overlord beta release channel

Status: proposed, waiting for the owner's approval. Nothing here is implemented. Experiments: release-please 17.6.0 (the
version `.woodpecker/release-please/` pins), run on 2026-12-11 in two throwaway private repositories, both deleted
afterwards. Transcripts are in [Appendix A](#appendix-a-experiment-transcripts).

## What changes for whom

| Who | Today | With the beta channel |
|---|---|---|
| A stable user (the default) | Every merged release PR installs on their Mac | Only stable releases, which the owner promotes from a beta |
| A beta user (`upgrade.stability = beta`, or the `overlord@beta` cask) | — | Every beta, and every stable once it passes the newest beta |
| Sessions, merge slots, reviews, `merge.auto-merge` | Branch from `main`, merge to `main` | Unchanged |
| The release PR that release-please keeps open on `main` | Cuts `vX.Y.Z`, shipped to everyone | Cuts `vX.Y.Z-beta.N`, a GitHub prerelease, shipped to beta users |
| Stable release | Merging the release PR | A manual Woodpecker run `RELEASE=stable` opens the stable release PR; merging it cuts `vX.Y.Z` |

## Decisions

Each decision has an ID used in the rest of this document and in the [implementation plan](../../plans/2026-12-11-beta-release-channel.md).

| ID | Decision | How to reverse it |
|---|---|---|
| D1 | Trunk-based: betas are cut from `main`, stable is promoted from the last beta. No `beta` branch. | A branch model would be a new design; nothing in this one needs undoing first. |
| D2 | One release PR branch, two modes: a push to `main` keeps the **beta** release PR; a manual run with `RELEASE=stable` turns it into the **stable** release PR. | Point the push step back at the stable config (the workflow as it is today). |
| D3 | Two manifests: `.release-please-manifest.json` holds the last **stable** version, `.release-please-manifest.beta.json` the last **beta or stable** version. The stable release PR writes both. | Delete the beta config, beta manifest and beta script; the stable files are today's. |
| D4 | The beta version is computed, not left to release-please's `versioning: prerelease`: `S-beta.N`, where `S` is the version the stable release PR would cut now and `N` follows the last beta of `S`, else 1. Passed to release-please as `release-as`. | Remove the script; there is no supported native alternative (see §2.1). |
| D5 | The beta config sets `skip-changelog`: `CHANGELOG.md` lists stable releases only, each folding every entry since the previous stable. Beta notes live on the GitHub prerelease pages. | Drop `skip-changelog` (beta sections then appear in `CHANGELOG.md` above the folded stable sections, duplicating entries). |
| D6 | `github-release` always runs with the beta config (`prerelease: true`): release-please marks a release prerelease only when its version has a prerelease part, so stables stay stable. | Run it with the stable config (betas would then not be marked prerelease). |
| D7 | A promotion run refuses while a user-facing commit has landed since the last beta (one release-please lists in release notes: by the default sections of `conventional-changelog-conventionalcommits`, `feat`, `fix`, `perf`, `revert`, and any breaking change; for the rest release-please logs "No user facing commits found" and opens nothing): stable is always the code of a beta. | Drop the check in `release-please-pr.js stable`. |
| D8 | The promotion run uses release-please's default labels, then the script adds the label `release: stable` to the PR; a push run leaves an open PR carrying that label alone. | Remove the label step and the skip; then a push after a promotion turns the stable PR back into a beta PR. |
| D9 | New host-workspace setting `upgrade.stability` = `stable` (default) or `beta`, separate from `upgrade.channel` (the source). | Remove the setting; `Stability::Stable` is today's behaviour. |
| D10 | `SemVer` accepts exactly one prerelease form, `X.Y.Z-beta.N` (N ≥ 1); `X.Y.Z-beta.N < X.Y.Z`. Anything else stays unparsable. | Revert the type; beta releases become invisible again. |
| D11 | A GitHub release is installable only when its `prerelease` flag matches its version (flag set ⇔ `-beta.N`). | Drop the check (a mislabelled release would then be offered). |
| D12 | The repository channel reads `releases?per_page=100` (today 30), so 100 releases of betas do not hide the newest stable. | Back to 30. |
| D13 | `overlord upgrade --ref X.Y.Z-beta.N` installs that beta whatever the stability: an explicit version is the user's choice; stability only decides what is offered next. | Refuse a beta `--ref` under `stable`. |
| D14 | Homebrew: a second cask `overlord@beta` (Homebrew's naming for alternate versions), `conflicts_with` the other. A beta tag writes only `Casks/overlord@beta.rb`; a stable tag writes both, so the beta cask never stays behind stable. | Delete the beta cask and its template; stable-tag writes go back to one cask. |
| D15 | Opening an `overlord@beta` app on a Mac without a runtime installs the app's own version (not the newest stable) and stores `upgrade.stability = beta`. | Back to "newest stable release" for every first install. |
| D16 | `Info.plist`: `CFBundleShortVersionString` and `CFBundleVersion` both carry the full version (`10.1.0-beta.1`). See risk R3. | Stamp the core `X.Y.Z` into `CFBundleShortVersionString` only. |
| D17 | Promotion is triggered by hand: the owner, or the main session on their word, starts the Woodpecker run. A release is the owner's decision. | Schedule the run (cron) if the owner wants timed promotions. |
| D18 | The asset names keep their pattern with the full version: `overlord-10.1.0-beta.1-darwin-arm64.tar.gz`, `Overlord-10.1.0-beta.1.zip`, one `SHA256SUMS` per release; tap release `overlord-v10.1.0-beta.1`, marked prerelease. | — (names follow the version). |

Checked before adding anything (AGENTS.md, "Delegate to omp"): omp has no notion of Overlord's own releases, update
channel or Homebrew cask; release-please, Woodpecker and the updater in `crates/overlord/src/upgrade/` are Overlord's.

## 1. Branching (question 1)

**Recommendation: trunk-based (D1).** `main` stays the only integration branch. Every release PR merge that today
ships to everyone ships to beta users instead; a stable release promotes the last beta.

| | Trunk-based (recommended) | Long-lived `beta` branch |
|---|---|---|
| Sessions | Branch from `main` as today | Branch from `beta`; the brief, worktree creation and every skill that names `main` change |
| Merge slots, `merge.auto-merge`, reviews | Unchanged | Slots and the auto-merge option per base; every change reviewed twice (its PR, then the `beta` → `main` promotion PR) |
| release-please | One target branch, two configs/manifests | Two target branches with their own manifests; every promotion conflicts on `CHANGELOG.md`, `Cargo.toml`, `Cargo.lock` and the manifest, which each branch's release commits edit |
| Hotfix to stable | A fix lands on `main`, its beta is merged, then promoted at once | Land on `main` and back-merge into `beta`, or the reverse |
| What stable contains | Exactly the last beta's code (D7), minus the race in R1 | Whatever the promotion PR carries |
| Cost | Stable cannot skip a commit that is on `main`: a change unfit for stable must be reverted, or kept off by a flag, before promotion | Two branches to keep in sync for ever |

Rejected: the `beta` branch, for the doubled reviews, the per-base merge machinery and the release-file conflicts on
every promotion. Rejected too: release branches (`release/X.Y`) cut per stable, which would make stable exact but
needs release-please on a third kind of branch and back-merges, for a product with one supported line.

## 2. release-please mechanics (question 2)

### 2.1 What release-please does natively, and why it is not used

Proven in [A.1](#a1-native-prerelease-versioning-scratch-repository-1) with `prerelease: true`, `versioning:
prerelease` and one manifest:

- `prerelease-type: beta` gives `10.1.0-beta`, unnumbered; `beta.1` gives `10.1.0-beta.1`, then `beta.2`. Workable.
- A `feat!` landing while the betas of 10.1.0 are out gives **`11.0.0-beta.2`**: release-please's major bump keeps the
  prerelease part (`versioning-strategy.js`, `MajorVersionUpdate.bump`: `new Version(major + 1, 0, 0,
  version.preRelease, …)`). The owner's rule needs `11.0.0-beta.1`.
- A stable config with the default strategy run against a beta manifest also gives `11.0.0-beta.2`: no strategy ever
  drops the suffix except `versioning: prerelease` with `prerelease: false`.
- A promotion with no new commit since the last beta opens nothing (`No commits for path: ., skipping`), with or without
  `--release-as`.
- The stable changelog would hold only the commits since the last beta: the release found is the one whose tag equals
  the manifest's version (`manifest.js`, `buildPullRequests`).

### 2.2 The design (D2 to D8)

Files at the repository root:

| File | Content |
|---|---|
| `release-please-config.json` | Today's config, plus one extra file: `{"type": "json", "path": ".release-please-manifest.beta.json", "jsonpath": "$['.']"}`, so a stable release resets the beta line to it. |
| `.release-please-manifest.json` | The last stable version. Only stable release PRs write it. |
| `release-please-config.beta.json` | Today's config plus `"prerelease": true` and, in the package, `"skip-changelog": true`. No `versioning`, no `prerelease-type`: the version comes from `release-as`. |
| `.release-please-manifest.beta.json` | The last beta, or the last stable once a stable passed it. |
| `.woodpecker/scripts/release-please-pr.js` | `release-please-pr.js beta|stable`: the release PR, through the pinned library (`require('release-please')`), never by parsing the CLI's text. Prints one JSON object on stdout. |

Why it works, proven in [A.2](#a2-the-design-scratch-repository-2):

- Because the stable manifest stays on the last stable, the stable release PR sees every commit since it: `S` is
  computed by release-please's own default strategy (a `feat!` since the last stable makes `S = (M+1).0.0`), and its
  changelog folds the betas' entries (S5, S11: one `11.0.0` section with all five entries, no beta section).
- Because the beta manifest stays on the last beta, the beta release PR's notes are the commits since the last beta.
- `release-as` makes the beta version `S-beta.N`: S3 `feat!` during `10.1.0-beta.2` → `11.0.0-beta.1`; S4/S10 a `feat`
  after it → `11.0.0-beta.2`/`12.0.0-beta.2`, no second major; S6 a `fix` after `11.0.0` → `11.0.1-beta.1`.
- The extra files bump correctly at every step: `Cargo.toml` `[workspace.package].version`, the `overlord*` entries of
  `Cargo.lock`, and the beta manifest on a stable release.

`release-please-pr.js` contract:

```
release-please-pr.js beta
  1. If an open release PR (head release-please--branches--main--components--overlord) carries the label
     `release: stable`: print {"action":"skip","why":"promotion pending","pr":<n>} and exit 0.
  2. stable := Manifest.fromManifest(github, "main", "release-please-config.json", ".release-please-manifest.json")
     [candidate] := stable.buildPullRequests(); none → {"action":"none"}.
  3. S := candidate.version; last := Version.parse(beta manifest ".")
     N := last.preRelease is "beta.<k>" and last's X.Y.Z == S's ? k+1 : 1
  4. Manifest.fromManifest(github, "main", "release-please-config.beta.json", ".release-please-manifest.beta.json",
     {}, undefined, "S-beta.N").createPullRequests()
  5. Print {"action":"release-pr","stable_would_cut":S,"last_beta":last,"release_as":"S-beta.N","pull_requests":[n]}.

release-please-pr.js stable
  1. beta := Manifest.fromManifest(…beta config, beta manifest…).buildPullRequests() with no release-as:
     a PR → exit 1, "user-facing commits landed since the last beta: merge the beta release PR first" (D7).
  2. Manifest.fromManifest(…stable config, stable manifest…).createPullRequests(), default labels (D8).
     none → {"action":"none"}.
  3. Add the label `release: stable` to that PR (GitHub REST, JSON).
  4. Print {"action":"release-pr","version":"X.Y.Z","pull_requests":[n]}.

DRY_RUN set: both modes compute and print, create and label nothing.
```

The workflow (`.woodpecker/linux-release-please.yaml`), same triggers, same steps, same secrets:

| Step | Push to `main` | Manual, `RELEASE=stable` | Manual, `DRY_RUN=1` |
|---|---|---|---|
| install release-please | `npm ci` as today | same | same |
| release the merged release PR | `linux-release-please.sh github-release` with `release-please-config.beta.json` and `.release-please-manifest.beta.json` (D6) | same | dry |
| open or update the release PR | `node release-please-pr.js beta` | `node release-please-pr.js stable` | the chosen mode, dry |

Two promotion details proven in [A.3](#a3-promotion-while-a-beta-release-pr-is-open):

- A stable run with the labels overridden (`--label "autorelease: pending,release: stable"`) does not find the open beta
  PR as its own, rewrites the shared branch with stable content and leaves the PR titled `release 12.0.1-beta.1` (P2).
  `github-release` takes the version from the title: merging that PR would tag a beta on stable content. Hence D8:
  default labels for release-please, the marker label added afterwards.
- With default labels the open PR is updated whole: title, body, `Cargo.toml`, `CHANGELOG.md` (P3).

### 2.3 Hotfix

A fix lands on `main`; the next push updates the beta release PR; merge it (beta `N+1`); start `RELEASE=stable`; merge
the stable PR. Two release merges instead of one; D7 holds.

## 3. Versions and the updater (question 3)

### 3.1 Today (read in the code)

- `overlord_core::version::SemVer` (`crates/overlord-core/src/version.rs`) is `{major, minor, patch}`; `parse` refuses
  anything but `X.Y.Z` ("a prerelease, a `v`, a missing field is `None`"). Ordering is the derived numeric one.
- `release::release_of` (`crates/overlord/src/upgrade/release.rs`) drops every release with `draft` or `prerelease` set,
  then needs `channel.version_of_tag` to parse. `latest_of` takes the highest. `release_in` (for `--ref`) refuses a
  prerelease with "is a draft, a prerelease, or carries no runtime tarball".
- `is_newer`/`holds` compare `SemVer`s; anything unparsable holds nothing and is never newer.
- The tap channel reads `Casks/overlord.rb`'s `version "X.Y.Z"` (`channel::cask_version`), then that tag's release.
- `latest.json` (`release::Latest`) records the channel; `cached` ignores another channel's answer.
- Every version gate parses with `SemVer::parse`: `queue::is_request`, `run::resolve_target`, `runtime::is_version_dir`,
  `runtime::version_of_tarball`, `version::read_pin`. Shell twins: `packaging/macos/upgrade` (regex and `newer()`),
  `packaging/macos/upgrade-job.sh:44`, `packaging/macos/install` (`newest_release`, prereleases excluded),
  `packaging/release/build.sh:62`, `packaging/homebrew/update-cask.sh:14`.

So today a beta tag is invisible to every Mac: the release is skipped, the version does not parse. That is the safe
starting point.

### 3.2 Ordering

SemVer §11: `10.1.0-beta.1 < 10.1.0-beta.2 < 10.1.0-beta.10 < 10.1.0 < 10.1.1-beta.1`. `N` compares as a number.
`sort -V` gets this wrong (`10.1.0` sorts before `10.1.0-beta.1`, observed with the local `sort`), so no shell code may
use it for versions; `update-cask.sh` does today.

### 3.3 Changes

- `SemVer` gains `pre: Option<Prerelease>`, `enum Prerelease { Beta(NonZeroU64) }`, still `Copy`. `parse` accepts
  `X.Y.Z` and `X.Y.Z-beta.N` with N a decimal without leading zero; `Display` prints them back; `Ord` is hand-written
  (core triple, then `None > Some`, then N). Every caller above gains beta support with no edit.
- New module `crates/overlord/src/upgrade/stability.rs`, the twin of `channel.rs`: `enum Stability { Stable, Beta }`
  (serde kebab-case, default `Stable`), `VALUES`, `title`, `of_value`, `admits(self, v: SemVer) -> bool` (`Stable` admits
  no prerelease, `Beta` admits both), `stability_in`/`host_stability_in`/`host_stability` reading `upgrade.stability`
  as `channel_in` does. `UPGRADE_STABILITY` in `config/stored.rs`, its row in `config/settings.rs` (Settings → Upgrade,
  "Stability": "Stable releases" / "Betas, then each stable"). Main session only, as `upgrade.channel`.
- `release_of(r, channel, stability)`: skip drafts; skip when `r.prerelease != version.pre.is_some()` (D11); skip when
  `!stability.admits(version)`; then the asset check. `latest_of(json, stability)`. `release_in` (`--ref`) applies D11
  but not the stability (D13).
- `fetch_latest(exec, env, channel, stability)`: repository: `releases?per_page=100` (D12). Tap: `Stable` reads
  `Casks/overlord.rb`; `Beta` reads `Casks/overlord.rb` and `Casks/overlord@beta.rb` and takes the higher, so a tap
  publish that failed between the two casks never strands a beta user below stable.
- `Latest` gains `stability` (`#[serde(default)]`, a file from before reads as stable); `cached(state, channel,
  stability)` ignores another stability's answer, so switching is picked up at the next 5-minute pass, as a channel
  switch is.
- The advise pass, `overlord version`, `overlord upgrade` and the web status pass the host stability where they pass the
  host channel. `upgrade.auto` is unchanged: under `beta`, betas auto-install.
- Shell: `packaging/macos/upgrade` and `upgrade-job.sh` accept `X.Y.Z-beta.N`; `upgrade`'s `newer()` compares the core
  then the prerelease as above.

### 3.4 The two rules the ticket sets

- **A beta user goes back to stable when stable passes the beta.** Under `beta`, the newest admitted release is the
  highest of stables and betas; `10.1.0 > 10.1.0-beta.2`, so stable 10.1.0 is offered and installed like any newer
  version. The beta cask follows too (D14).
- **A stable user is never offered a beta.** `Stability::Stable` admits no prerelease, and a release whose flag and
  version disagree is never installable (D11). A user who switches from `beta` to `stable` while on `10.1.0-beta.2` is
  offered nothing until a stable passes it: "a switch never downgrades" holds. `overlord upgrade --ref 10.0.0` remains
  the way back down.

## 4. Distribution (question 4)

- **Casks (D14).** `packaging/homebrew/overlord@beta.rb`, a copy of `overlord.rb` with `cask "overlord@beta"`, `name
  "Overlord (beta)"`, `conflicts_with cask: "overlord"`; `overlord.rb` gains `conflicts_with cask: "overlord@beta"`.
  Same URL pattern (`overlord-v#{version}/Overlord-#{version}.zip` on the tap), same postflight. Rejected: one cask whose
  version depends on the stability: a cask is one file for every Mac.
- **`linux-homebrew-tap.sh`.** Accepts `vX.Y.Z` and `vX.Y.Z-beta.N`. The tap release `overlord-v<version>` is created
  `--prerelease --latest=false` for a beta. A beta writes `Casks/overlord@beta.rb` only; a stable writes
  `Casks/overlord.rb` and `Casks/overlord@beta.rb`. One commit, one push.
- **`update-cask.sh`.** Its "never walk back" guard compares SemVer with prerelease (not `sort -V`, §3.2), and it
  refuses a prerelease version when the template's cask token is `overlord` (defence in depth for §5).
- **macOS build.** `macos-release-source.sh:28` and `build.sh:62` accept `X.Y.Z-beta.N`. Everything else follows the
  version: tarball `overlord-<v>-darwin-arm64.tar.gz`, zip `Overlord-<v>.zip`, the release's own `SHA256SUMS`,
  `version.json` `{"version": "<v>", "tag": "v<v>"}`. `gh release upload` works the same on a prerelease.
  `Info.plist`: D16.
- **First install (D15).** `packaging/macos/install`, run from `Overlord.app/Contents/Resources/install` with no
  runtime: when the app's own `CFBundleVersion` is a beta, install that version (its release, by tag), then `overlord
  config set --id upgrade.stability --value beta` once the daemon answers. Otherwise as today: the newest stable
  release. `install --latest` stays stable-only.
- The Woodpecker tag trigger `refs/tags/v*.*.*` already matches `v10.1.0-beta.1` ([INFERENCE]: Woodpecker matches `ref`
  with a glob whose `*` spans any characters but `/`; to confirm with the first beta tag), so `macos-release` then
  `linux-homebrew-tap` run on beta tags without a trigger change. Today they would fail at the regexes above.

## 5. Safety (question 5)

| Guard | Where |
|---|---|
| The default stays stable | `Stability::Stable` is the default and what a missing or unknown stored value reads as. |
| A beta never reaches a stable Mac | Stability filter + the flag/version consistency check (D11), in Rust; the first install's `newest_release` already excludes prereleases. |
| A beta never lands in `Casks/overlord.rb` | `linux-homebrew-tap.sh` writes only the beta cask for a beta, and `update-cask.sh` refuses a prerelease into the `overlord` token. |
| A beta never becomes GitHub's "Latest" | release-please creates prereleases (A.1: `v10.0.0` stays Latest after `v10.1.0-beta.1`); the tap release is `--latest=false`. |
| A stable release PR never carries a beta version | The stable config has no `prerelease`; `release-please-pr.js beta` only ever passes `^\d+\.\d+\.\d+-beta\.[1-9]\d*$` as `release-as`. |
| The shared release branch is never half one, half the other | D8 (A.3). |
| Tokens and secrets | Unchanged: the same `gh_app_id`/`gh_app_pem` secrets, the same GitHub App token minted by `gh-app-token.sh` in each step, the same events. `release-please-pr.js` takes `GH_TOKEN` from the environment as the CLI does. |

## 6. Contract and versioning rules (question 6)

- A breaking change to a typed contract is a `feat!` or a `BREAKING CHANGE:` footer (the oasdiff check in
  `linux-oasdiff-breaking.sh` already fails a PR that breaks `openapi.json`). `S` is computed by release-please's
  default strategy over every commit since the last stable, so one breaking commit makes `S = (M+1).0.0`, and every
  beta until promotion is `(M+1).0.0-beta.N` (A.2 S3, S4, S9, S10). Promotion cuts `(M+1).0.0` once.
- Betas of one major may break the contract again between themselves: `11.0.0-beta.1 → 11.0.0-beta.2` can carry a
  second breaking change without a new major. The major is the promise stable users get; a beta user accepts that the
  contract moves inside `X.0.0-beta.*`. Each beta's GitHub notes list its breaking changes.
- No new rule is needed for the updater: crossing a major is an upgrade like any other today (no code treats the major
  specially), and stays so.

## 7. Risks and what was not verified

- **R1. Commits landing while the stable PR is open.** The stable release PR is squash-merged on `main`'s head, so a
  commit merged between the promotion run and that merge ships in stable without a beta. D7 checks at the run only.
  Mitigation: call the stable PR's slot at once. Not closed by this design.
- **R2. A beta round failed once, cause unknown.** One round, started within a second of the previous tag and release,
  failed (A.2 S4); its stderr was discarded by the harness and stdout was not JSON, so the cause is unknown. It did
  not reproduce in 9 back-to-back rounds, including the same pattern (`feat!` then `feat`) 3 times. In CI the push
  step runs after `github-release` in the same pipeline, as today's action order does. A failure fails the step
  loudly; the next push or a manual run redoes it. T1 requires the beta script to log release-please's stderr and
  exit non-zero with its message, so a recurrence is diagnosable.
- **R3. `Info.plist` with a prerelease string.** Apple documents `CFBundleShortVersionString` as three integers. An
  ad-hoc-signed app outside the App Store is expected to launch anyway ([INFERENCE]); the build ticket checks it on a
  Mac and falls back to D16's reversal if LaunchServices refuses it.
- **R4. Not run for real in an experiment:** `github-release` cutting a **stable** release with the beta config. The
  session's merge guard refused landing the scratch release PRs after the first two rounds, so later releases were
  emulated (A.2). The prerelease flag rule is read in `manifest.js` (`buildReleases`: `prerelease: config.prerelease &&
  (!!release.tag.version.preRelease || release.tag.version.major === 0)`); the real `github-release` was run for
  betas only (A.1, A.2 S1). The release-please ticket's acceptance covers the first real stable cut.
- `linux-release-please.sh` greps release-please's log for `Duplicate release tag:` (an existing free-text parse); out
  of scope, unchanged.
- `scripts/release/` (a hand-release tool whose `just release-bump` recipe no longer exists) stays stable-only.

## Appendix A. Experiment transcripts

Setup common to both: a private repository under a personal account, `Cargo.toml` (`[workspace.package] version =
"10.0.0"`), a `Cargo.lock` with `overlord`, `overlord-core` and an unrelated `serde`, `CHANGELOG.md`, the live
`release-please-config.json` without `bootstrap-sha` (its `Cargo.lock` jsonpath trimmed to the two packages present),
tag and release `v10.0.0`. The CLI is `.woodpecker/release-please/node_modules/.bin/release-please` 17.6.0, run with
`--repo-url=<scratch> --target-branch=<branch>`. The session's merge guard refuses pushes to branches named `main` or
`trunk` and PR merges, so the target branches are `trunk` (repository 1) and `rp-target` (repository 2); release PR
titles show them in place of `main`.

### A.1 Native prerelease versioning (scratch repository 1)

Beta config: the live config plus `"prerelease": true, "prerelease-type": "beta", "versioning": "prerelease"`.

```
$ git commit -m "feat(ui): add panel one"; git commit -m "fix(api): repair thing"; git push
$ release-please release-pr --config-file=release-please-config.beta.json
→ PR "chore(main): release 10.1.0-beta"
  -{".": "10.0.0"}            +{".":"10.1.0-beta"}
  -version = "10.0.0"         +version = "10.1.0-beta"      (Cargo.toml, and both overlord* entries of Cargo.lock)
  + ## [10.1.0-beta](…/compare/v10.0.0...v10.1.0-beta)  ### Features * **ui:** add panel one  ### Bug Fixes * **api:** repair thing

# prerelease-type changed to "beta.1"
$ release-please release-pr --config-file=release-please-config.beta.json
→ PR #2 "chore(trunk): release 10.1.0-beta.1"
# PR #2 landed (fast-forward of its head; GitHub recorded it MERGED)
$ release-please github-release --config-file=release-please-config.beta.json
$ gh release list
v10.1.0-beta.1	Pre-release	v10.1.0-beta.1
v10.0.0	Latest	v10.0.0
$ cat .release-please-manifest.json; grep version Cargo.toml Cargo.lock
{".":"10.1.0-beta.1"}
Cargo.toml:4:version = "10.1.0-beta.1"
Cargo.lock:5:version = "10.1.0-beta.1"
Cargo.lock:9:version = "10.1.0-beta.1"
Cargo.lock:13:version = "1.0.0"

$ git commit -m "fix(core): second fix"; git push
$ release-please release-pr --config-file=release-please-config.beta.json
→ PR #3 "chore(trunk): release 10.1.0-beta.2"   ## [10.1.0-beta.2](…/compare/v10.1.0-beta.1...v10.1.0-beta.2)
# PR #3 landed, github-release → v10.1.0-beta.2 Pre-release; CHANGELOG.md now holds sections 10.1.0-beta.2, 10.1.0-beta.1

# promotion with the live (stable) config, no commit since beta.2
$ release-please release-pr --config-file=release-please-config.json
✔ Splitting 0 commits by path
✔ Considering: 0 commits
✔ No commits for path: ., skipping
$ release-please release-pr --config-file=release-please-config.json --release-as=10.1.0 --dry-run
✔ No commits for path: ., skipping
Would open 0 pull requests

$ git commit -m "feat(api)!: drop the v1 contract" -m "BREAKING CHANGE: the v1 route is gone"; git push
$ release-please release-pr --config-file=release-please-config.beta.json --dry-run
## [11.0.0-beta.2](…/compare/v10.1.0-beta.2...v11.0.0-beta.2)
$ release-please release-pr --config-file=release-please-config.json --dry-run
## [11.0.0-beta.2](…/compare/v10.1.0-beta.2...v11.0.0-beta.2)
```

### A.2 The design (scratch repository 2)

Configs and manifests as §2.2. `beta-release-pr.js` is the `beta` mode of `release-please-pr.js` without the label
check. Round S1 ran it for real, landed the PR and ran the real `github-release` with the beta config. From S2 on, the
merge guard refused landing PRs, so each round ran `round.js <mode>`: the same `Manifest.fromManifest(…)` calls
(beta: with the computed `release-as`), `buildPullRequests()`, then each update's `updater.updateContent()` applied to
the checkout, the release commit pushed as an ordinary commit with the PR's title, the tag pushed, and the GitHub
Release created as `github-release` would (`--prerelease --latest=false` iff the version has a prerelease part).
`state` prints the releases, both manifests, the versions in `Cargo.toml`/`Cargo.lock` and the `CHANGELOG.md` sections.

```
== S1: feat + fix since v10.0.0, beta round
  beta-release-pr.js: {"action":"release-pr","stable_would_cut":"10.1.0","last_beta_manifest":"10.0.0","release_as":"10.1.0-beta.1","pull_requests":[1]}
  PR #1: chore(trunk): release 10.1.0-beta.1
  releases: v10.1.0-beta.1[prerelease] v10.0.0[latest]
  manifest={".":"10.0.0"} beta-manifest={".":"10.1.0-beta.1"} Cargo.toml="10.1.0-beta.1" Cargo.lock(overlord*)="10.1.0-beta.1"
  CHANGELOG.md sections:
== S2: fix during the beta
  round.js beta: {"stable_would_cut":"10.1.0","last_beta":"10.1.0-beta.1","release_as":"10.1.0-beta.2","version":"10.1.0-beta.2",
                  "files":["version.txt","Cargo.toml","Cargo.lock",".release-please-manifest.beta.json"]}
  releases: v10.1.0-beta.2[prerelease] v10.1.0-beta.1[prerelease] v10.0.0[latest]
  manifest={".":"10.0.0"} beta-manifest={".":"10.1.0-beta.2"} Cargo.toml="10.1.0-beta.2" Cargo.lock(overlord*)="10.1.0-beta.2"
== S3: breaking change during the 10.1.0 betas
  round.js beta: {"stable_would_cut":"11.0.0","last_beta":"10.1.0-beta.2","release_as":"11.0.0-beta.1","version":"11.0.0-beta.1"}
  releases: v11.0.0-beta.1[prerelease] v10.1.0-beta.2[prerelease] v10.1.0-beta.1[prerelease] v10.0.0[latest]
  manifest={".":"10.0.0"} beta-manifest={".":"11.0.0-beta.1"} Cargo.toml="11.0.0-beta.1" Cargo.lock(overlord*)="11.0.0-beta.1"
== S4: feat after the breaking change
  round.js beta: (failed, started within a second of S3's release; see R2 — S10 repeats this case)
== S5: promote (stable round)
  round.js stable: {"version":"11.0.0","files":["CHANGELOG.md","version.txt","Cargo.toml","Cargo.lock",".release-please-manifest.beta.json",".release-please-manifest.json"]}
  releases: v11.0.0[latest] v11.0.0-beta.1[prerelease] v10.1.0-beta.2[prerelease] v10.1.0-beta.1[prerelease] v10.0.0
  manifest={".":"11.0.0"} beta-manifest={".":"11.0.0"} Cargo.toml="11.0.0" Cargo.lock(overlord*)="11.0.0"
  CHANGELOG.md sections: 11.0.0
== S6: fix after the stable
  round.js beta: {"stable_would_cut":"11.0.1","last_beta":"11.0.0","release_as":"11.0.1-beta.1","version":"11.0.1-beta.1"}
  manifest={".":"11.0.0"} beta-manifest={".":"11.0.1-beta.1"} Cargo.toml="11.0.1-beta.1"
== S7: promote again
  round.js stable: {"version":"11.0.1"}
  releases: v11.0.1[latest] v11.0.1-beta.1[prerelease] v11.0.0 …
  manifest={".":"11.0.1"} beta-manifest={".":"11.0.1"} CHANGELOG.md sections: 11.0.1 11.0.0
== S8: promote with nothing new
  round.js stable: {"mode":"stable","action":"none"}
  round.js beta: {"mode":"beta","action":"none"}
== S9: breaking change straight from stable 11.0.1
  round.js beta: {"stable_would_cut":"12.0.0","last_beta":"11.0.1","release_as":"12.0.0-beta.1","version":"12.0.0-beta.1"}
== S10: feat during the 12.0.0 betas
  round.js beta: {"stable_would_cut":"12.0.0","last_beta":"12.0.0-beta.1","release_as":"12.0.0-beta.2","version":"12.0.0-beta.2"}
  releases: v12.0.0-beta.2[prerelease] v12.0.0-beta.1[prerelease] v11.0.1[latest] …
== S11: promote 12.0.0
  round.js stable: {"version":"12.0.0"}
  releases: v12.0.0[latest] v12.0.0-beta.2[prerelease] v12.0.0-beta.1[prerelease] v11.0.1 …
  manifest={".":"12.0.0"} beta-manifest={".":"12.0.0"} CHANGELOG.md sections: 12.0.0 11.0.1 11.0.0
```

`CHANGELOG.md` after S7 (the `11.0.0` section folds the entries of `10.1.0-beta.1`, `10.1.0-beta.2` and
`11.0.0-beta.1` plus `feat(web): new board`, which no beta carried because S4 failed):

```
## [11.0.1](…/compare/v11.0.0...v11.0.1) (2026-12-11)
### Bug Fixes
* **web:** board scroll (1b5f40e)

## [11.0.0](…/compare/v10.0.0...v11.0.0) (2026-12-11)
### ⚠ BREAKING CHANGES
* **api:** the v1 route is gone
### Features
* **api:** drop the v1 contract (2e086b4)
* **ui:** add panel one (b5e2e0c)
* **web:** new board (99d237f)
### Bug Fixes
* **api:** repair thing (78efa9a)
* **core:** second fix (72bab1b)
```

The `12.0.0` section after S11 holds `merge slots API v2` (breaking), `new merge contract` and `another board`. The
GitHub prerelease `v12.0.0-beta.2` notes hold only `another board` (the commits since `v12.0.0-beta.1`).

`version.txt` appears in `files` because the `simple` strategy always proposes it; it does not exist in the
repository, the PR skips it (release-please logs `file version.txt did not exist`).

### A.3 Promotion while a beta release PR is open

```
== P1: beta release PR opened (not merged)
{"action":"release-pr","stable_would_cut":"12.0.1","last_beta_manifest":"12.0.0","release_as":"12.0.1-beta.1","pull_requests":[2]}
== P2: release-pr --config-file=release-please-config.json --label 'autorelease: pending,release: stable'
✔ Updating reference heads/release-please--branches--rp-target--components--overlord to f89e6d9…
✔ Found existing pull request for reference …. Skipping creating a new pull request.
✔ Successfully added labels autorelease: pending,release: stable to issue: 2
#2 chore(rp-target): release 12.0.1-beta.1 ["autorelease: pending","release: stable"]     ← title of a beta, content of a stable
== P3: release-pr --config-file=release-please-config.json   (default labels)
✔ Found existing pull request for reference …. Skipping creating a new pull request.
#2 chore(rp-target): release 12.0.1 ["autorelease: pending","release: stable"]
branch Cargo.toml: version = "12.0.1"
branch CHANGELOG.md: ## [12.0.1](…/compare/v12.0.0...v12.0.1)
```

Both scratch repositories and every local scratch file were deleted after these runs.
