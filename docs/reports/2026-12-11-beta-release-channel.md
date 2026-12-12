# Beta release channel: summary for approval

The full spec, with the experiment transcripts, is [docs/design/beta-release-channel/README.md](../design/beta-release-channel/README.md);
the plan is [docs/plans/2026-12-11-beta-release-channel.md](../plans/2026-12-11-beta-release-channel.md). Nothing is
implemented; your approval of the spec starts the plan.

## What you would get

- **Every merged release PR becomes a beta** (`vX.Y.Z-beta.N`, a GitHub prerelease), installed only on Macs set to
  `upgrade.stability = beta` (a new setting, Settings → Upgrade) or installed from the new `overlord@beta` cask.
- **Stable releases are promoted by hand**: a manual Woodpecker run `RELEASE=stable` opens the stable release PR;
  merging it ships `vX.Y.Z` to everyone. It refuses while a commit has landed since the last beta, so stable is always
  code a beta ran.
- **Sessions do not change**: one branch (`main`), the same merge slots, reviews and auto-merge.
- **Beta Macs return to stable** as soon as a stable passes their beta; **stable Macs never see a beta**.
- **`CHANGELOG.md` lists stable releases only**, each folding everything since the previous stable; beta notes are on
  their GitHub prerelease pages.
- **Your versioning rule holds**: a breaking change makes every following beta `X.0.0-beta.N` and the promotion `X.0.0`,
  once.

## What the experiments showed

release-please's own prerelease mode does not fit (an unnumbered first beta, `11.0.0-beta.2` after a breaking change,
nothing to promote without a new commit, betas duplicated in the changelog). The design keeps release-please but
computes the beta version itself, with a second manifest. In a scratch repository, 11 rounds of betas and promotions
produced the right versions, `Cargo.toml`/`Cargo.lock` bumps, prerelease flags and a folded changelog; one round
failed with its error not captured, so its cause is unknown, and 9 reruns (the same pattern 3 times) all passed. The
beta script must log release-please's errors.

## What you decide

- Approve or amend the spec. Its decisions table (D1–D18) says how to reverse each one.
- Who triggers promotions (proposed: you, or the main session on your word) and how often.

## Open risks

- A commit merged while the stable release PR is open ships in stable without a beta (call that slot at once).
- A prerelease string in the app's `Info.plist` is to be checked on a Mac with the first beta build.
- The first real stable cut with the new release step is the proof of that step (the scratch runs emulated it).
