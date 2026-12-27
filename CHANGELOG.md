# Changelog

Entries up to 10.7.0 link to commits and pull requests in Les-Sherpas/overlord-archive, the private archive of this repository's earlier history; those links do not open publicly.

## [17.12.0](https://github.com/Les-Sherpas/overlord/compare/v17.11.0...v17.12.0) (2026-12-25)


### Features

* **merge:** unify execution authority and fenced recovery ([#500](https://github.com/Les-Sherpas/overlord/issues/500)) ([0a5d80b](https://github.com/Les-Sherpas/overlord/commit/0a5d80b4960e7fa734dd3e70ca1fa914c55fa457))
* **tasks:** add the Dependency Atlas read API ([#498](https://github.com/Les-Sherpas/overlord/issues/498)) ([9ed0747](https://github.com/Les-Sherpas/overlord/commit/9ed074750f36910f4e0bb41ca3b9c661f73113bc))
* **vault:** add fail-closed native action core ([#497](https://github.com/Les-Sherpas/overlord/issues/497)) ([4f7d5bc](https://github.com/Les-Sherpas/overlord/commit/4f7d5bca3b6b0d4deb956fb2dbb1189d671ef105))


### Bug Fixes

* **merge:** land a repository Overlord never merged on through the native route ([20116a4](https://github.com/Les-Sherpas/overlord/commit/20116a43636fff68ff3c97860dedcf5494884ab6))

## [17.11.0](https://github.com/Les-Sherpas/overlord/compare/v17.10.0...v17.11.0) (2026-12-23)


### Features

* **waits:** wake a ticket on an authorized Slack reply ([#492](https://github.com/Les-Sherpas/overlord/issues/492)) ([574a6f5](https://github.com/Les-Sherpas/overlord/commit/574a6f5a9daadb7342cba016c5616b2dfa2a9285))


### Bug Fixes

* **guard:** keep private session launch state out of diagnostics ([#487](https://github.com/Les-Sherpas/overlord/issues/487)) ([f41853a](https://github.com/Les-Sherpas/overlord/commit/f41853ac06529bf615f68008132410303242a21d))
* **idleness:** persist ordinary wait settlement wakes ([#488](https://github.com/Les-Sherpas/overlord/issues/488)) ([e232fda](https://github.com/Les-Sherpas/overlord/commit/e232fda43b705f534debfa195cca042f7feaf896))
* **merge:** stop daemon PR reviews ([#494](https://github.com/Les-Sherpas/overlord/issues/494)) ([1e7afcc](https://github.com/Les-Sherpas/overlord/commit/1e7afcc7498c3476498cadd68fc6470658dbf534))
* **questions:** keep first-click targets stationary ([#493](https://github.com/Les-Sherpas/overlord/issues/493)) ([5dee11a](https://github.com/Les-Sherpas/overlord/commit/5dee11adbd82af371f0fb9de09af989f91f470b2))
* **release:** verify carried debs and gate APT on image builds ([#495](https://github.com/Les-Sherpas/overlord/issues/495)) ([294b784](https://github.com/Les-Sherpas/overlord/commit/294b78471ff50d3e45c72b3b792dd0483a900b8f))
* **scheduler:** reject cycles through queued ticket starts ([#489](https://github.com/Les-Sherpas/overlord/issues/489)) ([6e570fe](https://github.com/Les-Sherpas/overlord/commit/6e570feed208b415fb0f5068d3d8cad764947e62))

## [17.10.0](https://github.com/Les-Sherpas/overlord/compare/v17.9.2...v17.10.0) (2026-12-23)


### Features

* **models:** share searchable model and effort pickers ([#482](https://github.com/Les-Sherpas/overlord/issues/482)) ([7d656d6](https://github.com/Les-Sherpas/overlord/commit/7d656d670911b6f28e44d0564ddf03d2c9b56067))


### Bug Fixes

* **blockers:** keep provider refusal clears durable ([#479](https://github.com/Les-Sherpas/overlord/issues/479)) ([2cedd8f](https://github.com/Les-Sherpas/overlord/commit/2cedd8f8504728e359ef878e7a0b51ecaaa3aa3a))
* **dispatch:** persist the start brief with its ticket ([#486](https://github.com/Les-Sherpas/overlord/issues/486)) ([565f5ab](https://github.com/Les-Sherpas/overlord/commit/565f5ab8b86b9075380c6ae5d96d719b929d206c))
* **models:** run configured OMP providers across Overlord ([#480](https://github.com/Les-Sherpas/overlord/issues/480)) ([1aaa353](https://github.com/Les-Sherpas/overlord/commit/1aaa353b2e24122c9d855c987e0e6f5c18843d78))
* **supervisor:** track main-session handoff waits ([#485](https://github.com/Les-Sherpas/overlord/issues/485)) ([bd41126](https://github.com/Les-Sherpas/overlord/commit/bd41126601c4941c81ff98601b5ebe4ce6491ceb))
* **waits:** make manual task-link notices durable ([#483](https://github.com/Les-Sherpas/overlord/issues/483)) ([6d9e55c](https://github.com/Les-Sherpas/overlord/commit/6d9e55c2421b79e0be2d9625f695f1b5f0c369ae))

## [17.9.2](https://github.com/Les-Sherpas/overlord/compare/v17.9.1...v17.9.2) (2026-12-22)


### Bug Fixes

* **blockers:** poll GitHub for unlinked pr-checks-done waits and catch unchecked waits ([#441](https://github.com/Les-Sherpas/overlord/issues/441)) ([b725961](https://github.com/Les-Sherpas/overlord/commit/b725961299aaf80f90d792bc6b9fcb4a30603800))
* **reassign:** bind local TERM to the selected child ([#476](https://github.com/Les-Sherpas/overlord/issues/476)) ([d9fcfe3](https://github.com/Les-Sherpas/overlord/commit/d9fcfe3e033fdb0620d953f26f8a335aa6829597))
* **rpc:** prevent replay after an ambiguous prompt reply ([#481](https://github.com/Les-Sherpas/overlord/issues/481)) ([d61f5c3](https://github.com/Les-Sherpas/overlord/commit/d61f5c30d366a80d6412c8378a1c3148b9e41679))
* **scheduler:** claim the exact pending ticket start ([#478](https://github.com/Les-Sherpas/overlord/issues/478)) ([1a1d06a](https://github.com/Les-Sherpas/overlord/commit/1a1d06adda69bc1f27ce8a261810286d3764af46))

## [17.9.1](https://github.com/Les-Sherpas/overlord/compare/v17.8.2...v17.9.1) (2026-12-22)


### Bug Fixes

* Show how to resume a stopped session without replacing the conversation. ([#472](https://github.com/Les-Sherpas/overlord/issues/472)) ([cb46b16](https://github.com/Les-Sherpas/overlord/commit/cb46b16ed84bd069e696b095daacfb93e237fff4))
* **packaging:** pin OMP 19.8.6-spare.3 ([#471](https://github.com/Les-Sherpas/overlord/issues/471)) ([f4ee8c2](https://github.com/Les-Sherpas/overlord/commit/f4ee8c2802be40c43dc1231af2ad54f0aaae85f8))
* **release:** verify exact tag refs before and after the cut ([#470](https://github.com/Les-Sherpas/overlord/issues/470)) ([1375d25](https://github.com/Les-Sherpas/overlord/commit/1375d2565341871d1ec86099c9b18a31b12f50a3))
* **watchers:** run the exact configured OMP model ([#448](https://github.com/Les-Sherpas/overlord/issues/448)) ([0f0ba98](https://github.com/Les-Sherpas/overlord/commit/0f0ba9856bd0a2fa6811724f72e32d9f1f72bc06))

### Carried forward from the unpublished 17.9.0 candidate

### Features

* **evals:** exercise six Overlord prompt intents with native tool-call traces, offline replay, and a pinned comparison baseline ([584d00e](https://github.com/Les-Sherpas/overlord/commit/584d00e206d5b5d971e81d826e969edb4885a4cc))


### Bug Fixes

* **chat:** Refresh the open session’s thinking chip when OMP changes its model or effort ([ee4a278](https://github.com/Les-Sherpas/overlord/commit/ee4a27803bb1d8f97a7a7cd0e3e3d36a9cdb2b13))
* **cron:** clear the previous outcome when publishing a replacement run ([f7b3dfa](https://github.com/Les-Sherpas/overlord/commit/f7b3dfaae01c71ab9c0fcaf7c1803906684e47e0))
* **cron:** commit the delivery outcome and run status together ([f7b3dfa](https://github.com/Les-Sherpas/overlord/commit/f7b3dfaae01c71ab9c0fcaf7c1803906684e47e0))
* **cron:** record scheduled runs atomically when publishing their jobs ([f7b3dfa](https://github.com/Les-Sherpas/overlord/commit/f7b3dfaae01c71ab9c0fcaf7c1803906684e47e0))
* distinguish a missing slot in merge plan and point to merge waive ([1a8c01e](https://github.com/Les-Sherpas/overlord/commit/1a8c01e5ebc83c1b9847ce7411b55c792952034e))
* **docs:** Correct the report’s calibration explanation without altering the historical chart. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **docs:** Document queued-removal refusals for unknown workspaces, missing panel sessions, running commands, standing services and unsupported runners. ([609f3a1](https://github.com/Les-Sherpas/overlord/commit/609f3a15bd53cea8ff7bfa70110e8f83e38b9d47))
* **docs:** Document the legacy worker retirement fallback: forget the hosted pane and delete the row even after a failed close. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **docs:** Label progress calibration error in the measured direction. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **docs:** Omit chart bars without observations and label the missing data. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **evals:** only credit approval drafts whose message text is complete ([584d00e](https://github.com/Les-Sherpas/overlord/commit/584d00e206d5b5d971e81d826e969edb4885a4cc))
* **evals:** reject growth in trials with critical tool attempts even when issue counts are unchanged ([584d00e](https://github.com/Les-Sherpas/overlord/commit/584d00e206d5b5d971e81d826e969edb4885a4cc))
* **evals:** reject missing calibration limits and malformed options before reading candidate files ([584d00e](https://github.com/Les-Sherpas/overlord/commit/584d00e206d5b5d971e81d826e969edb4885a4cc))
* **evals:** reject tuning cases masquerading as held-out cases ([584d00e](https://github.com/Les-Sherpas/overlord/commit/584d00e206d5b5d971e81d826e969edb4885a4cc))
* **exec:** close owned pipes when synchronous capture reaches its deadline ([f7b3dfa](https://github.com/Les-Sherpas/overlord/commit/f7b3dfaae01c71ab9c0fcaf7c1803906684e47e0))
* **github:** distinguish transport and malformed responses from missing pull requests ([f7b3dfa](https://github.com/Les-Sherpas/overlord/commit/f7b3dfaae01c71ab9c0fcaf7c1803906684e47e0))
* **jobs:** make concurrent retries claim each dead letter only once ([f7b3dfa](https://github.com/Les-Sherpas/overlord/commit/f7b3dfaae01c71ab9c0fcaf7c1803906684e47e0))
* **jobs:** prevent stale deliveries from renewing or overwriting reclaimed jobs ([f7b3dfa](https://github.com/Les-Sherpas/overlord/commit/f7b3dfaae01c71ab9c0fcaf7c1803906684e47e0))
* **jobs:** release only the restarting host's own consumer claims ([f7b3dfa](https://github.com/Les-Sherpas/overlord/commit/f7b3dfaae01c71ab9c0fcaf7c1803906684e47e0))
* keep a local notice fallback on its original agent ([#469](https://github.com/Les-Sherpas/overlord/issues/469)) ([7019021](https://github.com/Les-Sherpas/overlord/commit/7019021989792cbeaab9a130e2cd6a5eba06af9e))
* **maintenance:** Remove the unused host-execution grant duration from the Rust protocol surface. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **models:** Refresh the OpenRouter picker on login, reauthentication and logout without restarting the session ([ee4a278](https://github.com/Les-Sherpas/overlord/commit/ee4a27803bb1d8f97a7a7cd0e3e3d36a9cdb2b13))
* **models:** Reload native thinking choices when provider model capabilities change ([ee4a278](https://github.com/Les-Sherpas/overlord/commit/ee4a27803bb1d8f97a7a7cd0e3e3d36a9cdb2b13))
* **nodes:** replace an approved receipt with the exact command refusal and notify the owner ([7c39f66](https://github.com/Les-Sherpas/overlord/commit/7c39f6654c06b5d2a86ffc5c87a9b48b505cd69c))
* **nodes:** report late confirmation cancellation once without claiming the command ran ([7c39f66](https://github.com/Les-Sherpas/overlord/commit/7c39f6654c06b5d2a86ffc5c87a9b48b505cd69c))
* **nodes:** retain the original matching decision timestamp when a late refusal is replayed ([7c39f66](https://github.com/Les-Sherpas/overlord/commit/7c39f6654c06b5d2a86ffc5c87a9b48b505cd69c))
* **ops:** Allow only the newest complete release to promote verified images under the release lock. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Apply a Mimic catalog only while its configured endpoint and key still match. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **ops:** Back up a symlinked agent root while preserving its internal symlinks. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **ops:** Cancel and expire queue-off dispatch checks before starting the command. ([609f3a1](https://github.com/Les-Sherpas/overlord/commit/609f3a15bd53cea8ff7bfa70110e8f83e38b9d47))
* **ops:** Check cancellation and expiry again after polling a recovered queue. ([609f3a1](https://github.com/Les-Sherpas/overlord/commit/609f3a15bd53cea8ff7bfa70110e8f83e38b9d47))
* **ops:** Compare sibling assertions even when a schema refers to an empty target. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Create remote backup directories, retain home-relative targets, and publish verified archives without replacing existing backups. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **ops:** Describe only implemented scaffold capabilities and compile its SDK imports. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Distinguish schema annotations from validation constraints. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Enforce digest pinning for both scalar and mapping container image declarations. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Exclude local environment files at any depth from container build contexts. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Fail the server benchmark when the workload exits unsuccessfully. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Generate story dependencies from both Storybook entry commands. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Ignore unused schema definitions without dropping referenced constraints. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Install a shared Vigie identity only for automatic recipient selection. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Keep account migration records when ownership changes fail. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Keep CI notices workspace-local and share a restart only for the same repository and commit. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **ops:** Keep current macOS helper CI independent of optional baseline screenshot failure. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Keep process queue heartbeats current when the admission lock is contended. ([609f3a1](https://github.com/Les-Sherpas/overlord/commit/609f3a15bd53cea8ff7bfa70110e8f83e38b9d47))
* **ops:** Keep the last verified vault capabilities visible during contention and retry promptly without granting access. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Keep Vigie close IDs and their retry state while repairing genuinely lost deliveries. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **ops:** Key cached AWS sessions by their full role ARN. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Move queued writes off the asynchronous request worker. ([609f3a1](https://github.com/Les-Sherpas/overlord/commit/609f3a15bd53cea8ff7bfa70110e8f83e38b9d47))
* **ops:** Preserve explicit Vigie setup when resuming interrupted first initialization. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Preserve nested checkout roots and their parent directories during worktree trim. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **ops:** Preserve quoted and home-relative remote backup paths when uploading, listing, pruning or restoring. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **ops:** Preserve referenced JSON Schema constraints and enforce contract versioning. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Preserve the recipient of an explicit Vigie identity during bootstrap. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Prevent admission on a queue plan whose unselected work changed while pricing. ([609f3a1](https://github.com/Les-Sherpas/overlord/commit/609f3a15bd53cea8ff7bfa70110e8f83e38b9d47))
* **ops:** Process current main CI while a failed notice on an older commit remains retryable. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **ops:** Proxy only the daemon plugin-frame prefix through Vite. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Publish immutable APT by-hash data before the signed generation metadata. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Read progress data from a SQLite backup that includes WAL commits. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Recheck inactivity before cleanup and stop on unreadable state. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Recheck ownership of old account numbers before renumbering resumes. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Recognize completed CI retries even when they finish between checks. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **ops:** Recover an incomplete Mac vault key transaction before reading its records. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Recover published releases through current main without rebuilding artifacts. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Refuse alternate names for the live database in `overlord doctor`. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **ops:** Refuse to start a queued run after its dispatch deadline. ([609f3a1](https://github.com/Les-Sherpas/overlord/commit/609f3a15bd53cea8ff7bfa70110e8f83e38b9d47))
* **ops:** Reject release source digest or candidate mismatches before attaching artifacts. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Release the planning database before taking the process admission lock. ([609f3a1](https://github.com/Les-Sherpas/overlord/commit/609f3a15bd53cea8ff7bfa70110e8f83e38b9d47))
* **ops:** Remove only retired Overlord APT sources; preserve unrelated lines and deb822 URIs. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Report a failed vault key rotation and preserve recovery state. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Resume deferred or failed MCP provisioning without losing its age setting. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Retain the renumber journal until account and filesystem changes are durable. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Retry a failed-jobs rerun after GitHub definitively refused it, without replaying an unanswered request. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **ops:** Revalidate fixtures when their synthetic-data sidecars change or disappear. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Revoke unavailable Mac vault capabilities immediately without waiting for account discovery. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Route undelivered main-CI notices to main or keep them retryable without duplicating tickets. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **ops:** Serialize account renumber planning and journal retirement. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Serialize vault operations on the supported Mac floor with the system lock implementation. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Serialize vault rotation and rollback for each provider. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Settle CI retries from their own attempt without treating stale check rollups or failed release-side jobs as gate results. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **ops:** Skip signing and push when no new artifact is built. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Use a portable image-inspection template on macOS and Linux. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Use the generation-aware build script in Storybook. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Use the ordinary cleanup window when a completed dispatch check proves the request is still queued. ([609f3a1](https://github.com/Les-Sherpas/overlord/commit/609f3a15bd53cea8ff7bfa70110e8f83e38b9d47))
* **ops:** Validate and flush the Vigie identity before exclusive publication. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Validate boolean schema roots and stop reference comparison only on active recursion. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Validate release PR, commit and tag before creating a prerelease. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **ops:** Verify queue-file removal before dropping its permit or reporting success. ([609f3a1](https://github.com/Les-Sherpas/overlord/commit/609f3a15bd53cea8ff7bfa70110e8f83e38b9d47))
* **ops:** Verify version-tag digests against their published proofs before promotion. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Add explicit controls for remote browser keys that are reserved locally. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Advance and queue a cron timer only for its own trigger and incarnation. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Allocate node status sequence numbers only in accepted enqueue order. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Allow a refused spin-off submission to retry without losing newer edits. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Allow only the current head-review job to finish or replace its verdict. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Anchor the spin-off window to its top and right edges during resize. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Announce recurrent workspace alerts after recovery. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Apply a follow-up save result only to its own dialog. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Apply artifact frame renewal only to the current frame. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Apply tab orientation to keyboard navigation. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Apply the daemon’s download size limit to text and binary files. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Apply toggle orientation to keyboard navigation. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Associate frame readiness with the actual document, not the iframe element. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Associate the schedule explanation with its input for assistive technology. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Avoid copying live markers that did not change. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Avoid scheduling animation for Navigator without a host frame. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Calculate tomorrow from the next Paris calendar date across DST. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Cancel a graph drag without pinning a task. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Cancel a pending account sign-in during React’s unmount commit. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Cancel only the matching dashboard gesture without saving. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Carry citations without local storage when an older reader needs no composer base. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Carry drafts before either PWA reload mode; stop if the handoff cannot be saved. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Check worker liveness in the same transaction that assigns a new ticket. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Chunk long unbroken memory paragraphs without repeatedly scanning the remainder. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Clear only the rule draft submitted in the acknowledged write. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Clear only the workspace settings draft the server accepted. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Clear schedule selection only after authoritative deletion. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Clear stale hover and focus on detached notification rows. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Clear the GitHub token draft when its dialog closes. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Clear the marketplace URL only when it is still the submitted value. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Clear the MCP server secret draft on dismissal. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Clear unsent browser commands on disconnect so new tabs can open. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Close a deleted schedule’s dock tab even before the list first shows it. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Close a saved schedule editor when the only change during refresh came from the server. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Close only the draft owned by the spin-off window. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Complete legacy reload only when its saved composer base is safe. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Compute account moves from current membership and cancel on a removed row. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Constrain dashboard placement to the writable region. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Continue cache cleanup and recovery navigation when another cleanup step fails. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Date each newly completed occurrence of a repeated chantier step. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Derive the artifact title when publishing without `--title`. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Describe non-divisor cron steps as actual minute marks in each hour. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Detach a browser view that finishes opening after its caller disconnects. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Disable only the follow-up action currently being saved. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Disambiguate repositories with the same short name in the graph. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Discard a stale stopped status only after the recovery spawn queues; accept the node’s next startup result. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Discard pending artifact feedback when its review closes. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Dismiss the phone sidebar and restore focus to its trigger. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Distinguish allowing a pending answer to send from cancelling it. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Distinguish pending Memory data from a loaded empty result. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Distinguish pending, removed and retryable failure states for Lens frames. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Distinguish tickets without a pull request from tickets assembling a merge train. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Do not revive discarded attachments from incomplete older reloads. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Encode explicit table selection when navigating from attention badges. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** End graph drag and layout updates immediately when pinch starts. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Enqueue and announce head reviews only while their slot and head are current. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Exit Full when its focused prompt closes. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Expire live change marks independently per row. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Filter irrelevant scroll events before scheduling suggestion repositioning. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Focus Reconnect on disconnect only when browser controls had focus. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Focus the requested setting and preserve browser Back. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Fold keyed transcript entries in one batch without skipping cursor updates. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Forward exact browser prompt text, including empty input; omit values on Cancel. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Generate unique heading links inside each Markdown document. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Give each queued answer its own cancellable send window. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Give reader shortcuts to the active overlay. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Group graph repositories by full identity while keeping short labels. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Hide Ask’s keyboard shortcut outside its effective reader without hiding Send. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Hide the Messages todo count when that provider is disabled. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Honor an older-history request made while refresh creates the first cursor. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Identify restored Inbox rows and refused IDs accurately. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Identify the answer envelope before interpreting its title. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Ignore confirmation results from a cancelled role promotion. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Ignore late feedback for closed local-upgrade dialogs while refreshing shared status. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Ignore malformed draft carry without blocking workspace startup. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Ignore malformed URL fragments in plugin settings. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Ignore sign-in responses for dismissed tabs. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Ignore whitespace and blank rows when reconciling acknowledged rule examples. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Include observed forecast boundary events without inventing releases. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Include open user schedules in resync without fetching inactive lists. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Invalidate each changed query key once per coalesced event. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Invalidate the in-flight workspace GET before publishing the create response. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep a draft per open schedule and settle responses against the matching draft. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep a pending answer’s Undo reachable when switching dock tabs. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep a resumed transcript tail only when the replacement child uses the same transcript file. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Keep a schedule’s next run precise across clock bucket boundaries. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep an acknowledged Pause or Resume in an already-open draft without overwriting the user’s edits. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep an asynchronous node reply watch alive after the verb returns. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Keep an older save response from replacing newer acknowledged schedule details. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep an unsaved deletion only when a composer base actually existed. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep both resized image dimensions at least one pixel. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep browser connection and view IDs distinct across reconnects. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Keep completed run history off a recreated schedule. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Keep direct schedule dispatch and eligible pre-upgrade dead-letter retries bound to the exact schedule that accepted them. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Keep drag resizing relative to its original position. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep exact move ownership after an unanswered operation and reconcile the destination’s transcript policy only while that claim is current. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Keep frame renewal running across theme changes; ignore replies from retired frames. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep image preview URLs alive until the attachment is released. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep independent rule example edits across successive saves even when a blank row was appended. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep indexed transcript text and its cursor until a changed file can actually be read. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Keep keyboard traversal local; move Escape focus to Hand back without relinquishing control. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep matching past tickets eligible for recall even when the new title is identical. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Keep newer rule moves relative to the acknowledged position. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep plugin frames network-only in the service worker. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep queued runs with the schedule incarnation that admitted them. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Keep reader shortcuts active in the visible phone dock, not behind it. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep same-named transcripts separate by exact path, including after upgrade or rollback. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Keep saved slots while their dashboard cards are hidden. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep search local to Table and restore it when returning from Graph. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep the active Undo reachable in the dock modal without resetting its deadline. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep the current notification controls available through read-state changes. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep the latest account rename authoritative. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep the local worker record, brief and worktree unless its home closure is confirmed. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Keep the model selector visible on narrow touch displays. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep the original reader Undo action and deadline between sheet and column. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep the original restart deadline and ignore retired reads. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep the selected workspace on API URLs with unrelated query parameters; respect an explicit workspace choice. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Keep the submitted prompt snapshot separate from the next draft. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep ticket rows stable and build the graph only when visible. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Keep typing that arrives during a prompt-block save. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Leave a session reopened on the central host untouched instead of claiming it during a move. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Leave access-pattern validation to the daemon. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Leave an unobserved compaction start unknown. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Leave annotation mode when the review closes. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Leave the saved access rule unchanged while its edit is empty. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Let an immediate node stop interrupt a pending quiet stop without stopping the same child twice. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Let Cancel restore the latest acknowledged schedule while list refresh is pending. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Let Jump to start fetch every older page until the reader stops or reaches the start. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Let only the initiating pointer drag a dashboard card. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Let the latest theme import win even if older reads finish later. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Let touch gestures scroll graph cards while taps still select them. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Limit minimap geometry and rasterization to visible rows. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Limit ticket connector work to visible rows. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Lock answer inputs while their submitted values are in flight. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Make dialog actions reachable in short viewports. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Mark a merge slot ready only on the exact CI-reviewed head. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Measure citation overflow in the rendered container. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Merge acknowledged rule fields without losing newer edits. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Move dashboard cards past blocked rows to the nearest valid slot. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Navigate between reader items by stable identity. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Offer a per-row Mark as read control without changing Retry. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Offer Copy only for approvals with copyable content. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Offer retry on failed Lens removal without claiming it was removed. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Open a schedule row with its current saved values. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Open SVG previews as images rather than active documents. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Open the canonical schedule tab after creation without losing text or stealing focus. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Open the media target synchronously in the activating click. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Persist notification outcomes, not unresolved progress. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Place moved dashboard cards against current layout and saved reservations. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Prefer the real schedule list when it arrives with an acknowledged temporary entry. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Preflight destination release eligibility before stopping a session for a move. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Preflight transcript move support before stopping the source node. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Preserve acknowledged examples when only a sibling example is edited after reopening. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Preserve argument boundaries in redacted approval previews. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Preserve both allow and deny lists when editing a mixed access filter. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Preserve graph mode when navigating from graph attention controls. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Preserve history boundary identity as clipped or split runs refresh. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Preserve history row expansion and focus during live refresh. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Preserve independent unread badges in the phone tab bar. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Preserve live history refreshes while fetching older pages. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Preserve newer Usage account writes across project cache refreshes. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Preserve the current list view in its URL. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Preserve the media download MIME type and extension. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Preserve the rollback-compatible PWA handoff keys. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Preserve trailing blank lines in highlighted code. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Queue one older history request until the refreshed cursor is available. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Read complete filtered memory rows in one query. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Read memory pagination totals without rescanning embedding statistics. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Rebuild the Calendar preview and submit only after confirmation. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Recheck a train and its caller after looking up the new carriage’s PR. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Reconcile an acknowledged rule edit across revisions of unrelated rules. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Recover draft parts safely under storage pressure without allocating on reload. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Recover setup workspace creation with a separate post-create read. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Refresh after the change stream recovers, without refetching healthy initial connects. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Refuse an unanswered approval when it reaches its configured expiry. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Refuse chantier moves when open and done paths alias the same file. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Refuse local command confirmation when the node approval policy is Off or invalid. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Refuse stale schedule edits after repository validation. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Refuse to end a train if its attached PR merged or cannot be read. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Reject oversized CDP frames before buffering or forwarding them. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Release forwarded keys before leaving remote browser focus. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Release forwarded remote keys even when a paste modifier is now held. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Release plugin-frame listeners after terminal errors so Reload starts clean. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Release unknown dashboard cells while retaining hidden Lens positions. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Remeasure citation overflow when its rendered content or font changes. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Remeasure clamped content when its width changes. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Remove a closed remote watch immediately without disturbing its replacement. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Remove hidden selection controls from keyboard navigation. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Remove queued runs without cancelling a process that has already started. ([609f3a1](https://github.com/Les-Sherpas/overlord/commit/609f3a15bd53cea8ff7bfa70110e8f83e38b9d47))
* **overlord:** Render the recorded Lens title and citation. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Render unknown code languages as plain text. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Report current tool activity once compaction ends. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Reposition suggestions after relevant viewport and textarea movement. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Require a fresh chat confirmation in the active session. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Reserve author-written Markdown fragments before allocating duplicate headings. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Reset completion dismissal when the query changes. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Reset file display state when file identity or content changes. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Reset the workspace error boundary only on workspace or route changes. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Respect the 100-card dashboard limit, including reserved cells. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Restart the child stopped by the RPC decoder through normal backoff without overriding explicit closes. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Restore a valid legacy reload handoff once. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Restore legacy draft handoffs even when the final reload marker was refused. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Restore only the current move’s ownership after a definite destination refusal. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Restore remote focus when dismissing a dialog without forwarding an answer. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Restore the selected dock item after React’s setup replay. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Restrict bulk actions to explicit selection from the original view. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Restrict memory refresh to an indexed, literal, case-sensitive prefix range. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Restrict ticket lookup to the snapshot’s workspace. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Resume a matching transcript snapshot before replaying session events. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Retain a composed turn after an authoritative send rejection. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Retain newly created schedules independently of their editor draft. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Retire pending Lens confirmation when its document changes. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Retry final stopped reports under outbox pressure without blocking them on an unreadable transcript. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Retry node-only stops safely after an unanswered node stop, a restart, or a move that did not stop the child. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Return keyboard focus to the selected notification filter after marking a notice read. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Return the existing-ticket refusal on concurrent duplicate creation instead of a SQLite error. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Return the network response even when saving it to the service-worker cache fails. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Reuse the FIFO ticket snapshot for status and queue positions. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Reveal and focus Manage Marketplaces when its pane is already open. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Reveal the requested Memory entry on Back or Forward. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Roll back only todo fields still owned by the failed write. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Roll back the slot, PR link, history and train registration together when attachment fails. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Send an Ask keyboard shortcut once per press. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Serialize chantier edits so concurrent writes cannot lose completed steps. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Serialize dashboard writes by project and apply rapid gestures to the latest layout. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Share notification countdown expiry and receipt clocks across placement changes. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Share one pending write gate across row and bulk skills edits. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Show queued removal conflicts instead of silently killing the active run. ([609f3a1](https://github.com/Les-Sherpas/overlord/commit/609f3a15bd53cea8ff7bfa70110e8f83e38b9d47))
* **overlord:** Show repository owner and name on graph cards. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Show that a grant was consumed without implying its action succeeded. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Show the actual theme import error. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Show the Memory title on Memory routes. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Sort acknowledged message pins by server timestamp and ID, not response order. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Start each queued answer on time even while bulk Undo owns the global slot. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Stop a cancelled role create before its write starts. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Track pending pin intentions by workspace, session and message. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Transfer an exact PR claim from a cancelled slot without losing its checks or displacing an independently owned link. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Update role model state only in the owning workspace. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Use exact deadlines in vault countdowns. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Use identical attention links in graph controls and cards. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Use local midnight boundaries for history buckets across DST. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Validate carriage repository and head together before saving train membership. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Validate the first carriage before creating a merge train. ([3e934b7](https://github.com/Les-Sherpas/overlord/commit/3e934b7cf95ae7bfc1b9fbb610296e6d0596e34c))
* **overlord:** Validate the full theme color token, including channel count. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Wait for the acknowledged pin before issuing its deletion. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **overlord:** Warn when reader usage coverage is partial. ([987b37a](https://github.com/Les-Sherpas/overlord/commit/987b37ac32b9769a768c91d925567cc5e0ad9cf4))
* **packaging:** Pin Docker builds and host diagnostics to OMP 19.8.6-spare.2 and verify both vendored debs ([ee4a278](https://github.com/Les-Sherpas/overlord/commit/ee4a27803bb1d8f97a7a7cd0e3e3d36a9cdb2b13))
* persist ticket assignment identity ([#465](https://github.com/Les-Sherpas/overlord/issues/465)) ([ff4f616](https://github.com/Les-Sherpas/overlord/commit/ff4f616077c478c0784043ce52aa2564ac09c6ed))
* **plugins:** watch the same development plugin directory that is loaded ([f7b3dfa](https://github.com/Les-Sherpas/overlord/commit/f7b3dfaae01c71ab9c0fcaf7c1803906684e47e0))
* prevent future merge-slot number reuse after ticket deletion ([1a8c01e](https://github.com/Les-Sherpas/overlord/commit/1a8c01e5ebc83c1b9847ce7411b55c792952034e))
* **processes:** let untracked work proceed past an unreadable tracked request ([f7b3dfa](https://github.com/Les-Sherpas/overlord/commit/f7b3dfaae01c71ab9c0fcaf7c1803906684e47e0))
* **processes:** reap stale process files after finish or cancellation ([f7b3dfa](https://github.com/Les-Sherpas/overlord/commit/f7b3dfaae01c71ab9c0fcaf7c1803906684e47e0))
* refuse a second central daemon before startup and keep the session lock through shutdown ([#468](https://github.com/Les-Sherpas/overlord/issues/468)) ([033d24a](https://github.com/Les-Sherpas/overlord/commit/033d24a948ff3f788968b827d09f7372655a4f63))
* refuse circular merge-slot dependencies and name the wait chain ([1a8c01e](https://github.com/Les-Sherpas/overlord/commit/1a8c01e5ebc83c1b9847ce7411b55c792952034e))
* refuse new native commands during shutdown and retain the session lock until running commands finish ([#467](https://github.com/Les-Sherpas/overlord/issues/467)) ([bb24329](https://github.com/Les-Sherpas/overlord/commit/bb243293981cbfa9751ccb1151e44a37c8f5c9f3))
* **sessions:** retire pending questions and requests atomically on rename ([f7b3dfa](https://github.com/Les-Sherpas/overlord/commit/f7b3dfaae01c71ab9c0fcaf7c1803906684e47e0))
* **wait:** Refuse a new ticket wait or watched park when a ticket closes during the first check ([c761272](https://github.com/Les-Sherpas/overlord/commit/c76127255f464ff6704f66822d9d18540d0486e6))
* **wait:** Refuse circular ticket waits and show the cycle in the refusal ([c761272](https://github.com/Les-Sherpas/overlord/commit/c76127255f464ff6704f66822d9d18540d0486e6))

## [17.8.2](https://github.com/Les-Sherpas/overlord/compare/v17.8.1...v17.8.2) (2026-12-21)


### Bug Fixes

* **chat:** pass OMP picker effort through unchanged ([#444](https://github.com/Les-Sherpas/overlord/issues/444)) ([f28f97a](https://github.com/Les-Sherpas/overlord/commit/f28f97ab27c77f9f978807a53f3ad265f8030add))
* **models:** use native OMP providers throughout Overlord ([#446](https://github.com/Les-Sherpas/overlord/issues/446)) ([b37602a](https://github.com/Les-Sherpas/overlord/commit/b37602adb979e161c55a35c31e5f4280ca18f7c3))

## [17.8.1](https://github.com/Les-Sherpas/overlord/compare/v17.8.0...v17.8.1) (2026-12-21)


### Bug Fixes

* **chat:** delegate the model picker to OMP ([#442](https://github.com/Les-Sherpas/overlord/issues/442)) ([c13400f](https://github.com/Les-Sherpas/overlord/commit/c13400f54bdbd60e49d7f875e4314cc727188295))

## [17.8.0](https://github.com/Les-Sherpas/overlord/compare/v17.7.0...v17.8.0) (2026-12-21)


### Features

* **merge:** overlord reviews every new head of an attached slot ([#436](https://github.com/Les-Sherpas/overlord/issues/436)) ([cff55c9](https://github.com/Les-Sherpas/overlord/commit/cff55c92a073ad938b83215ee7b4a1a6b63120d6))
* **node:** sesame client in the image, Mac node sessions get their own broker workload ([#440](https://github.com/Les-Sherpas/overlord/issues/440)) ([169ca4e](https://github.com/Les-Sherpas/overlord/commit/169ca4ea2f1bddedcf31292712c1c0225223da5b))
* **prompts:** every session's prompt trimmed to what it needs each turn; the rest moved to tool descriptions, refusals and notices ([#437](https://github.com/Les-Sherpas/overlord/issues/437)) ([d6f0d29](https://github.com/Les-Sherpas/overlord/commit/d6f0d2918136ef0088d9491631ba1b173f3e6770))
* **prompts:** trim every role's prompt to the rules it needs each turn ([#437](https://github.com/Les-Sherpas/overlord/issues/437)) ([d6f0d29](https://github.com/Les-Sherpas/overlord/commit/d6f0d2918136ef0088d9491631ba1b173f3e6770))
* **supervisor:** a timeout wait hiding a red check ends and wakes its session; a merged task with a red push pipeline is told ([#438](https://github.com/Les-Sherpas/overlord/issues/438)) ([fccd6c0](https://github.com/Les-Sherpas/overlord/commit/fccd6c00d1e2c06cc731e4563f485d98840d471b))
* **supervisor:** relaunch dead task sessions, audit timeout waits, tell undelivered merges ([#438](https://github.com/Les-Sherpas/overlord/issues/438)) ([fccd6c0](https://github.com/Les-Sherpas/overlord/commit/fccd6c00d1e2c06cc731e4563f485d98840d471b))

## [17.7.0](https://github.com/Les-Sherpas/overlord/compare/v17.6.0...v17.7.0) (2026-12-21)


### Features

* **db:** migration 139 adds `lenses.actions` ([#432](https://github.com/Les-Sherpas/overlord/issues/432)) ([0870560](https://github.com/Les-Sherpas/overlord/commit/0870560e15548e8e9e23584f0e5eab6df1ed8bf1))
* **lead:** never block the chat, long work goes to the background ([#431](https://github.com/Les-Sherpas/overlord/issues/431)) ([abca147](https://github.com/Les-Sherpas/overlord/commit/abca1475b6e3d3f510b7421bc5ccd81a8148014f))
* **lenses:** `lens_set` takes `actions` (button, radio, select, checkbox, slider) on chat and dashboard lenses; a press reaches the session as `[lens <id>] …` ([#432](https://github.com/Les-Sherpas/overlord/issues/432)) ([0870560](https://github.com/Les-Sherpas/overlord/commit/0870560e15548e8e9e23584f0e5eab6df1ed8bf1))
* **lenses:** actions back on lenses; questions live in the Questions panel only ([#432](https://github.com/Les-Sherpas/overlord/issues/432)) ([0870560](https://github.com/Les-Sherpas/overlord/commit/0870560e15548e8e9e23584f0e5eab6df1ed8bf1))
* **questions:** a question shows in the Questions panel only, never as a chat lens ([#432](https://github.com/Les-Sherpas/overlord/issues/432)) ([0870560](https://github.com/Les-Sherpas/overlord/commit/0870560e15548e8e9e23584f0e5eab6df1ed8bf1))
* **tasks:** one state-first task cell, no Status or Progress column ([#434](https://github.com/Les-Sherpas/overlord/issues/434)) ([1ec7aa4](https://github.com/Les-Sherpas/overlord/commit/1ec7aa42bc259ecd8f055e0955888b0337c1906e))

## [17.6.0](https://github.com/Les-Sherpas/overlord/compare/v17.5.0...v17.6.0) (2026-12-21)


### Features

* **chat:** show every omp compaction, all modes, with live progress ([#428](https://github.com/Les-Sherpas/overlord/issues/428)) ([cab00e3](https://github.com/Les-Sherpas/overlord/commit/cab00e3627aff0cc67d50c1b19eb9888779eb0c4))
* **tasks:** the Tasks row reads state-first, one line per fact ([#429](https://github.com/Les-Sherpas/overlord/issues/429)) ([957f34f](https://github.com/Les-Sherpas/overlord/commit/957f34f7d49e288749a5ab29b9ab155905f67f67))

## [17.5.0](https://github.com/Les-Sherpas/overlord/compare/v17.4.0...v17.5.0) (2026-12-21)


### Features

* **node:** node sessions can query the prod database read-only ([#424](https://github.com/Les-Sherpas/overlord/issues/424)) ([191dce5](https://github.com/Les-Sherpas/overlord/commit/191dce511ede0e66a2c079c09c42654b36ae304e))
* **node:** node sessions can query the prod database read-only ([#424](https://github.com/Les-Sherpas/overlord/issues/424)) ([191dce5](https://github.com/Les-Sherpas/overlord/commit/191dce511ede0e66a2c079c09c42654b36ae304e))


### Bug Fixes

* **mac-node:** host-exec no longer answers empty output under load ([#426](https://github.com/Les-Sherpas/overlord/issues/426)) ([b831a8e](https://github.com/Les-Sherpas/overlord/commit/b831a8e5a8daddd936fb140d1a328fbf440e9a63))

## [17.4.0](https://github.com/Les-Sherpas/overlord/compare/v17.3.0...v17.4.0) (2026-12-21)


### Features

* **subjects:** overlord closes no ticket by itself unless subjects.auto-close is on ([#423](https://github.com/Les-Sherpas/overlord/issues/423)) ([657f6ca](https://github.com/Les-Sherpas/overlord/commit/657f6cac5c00e3b8d04cffe782de3cd8134b37e9))

## [17.3.0](https://github.com/Les-Sherpas/overlord/compare/v17.2.0...v17.3.0) (2026-12-21)


### Features

* **mac-node:** one approval window with Touch ID inside for vault creates ([#417](https://github.com/Les-Sherpas/overlord/issues/417)) ([c0adab2](https://github.com/Les-Sherpas/overlord/commit/c0adab20ea607de4ea79bdf3923c114b1f903d35))
* **tasks:** tell a merge slot from its pull request at a glance ([#418](https://github.com/Les-Sherpas/overlord/issues/418)) ([fd90f15](https://github.com/Les-Sherpas/overlord/commit/fd90f1532a2aaeb67988a116ebdd6214c9945b25))
* **web:** every button of the panel is the one Button component, in five sizes by role ([#420](https://github.com/Les-Sherpas/overlord/issues/420)) ([3a09df8](https://github.com/Les-Sherpas/overlord/commit/3a09df801fa591013e3afa676ce4f7246a513320))
* **web:** one Button component for the whole app, five sizes by role ([#420](https://github.com/Les-Sherpas/overlord/issues/420)) ([3a09df8](https://github.com/Les-Sherpas/overlord/commit/3a09df801fa591013e3afa676ce4f7246a513320))


### Bug Fixes

* **blockers:** remove the session-turn-started wait ([#422](https://github.com/Les-Sherpas/overlord/issues/422)) ([a9f3b7d](https://github.com/Les-Sherpas/overlord/commit/a9f3b7db595c4d82a2da4fc6e347de0918d24ad0))

## [17.2.0](https://github.com/Les-Sherpas/overlord/compare/v17.1.0...v17.2.0) (2026-12-21)


### Features

* **nodes:** the main session runs commands on a Mac itself (host-exec) ([#414](https://github.com/Les-Sherpas/overlord/issues/414)) ([d06b765](https://github.com/Les-Sherpas/overlord/commit/d06b7653913a92e550825bc1266233124b8d5e48))
* **vault:** sessions create vault items after Touch ID on the Mac ([#416](https://github.com/Les-Sherpas/overlord/issues/416)) ([b03434d](https://github.com/Les-Sherpas/overlord/commit/b03434d1dc6c463b3f235ea56fe707c9ce4e772f))

## [17.1.0](https://github.com/Les-Sherpas/overlord/compare/v17.0.0...v17.1.0) (2026-12-20)


### Features

* **omp:** run the Les Sherpas omp 19.8.6-spare.1, which holds vault secrets per tool ([#410](https://github.com/Les-Sherpas/overlord/issues/410)) ([718e139](https://github.com/Les-Sherpas/overlord/commit/718e1396a672c9d7ff5b3651342453e3f0734dba))


### Bug Fixes

* **plugins:** plugin screens follow a live theme switch ([#413](https://github.com/Les-Sherpas/overlord/issues/413)) ([373e80c](https://github.com/Les-Sherpas/overlord/commit/373e80cc190f9e565a38fa39d0418f49748d471b))
* **web:** panel tooltips follow the theme ([#412](https://github.com/Les-Sherpas/overlord/issues/412)) ([aa9a0b5](https://github.com/Les-Sherpas/overlord/commit/aa9a0b5fe3b9f618df444985e77c0df9d2f6fbda))

## [17.0.0](https://github.com/Les-Sherpas/overlord/compare/v16.2.0...v17.0.0) (2026-12-20)


### ⚠ BREAKING CHANGES

* **vault:** `credential_grant` and per-item grants are gone; agents call `unlock_vault`, then `search_credential`, `get_credential` or `with_credentials`. The Mac helper no longer has `check`, `approve` or `store`; run `overlord-mac-node vault setup` before upgrading.
* **mac-node:** sessions on a Mac node see only the replica home: no ~/.ssh, ~/.gitconfig, Mac SSH agent or repositories elsewhere. Give them keys with overlord-ansible overlord_node_ssh_identities (or ~/.config/overlord-mac-node/node-home/ssh-keys) and authorize the printed public halves.

### Features

* **mac-node:** the Mac node container sees only the replica home, with its own ssh keys ([#407](https://github.com/Les-Sherpas/overlord/issues/407)) ([ed2df1c](https://github.com/Les-Sherpas/overlord/commit/ed2df1c48650b9590d4c4678736051bfd78b962e))
* **notify:** no pop-up when a session asks a question ([#406](https://github.com/Les-Sherpas/overlord/issues/406)) ([33c58df](https://github.com/Les-Sherpas/overlord/commit/33c58df693f46dafa53a12b344b27a7ae283b1e2))
* **vault:** windows only, credential_grant and the Keychain path gone ([#401](https://github.com/Les-Sherpas/overlord/issues/401)) ([e01fc97](https://github.com/Les-Sherpas/overlord/commit/e01fc973c5891ef5b653db60f65768f8a4e7ae7c))


### Bug Fixes

* **mac-node:** one vault helper window, with paste ([#409](https://github.com/Les-Sherpas/overlord/issues/409)) ([384720e](https://github.com/Les-Sherpas/overlord/commit/384720e1bbee3ef7dd8bd4bfe2c61f5a3a5a1170))

## [16.2.0](https://github.com/Les-Sherpas/overlord/compare/v16.1.0...v16.2.0) (2026-12-20)


### Features

* **tasks:** remove the obsolete Asks panel from the Tasks page ([#403](https://github.com/Les-Sherpas/overlord/issues/403)) ([ff89a2b](https://github.com/Les-Sherpas/overlord/commit/ff89a2b2abb65764e6f15feca027748b405351c0))


### Bug Fixes

* **mac-node:** hide the home's Mac-side controls from the node's sessions ([#405](https://github.com/Les-Sherpas/overlord/issues/405)) ([ac9cf17](https://github.com/Les-Sherpas/overlord/commit/ac9cf171465739899d82d46d10c0b67d01c7f370))

## [16.1.0](https://github.com/Les-Sherpas/overlord/compare/v16.0.0...v16.1.0) (2026-12-20)


### Features

* **blockers:** overlord-live waits name the user's upgrade and never hold a ticket open ([#400](https://github.com/Les-Sherpas/overlord/issues/400)) ([8467d68](https://github.com/Les-Sherpas/overlord/commit/8467d6808f1d9bf8f006093df8ff8a0d09eff5d3))
* **blockers:** wait cards say when they cannot fire ([#400](https://github.com/Les-Sherpas/overlord/issues/400)) ([8467d68](https://github.com/Les-Sherpas/overlord/commit/8467d6808f1d9bf8f006093df8ff8a0d09eff5d3))
* **db:** migration 136 adds `protected_force_push_grant` ([#395](https://github.com/Les-Sherpas/overlord/issues/395)) ([909e055](https://github.com/Les-Sherpas/overlord/commit/909e055e94a79078914d8878e2822bb467b28261))
* **db:** migration 137 adds `blockers.will_not_fire` ([#400](https://github.com/Les-Sherpas/overlord/issues/400)) ([8467d68](https://github.com/Les-Sherpas/overlord/commit/8467d6808f1d9bf8f006093df8ff8a0d09eff5d3))
* **dispatch:** a continuation reports what its predecessor still owns ([#400](https://github.com/Les-Sherpas/overlord/issues/400)) ([8467d68](https://github.com/Les-Sherpas/overlord/commit/8467d6808f1d9bf8f006093df8ff8a0d09eff5d3))
* **guard:** guard.push-force setting for force pushes to protected branches ([#395](https://github.com/Les-Sherpas/overlord/issues/395)) ([909e055](https://github.com/Les-Sherpas/overlord/commit/909e055e94a79078914d8878e2822bb467b28261))
* **mac-node:** vault setup seals master passwords to Touch ID and adds the vault accounts ([#397](https://github.com/Les-Sherpas/overlord/issues/397)) ([18feaba](https://github.com/Les-Sherpas/overlord/commit/18feabac7916b1f30a9df69944d89fe278c6c63c))
* **merge:** `merge push request|ask --force` asks and gives a yes to force-push a protected branch ([#395](https://github.com/Les-Sherpas/overlord/issues/395)) ([909e055](https://github.com/Les-Sherpas/overlord/commit/909e055e94a79078914d8878e2822bb467b28261))
* **merge:** a slot held behind a slot with no pull request says so and tells its owner ([#400](https://github.com/Les-Sherpas/overlord/issues/400)) ([8467d68](https://github.com/Les-Sherpas/overlord/commit/8467d6808f1d9bf8f006093df8ff8a0d09eff5d3))
* **nodes:** `node send` delivers the node session's reply back to the sender ([#400](https://github.com/Les-Sherpas/overlord/issues/400)) ([8467d68](https://github.com/Les-Sherpas/overlord/commit/8467d6808f1d9bf8f006093df8ff8a0d09eff5d3))
* **schedules:** a repository for worker runs ([#394](https://github.com/Les-Sherpas/overlord/issues/394)) ([4e7fb2d](https://github.com/Les-Sherpas/overlord/commit/4e7fb2d0b3f3425ef296b0bcda30a980b848ba8f))
* **tasks:** wait labels read as one plain sentence that wraps ([#402](https://github.com/Les-Sherpas/overlord/issues/402)) ([f04b1a0](https://github.com/Les-Sherpas/overlord/commit/f04b1a03613e3c67e8f7d15e366cc919820808a5))
* **vault:** the central vault node and its SSH unlock login on the server stack ([#391](https://github.com/Les-Sherpas/overlord/issues/391)) ([6ffd749](https://github.com/Les-Sherpas/overlord/commit/6ffd7494e3e443944882a5e6a182358062639c50))
* **vault:** vault node, unlock windows and credential tools ([#396](https://github.com/Les-Sherpas/overlord/issues/396)) ([5093160](https://github.com/Les-Sherpas/overlord/commit/5093160f1ed165e9d13386d9e9258d757c22ade8))


### Bug Fixes

* **alerts:** tell a failing backup again for a new cause and each day it lasts ([#399](https://github.com/Les-Sherpas/overlord/issues/399)) ([9033bd4](https://github.com/Les-Sherpas/overlord/commit/9033bd4db32b3c819be067446f4b6d007b930604))
* **tickets:** autoclose waits for the holder's turn after a hand-cleared last hold ([#400](https://github.com/Les-Sherpas/overlord/issues/400)) ([8467d68](https://github.com/Les-Sherpas/overlord/commit/8467d6808f1d9bf8f006093df8ff8a0d09eff5d3))

## [16.0.0](https://github.com/Les-Sherpas/overlord/compare/v15.5.0...v16.0.0) (2026-12-20)


### ⚠ BREAKING CHANGES

* **artifacts:** the `pin_*` tools are gone: publish documents with `artifact_publish` and read them with `artifact_list`. Plugin contract 1 is unchanged: its `pins.*` operations now answer no pins.

### Features

* **artifacts:** Artifacts replace Keep in mind ([#388](https://github.com/Les-Sherpas/overlord/issues/388)) ([8ff85e8](https://github.com/Les-Sherpas/overlord/commit/8ff85e858e412fce2ef9291d034d173279005996))
* **lenses:** open a chat lens full screen ([#392](https://github.com/Les-Sherpas/overlord/issues/392)) ([a6b0e42](https://github.com/Les-Sherpas/overlord/commit/a6b0e42f043a770dae31e39d0631a95396cb89e4))
* **lenses:** open a chat lens full screen ([#392](https://github.com/Les-Sherpas/overlord/issues/392)) ([a6b0e42](https://github.com/Les-Sherpas/overlord/commit/a6b0e42f043a770dae31e39d0631a95396cb89e4))
* **vault:** Mac helper vault subcommands with Touch ID keys ([#393](https://github.com/Les-Sherpas/overlord/issues/393)) ([4d217f6](https://github.com/Les-Sherpas/overlord/commit/4d217f678bdde62c603deafa2a5667a5934c6d8e))


### Bug Fixes

* **browser:** let Google sign-in accept the server Chrome ([#387](https://github.com/Les-Sherpas/overlord/issues/387)) ([5154352](https://github.com/Les-Sherpas/overlord/commit/51543526c9980b75bf8d524117f1917a4006bea6))
* **chat:** keep a skill chip where it was typed ([#390](https://github.com/Les-Sherpas/overlord/issues/390)) ([927e845](https://github.com/Les-Sherpas/overlord/commit/927e845639d7f3769fa5b5a769325c7916b9ee1d))

## [15.5.0](https://github.com/Les-Sherpas/overlord/compare/v15.4.0...v15.5.0) (2026-12-19)


### Features

* **blockers:** end a broken-agent card when its session works again ([#378](https://github.com/Les-Sherpas/overlord/issues/378)) ([7cae771](https://github.com/Les-Sherpas/overlord/commit/7cae7718f9ff61e8f60d379d150cd1b0eb604e32))
* **ci:** catch missing .synthetic markers in check-light before push ([#383](https://github.com/Les-Sherpas/overlord/issues/383)) ([feca637](https://github.com/Les-Sherpas/overlord/commit/feca6373f4a372f387f97e4a49238f4802afa2e1))
* **lenses:** `lens_set` refuses `actions` and the `decision` template; ask with `question` ([#386](https://github.com/Les-Sherpas/overlord/issues/386)) ([5d939c2](https://github.com/Les-Sherpas/overlord/commit/5d939c2794e7bb34c918f52a5ee1e56c608b5d3e))
* **panel:** Agentation annotations on the panel and mockups (experimental) ([#379](https://github.com/Les-Sherpas/overlord/issues/379)) ([89e110a](https://github.com/Les-Sherpas/overlord/commit/89e110a9a3ec153746130c7ccb566efd2b145f08))
* **questions:** one templated question tool, lenses only show ([#386](https://github.com/Les-Sherpas/overlord/issues/386)) ([5d939c2](https://github.com/Les-Sherpas/overlord/commit/5d939c2794e7bb34c918f52a5ee1e56c608b5d3e))


### Bug Fixes

* **chat:** returning to a chat no longer drops its cached conversation ([#377](https://github.com/Les-Sherpas/overlord/issues/377)) ([a083335](https://github.com/Les-Sherpas/overlord/commit/a0833356bdc9ca57eaf509777dbd8cf5b0a0887f))
* **chat:** show a chat lens set from a shell or script ([#382](https://github.com/Les-Sherpas/overlord/issues/382)) ([a52a247](https://github.com/Les-Sherpas/overlord/commit/a52a2472fcc46e403df98ed6189b32ed940dc065))
* **chat:** the chat scrolls with the pointer over a lens ([#385](https://github.com/Les-Sherpas/overlord/issues/385)) ([b1f72c9](https://github.com/Les-Sherpas/overlord/commit/b1f72c93e696f19c6a79c54386cfdcc10389908e))


### Performance Improvements

* **chat:** draw only the turns near the view, so returning to a long chat is instant ([#384](https://github.com/Les-Sherpas/overlord/issues/384)) ([a4b1e45](https://github.com/Les-Sherpas/overlord/commit/a4b1e459749eb3806dcd339fcd66572d68ba3221))

## [15.4.0](https://github.com/Les-Sherpas/overlord/compare/v15.3.0...v15.4.0) (2026-12-19)


### Features

* **tasks:** put the Graph view behind an experimental flag ([#374](https://github.com/Les-Sherpas/overlord/issues/374)) ([fba5d80](https://github.com/Les-Sherpas/overlord/commit/fba5d805ea1e1d106f11d65ff20bc5f6a89e8b6c))


### Bug Fixes

* **lenses:** lens frames grow to their content, card rows wrap with Markdown ([#376](https://github.com/Les-Sherpas/overlord/issues/376)) ([841379e](https://github.com/Les-Sherpas/overlord/commit/841379e569dcae0ebeaef80d728807f9413237a9))
* **tasks:** graph draws only open tasks, borderless, centred empty state ([#373](https://github.com/Les-Sherpas/overlord/issues/373)) ([ac2def1](https://github.com/Les-Sherpas/overlord/commit/ac2def1141c8b751e0221d4a460d7e1d460de661))

## [15.3.0](https://github.com/Les-Sherpas/overlord/compare/v15.2.0...v15.3.0) (2026-12-19)


### Features

* **tasks:** graph draws only tasks, Group by and legend in the summary bar ([#367](https://github.com/Les-Sherpas/overlord/issues/367)) ([b07f7e1](https://github.com/Les-Sherpas/overlord/commit/b07f7e129018e7ab7c98c7ca3cc03514b913db6f))

## [15.2.0](https://github.com/Les-Sherpas/overlord/compare/v15.1.0...v15.2.0) (2026-12-19)


### Features

* **db:** migration 129, ticket projects and follows ([#363](https://github.com/Les-Sherpas/overlord/issues/363)) ([512c54e](https://github.com/Les-Sherpas/overlord/commit/512c54ef53187fa3503d8fae1d4c00ff8807eae4))
* **merge:** branch CI and queue build count the same jobs with one ETA ([#368](https://github.com/Les-Sherpas/overlord/issues/368)) ([66fb4d6](https://github.com/Les-Sherpas/overlord/commit/66fb4d6b02cc839a56ba2bb8542aa83ba1ecf895))
* **roles:** one Roles & jobs row per ticket watcher ([#369](https://github.com/Les-Sherpas/overlord/issues/369)) ([658b0c0](https://github.com/Les-Sherpas/overlord/commit/658b0c0d9a8e65e45d10165891a817b69f72ee48))
* **tickets:** ticket project and follows in the API, structured slot waits ([#363](https://github.com/Les-Sherpas/overlord/issues/363)) ([512c54e](https://github.com/Les-Sherpas/overlord/commit/512c54ef53187fa3503d8fae1d4c00ff8807eae4))


### Bug Fixes

* **web:** one pattern for every page-header button ([#370](https://github.com/Les-Sherpas/overlord/issues/370)) ([0acd22c](https://github.com/Les-Sherpas/overlord/commit/0acd22cbf7f0e402ae03c049ba5749b3d3abc0cb))

## [15.1.0](https://github.com/Les-Sherpas/overlord/compare/v15.0.0...v15.1.0) (2026-12-19)


### Features

* **lenses:** design system first, style never refused for lenses and plugins ([#356](https://github.com/Les-Sherpas/overlord/issues/356)) ([0ff0148](https://github.com/Les-Sherpas/overlord/commit/0ff0148083a34c89dcbaa6a76f538bc1b9a47005))
* **plugins:** a plugin's own GitHub token and readable GitHub errors ([#364](https://github.com/Les-Sherpas/overlord/issues/364)) ([8d4e7e0](https://github.com/Les-Sherpas/overlord/commit/8d4e7e0251bff4eae49d8e083cd31aa3de77027b))

## [15.0.0](https://github.com/Les-Sherpas/overlord/compare/v14.1.0...v15.0.0) (2026-12-19)


### ⚠ BREAKING CHANGES

* **merge:** `reviewer_show`, `review verdict`, `merge attach --reviewer` and the `reviewers.*` and `merge.async_review.*` settings are gone. Before `merge_update ready`, record a self-review of the head with `merge_review`.

### Features

* **blockers:** only the main session and the user park; ticket sessions wait with a timeout ([#359](https://github.com/Les-Sherpas/overlord/issues/359)) ([55e2f33](https://github.com/Les-Sherpas/overlord/commit/55e2f334d6659e4a1a2e5cec2847d42df2242be8))
* **db:** migration 119 drops the reviewer pool's tables and adds merge_self_reviews ([#328](https://github.com/Les-Sherpas/overlord/issues/328)) ([ab73ccc](https://github.com/Les-Sherpas/overlord/commit/ab73ccc37696b56deb7df38bdbdcb03135cdeac0))
* **dock:** smooth Motion transitions in the right dock ([#354](https://github.com/Les-Sherpas/overlord/issues/354)) ([4afea84](https://github.com/Les-Sherpas/overlord/commit/4afea841a4b73662775f7d34486e2eb3ef287e27))
* **lenses:** lenses and plugins call external APIs with secrets by ref ([#362](https://github.com/Les-Sherpas/overlord/issues/362)) ([161d092](https://github.com/Les-Sherpas/overlord/commit/161d09218961b112adf20f0450e3924cc39ac51e))
* **lenses:** size a lens frame to its content in every host ([#355](https://github.com/Les-Sherpas/overlord/issues/355)) ([ee4fecb](https://github.com/Les-Sherpas/overlord/commit/ee4fecb3905b915f1ebe7e9211fe82618514de91))
* **merge:** a recorded self-review replaces the reviewer pool ([#328](https://github.com/Les-Sherpas/overlord/issues/328)) ([ab73ccc](https://github.com/Les-Sherpas/overlord/commit/ab73ccc37696b56deb7df38bdbdcb03135cdeac0))
* **merge:** wake a slot's session when its PR conflicts; end wait cards when their condition holds ([#357](https://github.com/Les-Sherpas/overlord/issues/357)) ([9893313](https://github.com/Les-Sherpas/overlord/commit/989331304db5c5232216bf30e4989d9969d7c117))
* **tasks:** Graph view of the Tasks page, Obsidian-style force graph ([#361](https://github.com/Les-Sherpas/overlord/issues/361)) ([4aa1a88](https://github.com/Les-Sherpas/overlord/commit/4aa1a885a4ea55ad87543844cea37d391dad1b67))

## [14.1.0](https://github.com/Les-Sherpas/overlord/compare/v14.0.0...v14.1.0) (2026-12-19)


### Features

* **db:** migration 124 adds merge_slot.hold_reason ([#340](https://github.com/Les-Sherpas/overlord/issues/340)) ([2fc2767](https://github.com/Les-Sherpas/overlord/commit/2fc2767b3943a1f5a961b4a451f8b2db67b0b6e6))
* **merge:** overlordd marks approved, green slots ready; sessions can hold a slot ([#340](https://github.com/Les-Sherpas/overlord/issues/340)) ([2fc2767](https://github.com/Les-Sherpas/overlord/commit/2fc2767b3943a1f5a961b4a451f8b2db67b0b6e6))
* **merge:** sessions hold slots with `merge_update hold`; overlordd marks approved, green slots ready ([#340](https://github.com/Les-Sherpas/overlord/issues/340)) ([2fc2767](https://github.com/Les-Sherpas/overlord/commit/2fc2767b3943a1f5a961b4a451f8b2db67b0b6e6))

## [14.0.0](https://github.com/Les-Sherpas/overlord/compare/v13.10.0...v14.0.0) (2026-12-19)


### ⚠ BREAKING CHANGES

* **merge:** the `merge.ecluse-repos` setting is gone; a repository joins écluse with `.github/ecluse.toml` on its default branch. The `overlord-ecluse` image is no longer published: run Les-Sherpas/ecluse's `ecluse` image.

### Features

* **blockers:** a session waiting on its own sub-agents or background jobs declares `local-jobs-done`; the card clears when they settle and alerts past 2 h or when they die ([#336](https://github.com/Les-Sherpas/overlord/issues/336)) ([2f57d56](https://github.com/Les-Sherpas/overlord/commit/2f57d56658b096b67c0e36cf5aa7c88004ec87b1))
* **blockers:** parking a ticket on the user is nudged once ([#331](https://github.com/Les-Sherpas/overlord/issues/331)) ([a8b24b1](https://github.com/Les-Sherpas/overlord/commit/a8b24b10dbacbcb23320330145efcae6b067e902))
* **blockers:** wait-local-jobs-done, a wait on a session's own sub-agents and background jobs ([#336](https://github.com/Les-Sherpas/overlord/issues/336)) ([2f57d56](https://github.com/Les-Sherpas/overlord/commit/2f57d56658b096b67c0e36cf5aa7c88004ec87b1))
* **chat:** lenses in the chat flow replace the card tool ([#341](https://github.com/Les-Sherpas/overlord/issues/341)) ([82c3e33](https://github.com/Les-Sherpas/overlord/commit/82c3e3379e4498f774e13f8592861532f233966c))
* **merge:** auto-merge deploys-ask asks only where the merge deploys ([#296](https://github.com/Les-Sherpas/overlord/issues/296)) ([2faec13](https://github.com/Les-Sherpas/overlord/commit/2faec131b92001b9fd621a1a6c4a7d3d9bcda6ef))
* **merge:** écluse's label lane is its only lane ([#345](https://github.com/Les-Sherpas/overlord/issues/345)) ([a3e5db2](https://github.com/Les-Sherpas/overlord/commit/a3e5db274b34005dc8eec6748766353be4caba3b))
* **merge:** read pull requests over REST with ETags and wait out a spent GitHub quota ([#299](https://github.com/Les-Sherpas/overlord/issues/299)) ([ef369d7](https://github.com/Les-Sherpas/overlord/commit/ef369d7d1ec891dc8f1496132d8a18fe91b8b795))
* **prompts:** park nudge names local-jobs-done ([#349](https://github.com/Les-Sherpas/overlord/issues/349)) ([512a596](https://github.com/Les-Sherpas/overlord/commit/512a596f1b0ab962e45a4a614062cacfd628e537))
* **prompts:** sessions are nudged away from parking tickets on the user ([#331](https://github.com/Les-Sherpas/overlord/issues/331)) ([a8b24b1](https://github.com/Les-Sherpas/overlord/commit/a8b24b10dbacbcb23320330145efcae6b067e902))
* **questions:** Questions and Blockers open as dock tabs with a push reader ([#346](https://github.com/Les-Sherpas/overlord/issues/346)) ([182da3f](https://github.com/Les-Sherpas/overlord/commit/182da3fe42e592a04dcdb378552ec988f57901b6))
* **roles:** custom ticket roles made at runtime, generic the first ([#342](https://github.com/Les-Sherpas/overlord/issues/342)) ([d329cc4](https://github.com/Les-Sherpas/overlord/commit/d329cc43782a9c39ed545859538351ed572e5397))
* **server:** Mimic's hub 1.17.1 ([#327](https://github.com/Les-Sherpas/overlord/issues/327)) ([51dfbca](https://github.com/Les-Sherpas/overlord/commit/51dfbca62f038c1e8a8b0c09070ec1a468233c18))


### Bug Fixes

* **env:** a built Env never falls back to the process's home ([#323](https://github.com/Les-Sherpas/overlord/issues/323)) ([1e74a5b](https://github.com/Les-Sherpas/overlord/commit/1e74a5b4be0581308280dc63f48f2ef360e84dcf))
* **mac-node:** relay-forward starts under Docker ([#343](https://github.com/Les-Sherpas/overlord/issues/343)) ([e9124df](https://github.com/Les-Sherpas/overlord/commit/e9124df2dea954c07a17ed91d311c5adf2c21381))
* **merge:** land private repos without rulesets, and report a failed land step ([#333](https://github.com/Les-Sherpas/overlord/issues/333)) ([7f3bd78](https://github.com/Les-Sherpas/overlord/commit/7f3bd78565b2d965f12729794b2bf9332bfe32f0))
* **merge:** ready accepts a head with no check on a repository that runs no CI ([#347](https://github.com/Les-Sherpas/overlord/issues/347)) ([8d0da9f](https://github.com/Les-Sherpas/overlord/commit/8d0da9f150c4b28ea5aa79536b1ef39643eda21a))
* **schedules:** keep the Name column readable beside a panel ([#348](https://github.com/Les-Sherpas/overlord/issues/348)) ([8ec7aa3](https://github.com/Les-Sherpas/overlord/commit/8ec7aa334b1e6cfba91155ce9a66041f68069cf5))
* **watchers:** keep progress live while a session works under a wait card ([#351](https://github.com/Les-Sherpas/overlord/issues/351)) ([3477f57](https://github.com/Les-Sherpas/overlord/commit/3477f573ae9b0c80d840f9523fa60414ed68b092))

## [13.10.0](https://github.com/Les-Sherpas/overlord/compare/v13.9.0...v13.10.0) (2026-12-18)


### Features

* **chat:** pin any message and spin it off as a ticket ([#320](https://github.com/Les-Sherpas/overlord/issues/320)) ([6f6a0c8](https://github.com/Les-Sherpas/overlord/commit/6f6a0c8d9169fe631b4df25278fec0495b8dcd79))
* **ecluse:** read batch-mode queues ([#335](https://github.com/Les-Sherpas/overlord/issues/335)) ([c585688](https://github.com/Les-Sherpas/overlord/commit/c5856888e8c754531e0988d4ede31a070cd03f22))


### Bug Fixes

* **merge:** a labelled slot keeps écluse's label while it stays ready on its head ([#338](https://github.com/Les-Sherpas/overlord/issues/338)) ([d43d14d](https://github.com/Les-Sherpas/overlord/commit/d43d14dfb9e79d92cda1abe61075c778bcdacaed))
* **merge:** label lane judges checks on écluse's admission checks, not its own ([#337](https://github.com/Les-Sherpas/overlord/issues/337)) ([60779de](https://github.com/Les-Sherpas/overlord/commit/60779dec795cb5c5aa080714889f3a09e4cf4a37))

## [13.9.0](https://github.com/Les-Sherpas/overlord/compare/v13.8.0...v13.9.0) (2026-12-18)


### Features

* **db:** migration 120, the `lenses` table and the probe purpose `lens` ([#321](https://github.com/Les-Sherpas/overlord/issues/321)) ([aea4797](https://github.com/Les-Sherpas/overlord/commit/aea4797c76c165c153ba3400d80cfbbf4a4c8161))
* **lens:** `lens_set`, `lens_remove` and `lens_list` show live HTML cards on the Dashboard, refreshed by reviewed scripts on a read-only token ([#321](https://github.com/Les-Sherpas/overlord/issues/321)) ([aea4797](https://github.com/Les-Sherpas/overlord/commit/aea4797c76c165c153ba3400d80cfbbf4a4c8161))
* **lens:** live HTML lenses on the dashboard and in chat ([#321](https://github.com/Les-Sherpas/overlord/issues/321)) ([aea4797](https://github.com/Les-Sherpas/overlord/commit/aea4797c76c165c153ba3400d80cfbbf4a4c8161))
* **merge:** écluse queues overlord's main from .github/ecluse.toml ([#332](https://github.com/Les-Sherpas/overlord/issues/332)) ([d70ca3d](https://github.com/Les-Sherpas/overlord/commit/d70ca3ddb06c0f069947af47043ec957d5be36d4))
* **plugins:** a plugin's text setting suggests the user's GitHub projects as a combobox ([#330](https://github.com/Les-Sherpas/overlord/issues/330)) ([c380538](https://github.com/Les-Sherpas/overlord/commit/c380538ff1fd3e66313c9936af3c99a24f677dc4))

## [13.8.0](https://github.com/Les-Sherpas/overlord/compare/v13.7.0...v13.8.0) (2026-12-18)


### Features

* **blockers:** checkable close conditions for every card ([#310](https://github.com/Les-Sherpas/overlord/issues/310)) ([774edb6](https://github.com/Les-Sherpas/overlord/commit/774edb63ac43de4a9a17ed948501d56751369cb0))
* **blockers:** main session clears any card with blocker_clear; task links get B&lt;n&gt; ids ([#329](https://github.com/Les-Sherpas/overlord/issues/329)) ([66f978a](https://github.com/Les-Sherpas/overlord/commit/66f978a772b1952d46a455e192fbdc9ecb9264c8))
* **chat:** /login, /logout and resume open omp in a terminal ([#325](https://github.com/Les-Sherpas/overlord/issues/325)) ([ecbc87d](https://github.com/Les-Sherpas/overlord/commit/ecbc87d2aa55f05cb217cc98d7fb7e2c104f567f))
* **mac-node:** node sessions drive the Mac's Chrome through omp's relay ([#306](https://github.com/Les-Sherpas/overlord/issues/306)) ([cea24bb](https://github.com/Les-Sherpas/overlord/commit/cea24bbe9432f971f54d1704dd8ca3b06e613777))
* **merge:** a callable slot of a repository with .github/ecluse.toml is approved by Overlord's App and labelled for écluse ([#322](https://github.com/Les-Sherpas/overlord/issues/322)) ([b2a02eb](https://github.com/Les-Sherpas/overlord/commit/b2a02ebd3dc162e3028cb995272ae1d051b20503))
* **merge:** Overlord approves and labels for écluse when a repo has .github/ecluse.toml ([#322](https://github.com/Les-Sherpas/overlord/issues/322)) ([b2a02eb](https://github.com/Les-Sherpas/overlord/commit/b2a02ebd3dc162e3028cb995272ae1d051b20503))
* **panel:** CI bars show whether they are the branch's CI, main's CI on the merge commit, or the merge queue's build ([#312](https://github.com/Les-Sherpas/overlord/issues/312)) ([60d3776](https://github.com/Les-Sherpas/overlord/commit/60d3776b3ed20693bf7ea2edc71546964842c997))
* **panel:** Tasks status column shows typed chips with their stop condition ([#312](https://github.com/Les-Sherpas/overlord/issues/312)) ([60d3776](https://github.com/Les-Sherpas/overlord/commit/60d3776b3ed20693bf7ea2edc71546964842c997))
* **panel:** the Tasks status chip and its stop condition come from overlordd's facts; the watcher keeps only summaries and progress ([#312](https://github.com/Les-Sherpas/overlord/issues/312)) ([60d3776](https://github.com/Les-Sherpas/overlord/commit/60d3776b3ed20693bf7ea2edc71546964842c997))


### Bug Fixes

* **merge:** a check run that reports a conclusion is finished whatever its status ([#322](https://github.com/Les-Sherpas/overlord/issues/322)) ([b2a02eb](https://github.com/Les-Sherpas/overlord/commit/b2a02ebd3dc162e3028cb995272ae1d051b20503))
* **merge:** ready refuses a head with no checks, missing required ones or a conflict ([#316](https://github.com/Les-Sherpas/overlord/issues/316)) ([8c7e645](https://github.com/Les-Sherpas/overlord/commit/8c7e645b84413b8ea606caa22b25bca83a7c071a))
* **tasks:** the folded Filter, View and Search toolbar buttons draw the header's bordered box ([#319](https://github.com/Les-Sherpas/overlord/issues/319)) ([0604bf4](https://github.com/Les-Sherpas/overlord/commit/0604bf49a976f5d0877d7dd14cf4fdb7814e7276))
* **ui:** a side sheet dims the page like a dialog does ([#319](https://github.com/Les-Sherpas/overlord/issues/319)) ([0604bf4](https://github.com/Les-Sherpas/overlord/commit/0604bf49a976f5d0877d7dd14cf4fdb7814e7276))

## [13.7.0](https://github.com/Les-Sherpas/overlord/compare/v13.6.1...v13.7.0) (2026-12-18)


### Features

* **guard:** allow a refused call once, for 30 minutes, for the session or forever from its blocked-rule card ([#304](https://github.com/Les-Sherpas/overlord/issues/304)) ([4d4553c](https://github.com/Les-Sherpas/overlord/commit/4d4553c02f5053f8a5c24134472368156a749ef2))
* **guard:** on/off switch per guard rule and Allow passes on blocked-rule cards ([#304](https://github.com/Les-Sherpas/overlord/issues/304)) ([4d4553c](https://github.com/Les-Sherpas/overlord/commit/4d4553c02f5053f8a5c24134472368156a749ef2))
* **panel:** alert cards show a copyable ID and their clear condition ([#308](https://github.com/Les-Sherpas/overlord/issues/308)) ([d2246c6](https://github.com/Les-Sherpas/overlord/commit/d2246c6eaf3ec756e0ce37d94976dcf546df8934))
* **plugins:** plugins draw with the design system's kit, and the lint refuses anything else ([#314](https://github.com/Les-Sherpas/overlord/issues/314)) ([554b74b](https://github.com/Les-Sherpas/overlord/commit/554b74b35a621c598f25fc72995c0119e3aa2a50))
* **plugins:** plugins must use the design system; the kit is served to every plugin frame ([#314](https://github.com/Les-Sherpas/overlord/issues/314)) ([554b74b](https://github.com/Les-Sherpas/overlord/commit/554b74b35a621c598f25fc72995c0119e3aa2a50))
* **reviewers:** requeue a stuck review and force session_restart ([#311](https://github.com/Les-Sherpas/overlord/issues/311)) ([a84a81d](https://github.com/Les-Sherpas/overlord/commit/a84a81d5fa8501cd121aaeb0409e13e17ccda18c))
* **settings:** idleness.review-stuck-minutes hands a stuck review to another reviewer ([#311](https://github.com/Les-Sherpas/overlord/issues/311)) ([a84a81d](https://github.com/Les-Sherpas/overlord/commit/a84a81d5fa8501cd121aaeb0409e13e17ccda18c))


### Bug Fixes

* **alerts:** provider alerts clear by themselves and band alerts say what clears them ([#317](https://github.com/Les-Sherpas/overlord/issues/317)) ([e9701df](https://github.com/Les-Sherpas/overlord/commit/e9701df87909bcc54987ca20cbb08a004d313d02))
* **backup:** backup.run with no backup.target is a skip, not a failed job ([#309](https://github.com/Les-Sherpas/overlord/issues/309)) ([9b45aa4](https://github.com/Les-Sherpas/overlord/commit/9b45aa425ae83facc37a70d411c1a63e60645cda))
* **browser:** the user's clicks always land and any tab can be closed ([#303](https://github.com/Les-Sherpas/overlord/issues/303)) ([819e048](https://github.com/Les-Sherpas/overlord/commit/819e048b717b844957e8b214dc5863f603714925))
* **chat:** per-cite comment takes the focus, composer boxes scroll inside a height cap ([#302](https://github.com/Les-Sherpas/overlord/issues/302)) ([bd6e55d](https://github.com/Les-Sherpas/overlord/commit/bd6e55d46c6be5452e37527386642aef546abc25))
* **chat:** queued image-only messages show their thumbnails, Stop and send works ([#313](https://github.com/Les-Sherpas/overlord/issues/313)) ([c4012ba](https://github.com/Les-Sherpas/overlord/commit/c4012ba86b78bb5227bba4a88fe7507b5c6961af))
* **chat:** returning to a chat draws its cached conversation at once ([#315](https://github.com/Les-Sherpas/overlord/issues/315)) ([1d4bde6](https://github.com/Les-Sherpas/overlord/commit/1d4bde64a1152aade62f19cbf2525adb62d087eb))
* **prompts:** every prompt matches current overlord ([#305](https://github.com/Les-Sherpas/overlord/issues/305)) ([79305a5](https://github.com/Les-Sherpas/overlord/commit/79305a5a635243915ef4f3c701b3cf7b787d9b17))
* **reviewer:** reviewer show says whether a waiting review waits on a reviewer or on its head's checks ([#318](https://github.com/Les-Sherpas/overlord/issues/318)) ([fb3afee](https://github.com/Les-Sherpas/overlord/commit/fb3afee1e0470dcfd7fa17f9e848e8437d925e3f))
* **reviewer:** show whether a waiting review waits on a reviewer or on CI ([#318](https://github.com/Les-Sherpas/overlord/issues/318)) ([fb3afee](https://github.com/Les-Sherpas/overlord/commit/fb3afee1e0470dcfd7fa17f9e848e8437d925e3f))
* **supervisor:** one dropped provider request no longer raises a "stuck" incident ([#317](https://github.com/Les-Sherpas/overlord/issues/317)) ([e9701df](https://github.com/Les-Sherpas/overlord/commit/e9701df87909bcc54987ca20cbb08a004d313d02))

## [13.6.1](https://github.com/Les-Sherpas/overlord/compare/v13.6.0...v13.6.1) (2026-12-18)


### Bug Fixes

* **blockers:** refusal cards end once the session moves on ([#298](https://github.com/Les-Sherpas/overlord/issues/298)) ([1493bbd](https://github.com/Les-Sherpas/overlord/commit/1493bbd85246d4f3e74ecead8a65390213d51b4a))
* **mac-node:** the follow job finds sesame, and says so when a tool is missing ([#301](https://github.com/Les-Sherpas/overlord/issues/301)) ([d8ac3ba](https://github.com/Les-Sherpas/overlord/commit/d8ac3bad86cd621b1f3dbe17e3302ed6ce2a153c))

## [13.6.0](https://github.com/Les-Sherpas/overlord/compare/v13.5.0...v13.6.0) (2026-12-18)


### Features

* **blockers:** link rows to their session, show full text, danger Clear ([#293](https://github.com/Les-Sherpas/overlord/issues/293)) ([5b21a67](https://github.com/Les-Sherpas/overlord/commit/5b21a670af2b05d021b353c58bf6951d847c28c3))
* **chat:** note field in each composer cite block ([#295](https://github.com/Les-Sherpas/overlord/issues/295)) ([95477ac](https://github.com/Les-Sherpas/overlord/commit/95477acdee22e46eb6440555d4fe5102f812bbd1))


### Bug Fixes

* **browser:** sessions' browser.open attaches the page it creates ([#297](https://github.com/Les-Sherpas/overlord/issues/297)) ([651d28c](https://github.com/Les-Sherpas/overlord/commit/651d28cb303e3ef4d821e8db103fd0f938206c97))
* **guard:** read a literal parameter default that is no command line as one word ([#291](https://github.com/Les-Sherpas/overlord/issues/291)) ([f25516d](https://github.com/Les-Sherpas/overlord/commit/f25516d898fcb753eda6e97aae6d73f4ed03655d))
* **mac-node:** first join, helper bridge, models.yml retry ([#294](https://github.com/Les-Sherpas/overlord/issues/294)) ([f1b718f](https://github.com/Les-Sherpas/overlord/commit/f1b718f569ee87db59ae1ec95f66462c8d6dbac8))

## [13.5.0](https://github.com/Les-Sherpas/overlord/compare/v13.4.0...v13.5.0) (2026-12-17)


### Features

* **questions:** answer an ask in one place, its Questions row ([#288](https://github.com/Les-Sherpas/overlord/issues/288)) ([fefe4c8](https://github.com/Les-Sherpas/overlord/commit/fefe4c8664342441aa7107e6ba05592f5f33c7c6))


### Bug Fixes

* **merge:** a migration records each call's TTL on its slot (`call_ttl_minutes`) ([#290](https://github.com/Les-Sherpas/overlord/issues/290)) ([0d54dc3](https://github.com/Les-Sherpas/overlord/commit/0d54dc31614bca1b23c91e31838a56bb3197793e))
* **merge:** land keeps the call's ttl after updating its branch ([#290](https://github.com/Les-Sherpas/overlord/issues/290)) ([0d54dc3](https://github.com/Les-Sherpas/overlord/commit/0d54dc31614bca1b23c91e31838a56bb3197793e))
* **plugins:** plugin check, lint and screenshot run where they are typed, with no overlordd ([#287](https://github.com/Les-Sherpas/overlord/issues/287)) ([0b16143](https://github.com/Les-Sherpas/overlord/commit/0b16143c31fce2c09b28e3860986f282d98a8a7b))

## [13.4.0](https://github.com/Les-Sherpas/overlord/compare/v13.3.0...v13.4.0) (2026-12-17)


### Features

* **chat:** ask and card questions only in the Questions list ([#266](https://github.com/Les-Sherpas/overlord/issues/266)) ([e41af66](https://github.com/Les-Sherpas/overlord/commit/e41af667d6eda9159adca1c79d02664e27c4848f))
* **chat:** Cite goes straight to the composer, and a Spin-off fork chat ([#284](https://github.com/Les-Sherpas/overlord/issues/284)) ([2cc6c29](https://github.com/Les-Sherpas/overlord/commit/2cc6c29358c8852c0fbb6ee8565764859eaf4e60))
* **idleness:** slice E, the declaration eval ([#277](https://github.com/Les-Sherpas/overlord/issues/277)) ([04a640e](https://github.com/Les-Sherpas/overlord/commit/04a640e9855f39ea894f4a8358de85bad61da026))
* **idleness:** slice F foundation (task_deps, blockers, cases, records) ([#263](https://github.com/Les-Sherpas/overlord/issues/263)) ([7b73afb](https://github.com/Les-Sherpas/overlord/commit/7b73afbe7a46cf532b34d7627bb6f7a755d2faa5))
* **idleness:** slice G1 end-of-turn gate, 4b ladder, swarm-side cards ([#272](https://github.com/Les-Sherpas/overlord/issues/272)) ([6dd0879](https://github.com/Les-Sherpas/overlord/commit/6dd08795b86e005d6ea52c2c90e15ae64995232c))
* **idleness:** slice G2 — supervisor, review rule, autoclose ([#276](https://github.com/Les-Sherpas/overlord/issues/276)) ([c7746a8](https://github.com/Les-Sherpas/overlord/commit/c7746a8e75e9fd2b0544f45d0538f090d51c2dd1))
* **idleness:** slice Q, workers raise their own questions ([#271](https://github.com/Les-Sherpas/overlord/issues/271)) ([f0dbaa4](https://github.com/Les-Sherpas/overlord/commit/f0dbaa44f363ab9f24a679cd9a3e5a29d31fb205))
* **idleness:** slice R1, retire subject_wait ([#279](https://github.com/Les-Sherpas/overlord/issues/279)) ([c72bf39](https://github.com/Les-Sherpas/overlord/commit/c72bf397181b5a2d54931546d0042823a302c27a))
* **idleness:** slice R2, teach the verbs and harden the prompts ([#285](https://github.com/Les-Sherpas/overlord/issues/285)) ([60526c2](https://github.com/Les-Sherpas/overlord/commit/60526c25c0cc820fac42acd38130c7e88cee7f1e))
* **idleness:** slice U, web ([#270](https://github.com/Les-Sherpas/overlord/issues/270)) ([38460af](https://github.com/Les-Sherpas/overlord/commit/38460af41d3d9baaac1f85b99aca0ffd5267dbed))
* **idleness:** slice V, the verbs ([#275](https://github.com/Les-Sherpas/overlord/issues/275)) ([c264ca4](https://github.com/Les-Sherpas/overlord/commit/c264ca4721721dd83ad24f32a785616dedc1005b))
* **idleness:** slice W engine (blockers pass, readers, probes) ([#274](https://github.com/Les-Sherpas/overlord/issues/274)) ([0ae1a00](https://github.com/Les-Sherpas/overlord/commit/0ae1a008d9cdf519366391546127652536e2f7a5))
* **mac-node:** OVERLORD_NODE_HUB_ROUTE=direct for a Mac on the tailnet ([#273](https://github.com/Les-Sherpas/overlord/issues/273)) ([172dfcf](https://github.com/Les-Sherpas/overlord/commit/172dfcf824011d81dd2c07249b0c08e3382311c6))
* **omp:** run the Les Sherpas omp 19.7.0-spare.2, mid-session MCP mounts apply at once ([#267](https://github.com/Les-Sherpas/overlord/issues/267)) ([b28903b](https://github.com/Les-Sherpas/overlord/commit/b28903b0b94255f36cc29d2e09ef7d3b6d4d2ca6))
* **server:** aws CLI, Session Manager plugin, aws-admin-run and k3s-shell in the server image ([#282](https://github.com/Les-Sherpas/overlord/issues/282)) ([dd6445f](https://github.com/Les-Sherpas/overlord/commit/dd6445f3c62014d3b87300264d36432061f8bbbf))


### Bug Fixes

* **idleness:** watcher blocked from records, documentalist self-close respects records ([#286](https://github.com/Les-Sherpas/overlord/issues/286)) ([d1a2a96](https://github.com/Les-Sherpas/overlord/commit/d1a2a965613e9182cb99ca69e890285604a23a05))
* **idleness:** wave-2 follow-ups (refusal card, autoclose, ticket asks) ([#283](https://github.com/Les-Sherpas/overlord/issues/283)) ([00adf37](https://github.com/Les-Sherpas/overlord/commit/00adf37e1facbd75b0a2af9bf43611b284fd13c1))
* **merge:** a land refused with an unreadable reply names GitHub's status ([#278](https://github.com/Les-Sherpas/overlord/issues/278)) ([5c52289](https://github.com/Les-Sherpas/overlord/commit/5c52289940245ea49d8987baa92b1685f8c9d560))
* **merge:** the land waits for the base's required checks before it merges ([#281](https://github.com/Les-Sherpas/overlord/issues/281)) ([9584ccd](https://github.com/Les-Sherpas/overlord/commit/9584ccdba2c304e8bdc26eff7ae15ecfc7180250))
* **release:** keep a release a prerelease until its images are published ([#269](https://github.com/Les-Sherpas/overlord/issues/269)) ([1d122e0](https://github.com/Les-Sherpas/overlord/commit/1d122e08c9f097828cf81d066d4598c46211e48a))

## [13.3.0](https://github.com/Les-Sherpas/overlord/compare/v13.2.0...v13.3.0) (2026-12-17)


### Features

* **chat:** action cards draw their HTML on the app theme ([#258](https://github.com/Les-Sherpas/overlord/issues/258)) ([54346da](https://github.com/Les-Sherpas/overlord/commit/54346da00206999b8468914f193530b4cc0d6493))
* **dashboard:** a Weekly card lists the chantiers in progress and done in a week ([#261](https://github.com/Les-Sherpas/overlord/issues/261)) ([4419a31](https://github.com/Les-Sherpas/overlord/commit/4419a3148b63f6ecf5028c721d6b858cb6af45f2))
* **lead:** the main session asks through ask and card, never in prose ([#259](https://github.com/Les-Sherpas/overlord/issues/259)) ([0638a00](https://github.com/Les-Sherpas/overlord/commit/0638a000b4e150eb63a3218844f3840a32f27594))
* **server:** Mimic's hub 1.16.0, and overlord-stack files the OAuth-shaped keys it mints ([#264](https://github.com/Les-Sherpas/overlord/issues/264)) ([e4c4833](https://github.com/Les-Sherpas/overlord/commit/e4c4833df1d5b08da1fb5a69316d2e1c9a90a561))

## [13.2.0](https://github.com/Les-Sherpas/overlord/compare/v13.1.0...v13.2.0) (2026-12-17)


### Features

* **release:** overlord-server as a linux/amd64 + linux/arm64 index ([#255](https://github.com/Les-Sherpas/overlord/issues/255)) ([16ab197](https://github.com/Les-Sherpas/overlord/commit/16ab19757eee567262680c5f348e9672ef484525))
* **settings:** regroup Settings into Proposal A's 14 groups ([#251](https://github.com/Les-Sherpas/overlord/issues/251)) ([243bd23](https://github.com/Les-Sherpas/overlord/commit/243bd23304a74c0e27ac6b2ec6f3ae4365d00b22))


### Bug Fixes

* **artifacts:** an ended or archived artifact scrolls in the viewer ([#256](https://github.com/Les-Sherpas/overlord/issues/256)) ([bcd6a6d](https://github.com/Les-Sherpas/overlord/commit/bcd6a6da07f9abfa1c0c1bd54146e7e2f0a35e25))

## [13.1.0](https://github.com/Les-Sherpas/overlord/compare/v13.0.0...v13.1.0) (2026-12-17)


### Features

* **plugins:** écluse's queues for plugins (ecluse.read, contract 1.7) ([#250](https://github.com/Les-Sherpas/overlord/issues/250)) ([ec2001f](https://github.com/Les-Sherpas/overlord/commit/ec2001f535115db1e224041ef34065f2d39c6951))
* **schedules:** user schedules, agent schedule tools and a reworked Schedules page ([#252](https://github.com/Les-Sherpas/overlord/issues/252)) ([f3c0b14](https://github.com/Les-Sherpas/overlord/commit/f3c0b141f35c55dba2e2998717d9ba2cd595637a))


### Bug Fixes

* **dashboard:** grid keeps drag and resize in a narrow dock ([#247](https://github.com/Les-Sherpas/overlord/issues/247)) ([b8bf9ea](https://github.com/Les-Sherpas/overlord/commit/b8bf9eae94b67a93d6eb1bbd02624b86ebf9e990))
* **ecluse:** a PR rebased onto main is no longer ejected for a conflict main doesn't have ([#253](https://github.com/Les-Sherpas/overlord/issues/253)) ([84e888f](https://github.com/Les-Sherpas/overlord/commit/84e888f74276c1403fdf62f3fe029d312c960a95))
* **nodes:** tell a failed node move once per target and detail, not per reconnect ([#254](https://github.com/Les-Sherpas/overlord/issues/254)) ([774f904](https://github.com/Les-Sherpas/overlord/commit/774f9046afd9cb20ebff1fc741056f956345e624))

## [13.0.0](https://github.com/Les-Sherpas/overlord/compare/v12.3.0...v13.0.0) (2026-12-16)


### ⚠ BREAKING CHANGES

* **server:** remove session isolation ([#244](https://github.com/Les-Sherpas/overlord/issues/244))
* **release:** no macOS release assets, Overlord.app or Homebrew cask; the CLI flags, settings and API routes above are removed.

### Features

* **release:** no macOS build, no native Mac install ([#230](https://github.com/Les-Sherpas/overlord/issues/230)) ([9e44fce](https://github.com/Les-Sherpas/overlord/commit/9e44fcef8d41d935ab4a2266efca93837787c4c5))
* **server:** remove session isolation ([#244](https://github.com/Les-Sherpas/overlord/issues/244)) ([dba4f8b](https://github.com/Les-Sherpas/overlord/commit/dba4f8b49a01e296706c2526f8822f7d4ccbdbe5))
* **web:** interface text size, a Reading setting apart from the chat's ([#243](https://github.com/Les-Sherpas/overlord/issues/243)) ([b311523](https://github.com/Les-Sherpas/overlord/commit/b31152391b769e3f314569556101def25f774691))


### Bug Fixes

* **guard:** let a script that moves HOME for a child, with no git or gh, through ([#242](https://github.com/Les-Sherpas/overlord/issues/242)) ([ec4cb90](https://github.com/Les-Sherpas/overlord/commit/ec4cb90e138b330ed9d542dd309e593ee9647861))

## [12.3.0](https://github.com/Les-Sherpas/overlord/compare/v12.2.0...v12.3.0) (2026-12-16)


### Features

* **dashboard:** Chantiers card, a markdown checklist ticked from the dock ([#237](https://github.com/Les-Sherpas/overlord/issues/237)) ([8904583](https://github.com/Les-Sherpas/overlord/commit/8904583b7a29bbe18068efd8fd5cd5c2daae30ee))
* **ecluse:** run on the shared GKE cluster, with the phase 0 measurements ([#235](https://github.com/Les-Sherpas/overlord/issues/235)) ([780674e](https://github.com/Les-Sherpas/overlord/commit/780674eac151a409f9dc741f9299a564c7690549))
* **messages:** one Messages page for the todos and the scouted messages, with a Needs reply filter ([#239](https://github.com/Les-Sherpas/overlord/issues/239)) ([31c5f49](https://github.com/Les-Sherpas/overlord/commit/31c5f49ccfa08f65da09bbe39cb47ee4a3931143))
* **plugins:** large card size and a row Cite for plugin screens ([#232](https://github.com/Les-Sherpas/overlord/issues/232)) ([67a9051](https://github.com/Les-Sherpas/overlord/commit/67a9051ba4e0911ba414199ecf96deac05693f33))
* **web:** every font size 15% larger, the composer set at the chat's size ([#240](https://github.com/Les-Sherpas/overlord/issues/240)) ([45c11f5](https://github.com/Les-Sherpas/overlord/commit/45c11f53ab55a0f225a99f1e77ccb5b43836f965))


### Bug Fixes

* **server:** omp 19.6.0-spare.2 (shared-group daemon for session isolation) ([#241](https://github.com/Les-Sherpas/overlord/issues/241)) ([7d2f2de](https://github.com/Les-Sherpas/overlord/commit/7d2f2dec311eed6fdaa48494667c49135255b3b0))
* **stack:** cosign verify gets the docker login's credentials under systemd ([#238](https://github.com/Les-Sherpas/overlord/issues/238)) ([7576807](https://github.com/Les-Sherpas/overlord/commit/75768070930fbaab70311468f71cce49ec1c0f57))

## [12.2.0](https://github.com/Les-Sherpas/overlord/compare/v12.1.0...v12.2.0) (2026-12-16)


### Features

* **dashboard:** draggable, resizable card grid ([#234](https://github.com/Les-Sherpas/overlord/issues/234)) ([ef73caa](https://github.com/Les-Sherpas/overlord/commit/ef73caa3e7b91f880188b793e7a42f0af1026a71))
* **lavish:** a published artifact opens in the Overlord window already open ([#175](https://github.com/Les-Sherpas/overlord/issues/175)) ([fadb7de](https://github.com/Les-Sherpas/overlord/commit/fadb7de78d0f17e7b2fcd46a49a3afd58c96b2cd))
* **merge:** écluse, the merge queue, and an overlord lane that hands a repo's merges to it ([#227](https://github.com/Les-Sherpas/overlord/issues/227)) ([2d03d63](https://github.com/Les-Sherpas/overlord/commit/2d03d63ebb32544c5c24e96d50d34fcfd14a0fd7))
* **plugins:** lint refuses an unknown subscribe topic ([#231](https://github.com/Les-Sherpas/overlord/issues/231)) ([ac4f0af](https://github.com/Les-Sherpas/overlord/commit/ac4f0afaf8ef0205ba56bb1bf2a036c953429dbc))
* **settings:** GitHub token source and capability TTL apply without restart ([#228](https://github.com/Les-Sherpas/overlord/issues/228)) ([bb37dbe](https://github.com/Les-Sherpas/overlord/commit/bb37dbe6acedd612bdf5d97a75eb6716150ebfbb))


### Bug Fixes

* **vault:** a grant naming its items by ref covers those items ([#226](https://github.com/Les-Sherpas/overlord/issues/226)) ([8025cdc](https://github.com/Les-Sherpas/overlord/commit/8025cdc747b8ef2bcb243ce13883c48159dbb870))
* **web:** one button family for the page head's Terminal, Questions and dock buttons ([#233](https://github.com/Les-Sherpas/overlord/issues/233)) ([ba21b78](https://github.com/Les-Sherpas/overlord/commit/ba21b782254b73ec91b7cff4b8aa0f2998348638))

## [12.1.0](https://github.com/Les-Sherpas/overlord/compare/v12.0.0...v12.1.0) (2026-12-16)


### Features

* **chat:** Enter queues during a turn, Ctrl/⌘+Enter steers ([#224](https://github.com/Les-Sherpas/overlord/issues/224)) ([fdb42d0](https://github.com/Les-Sherpas/overlord/commit/fdb42d02a7cb2cf6001304719ff7bdadf350c864))


### Bug Fixes

* **server:** Upgrade now on a compose-stack server hands the release to the host ([#223](https://github.com/Les-Sherpas/overlord/issues/223)) ([c3bd47a](https://github.com/Les-Sherpas/overlord/commit/c3bd47a9c22a899bd711836e56c46a361be31b32))

## [12.0.0](https://github.com/Les-Sherpas/overlord/compare/v11.0.0...v12.0.0) (2026-12-16)


### ⚠ BREAKING CHANGES

* **dashboard:** the dock's Brief tab is now the Dashboard (a stored Brief tab reads as the Dashboard); plugin contract 1.5 adds screen `card` and the `init` frame's `surface`
* **keep-in-mind:** the sweeper role, its settings and schedule, `pin resolve`, the `keepKind` pin option and the pin fields `keep_kind`, `evidence`, `resolved_by` are gone; close a note with `pin done`, or let its `until` or expiry end it.

### Features

* **auth:** a Web application Google client returns to the web origin, no paste ([#214](https://github.com/Les-Sherpas/overlord/issues/214)) ([559a674](https://github.com/Les-Sherpas/overlord/commit/559a6744efbe4b69f63ecf29c864cad01bd9dcbc))
* **chat:** only the queue and steering messages sit above the composer ([#215](https://github.com/Les-Sherpas/overlord/issues/215)) ([f0e4791](https://github.com/Les-Sherpas/overlord/commit/f0e4791ff5d8759b55ecdc1e093a4cf44a3d7fb4))
* **dashboard:** a Dashboard of cards replaces Keep in mind; questions move to a head button ([#220](https://github.com/Les-Sherpas/overlord/issues/220)) ([427c716](https://github.com/Les-Sherpas/overlord/commit/427c716c993860571df4cf267e3021a002670da2))
* **keep-in-mind:** remove the sweeper ([#216](https://github.com/Les-Sherpas/overlord/issues/216)) ([dfc4b37](https://github.com/Les-Sherpas/overlord/commit/dfc4b37629c4875a84b8d61598367008de807a77))
* **migrations:** migration 110 removes the sweeper's rows, tables, settings and pin columns ([#216](https://github.com/Les-Sherpas/overlord/issues/216)) ([dfc4b37](https://github.com/Les-Sherpas/overlord/commit/dfc4b37629c4875a84b8d61598367008de807a77))
* **panel:** Messages page, the inbound messages waiting on a reply ([#197](https://github.com/Les-Sherpas/overlord/issues/197)) ([2203a1b](https://github.com/Les-Sherpas/overlord/commit/2203a1b010ae2c8366a796864ab0fbadb40dabf8))
* **plugins:** agents write, check and revise plugins from chat, and show cards ([#205](https://github.com/Les-Sherpas/overlord/issues/205)) ([e897569](https://github.com/Les-Sherpas/overlord/commit/e89756911f136dbe18a2295a9d011930f2401596))
* **server:** guide the first Claude account on a compose stack ([#211](https://github.com/Les-Sherpas/overlord/issues/211)) ([57ea814](https://github.com/Les-Sherpas/overlord/commit/57ea814b5cec1368ea37dac4d39fcc971a98820e))
* **stack:** personal plugin workspace writable by sessions (overlord-agents, setgid) ([#213](https://github.com/Les-Sherpas/overlord/issues/213)) ([0787fe7](https://github.com/Les-Sherpas/overlord/commit/0787fe74699ba90bb97ba7139e30544b45c3893d))


### Bug Fixes

* **ci:** read main's post-merge CI again (history query missing a brace) ([#218](https://github.com/Les-Sherpas/overlord/issues/218)) ([9717b5d](https://github.com/Les-Sherpas/overlord/commit/9717b5db14180da63ae121787684e39c4e271b8b))
* **isolation:** sessions share workspace dirs and the agent mesh token; pool 0 runs git itself ([#219](https://github.com/Les-Sherpas/overlord/issues/219)) ([005fda4](https://github.com/Les-Sherpas/overlord/commit/005fda4ec7ca859468e6e20e12e3e66923f284cb))
* **omp:** keep group access on the shared agent dir under isolation ([#210](https://github.com/Les-Sherpas/overlord/issues/210)) ([c57c5b0](https://github.com/Les-Sherpas/overlord/commit/c57c5b06c5fe8c2bb2aaa97d7e1949d6a7c27993))
* **settings:** list github.user and reviewers.queue-minutes in config get ([#217](https://github.com/Les-Sherpas/overlord/issues/217)) ([4991bf7](https://github.com/Les-Sherpas/overlord/commit/4991bf7222d9e2bb8c57005d7d7a45d4d6af7293))

## [11.0.0](https://github.com/Les-Sherpas/overlord/compare/v10.22.1...v11.0.0) (2026-12-15)


### ⚠ BREAKING CHANGES

* **auth:** Google sign-in needs this install's own OAuth client: add `OVERLORD_GOOGLE_CLIENT_ID` and `OVERLORD_GOOGLE_CLIENT_SECRET` (a Desktop app client) to overlordd.json.
* **auth:** sign in with Google OIDC, removing passkeys ([#203](https://github.com/Les-Sherpas/overlord/issues/203))

### Features

* **auth:** sign in with Google OIDC, removing passkeys ([#203](https://github.com/Les-Sherpas/overlord/issues/203)) ([6b72401](https://github.com/Les-Sherpas/overlord/commit/6b724011b41a2c5ddf9ebda75e0579257ba1f99e))
* **auth:** the real shared Google client's constants ([#206](https://github.com/Les-Sherpas/overlord/issues/206)) ([c20e776](https://github.com/Les-Sherpas/overlord/commit/c20e776c05049a560000a462d98b9258bc0239b1))
* **merge:** `github.user`, the only account a land merges as past a base branch policy ([#204](https://github.com/Les-Sherpas/overlord/issues/204)) ([7a07242](https://github.com/Les-Sherpas/overlord/commit/7a07242bb1b1c0f14c8f62609253f5158e884101))
* **node:** run a Mac node as a Linux container with a Touch ID helper ([#196](https://github.com/Les-Sherpas/overlord/issues/196)) ([feb01cb](https://github.com/Les-Sherpas/overlord/commit/feb01cbb01a03fac6f4b723b83c6be622d412b4f))
* **nodes:** run the central's commands on a node with no prompt there, per node ([#194](https://github.com/Les-Sherpas/overlord/issues/194)) ([080c00d](https://github.com/Les-Sherpas/overlord/commit/080c00d2215ae38efd272938eaf294619b621651))


### Bug Fixes

* **auth:** Google sign-in uses each install's own OAuth client ([#209](https://github.com/Les-Sherpas/overlord/issues/209)) ([bbc9106](https://github.com/Les-Sherpas/overlord/commit/bbc9106e7c93e6a452695041015234e25c095d53))
* **auth:** no shipped Google OAuth client, each install sets its own ([#209](https://github.com/Les-Sherpas/overlord/issues/209)) ([bbc9106](https://github.com/Les-Sherpas/overlord/commit/bbc9106e7c93e6a452695041015234e25c095d53))
* **browser,merge:** forget disposed browser contexts, resolve the App key's state dir like overlordd, push lines on the head ticket ([#202](https://github.com/Les-Sherpas/overlord/issues/202)) ([4a29694](https://github.com/Les-Sherpas/overlord/commit/4a2969439f03f9a17d7329e1a8e27ea3d65efcd2))
* **footprint:** look up a directory's repository outside the lock and retry a missing one ([#201](https://github.com/Les-Sherpas/overlord/issues/201)) ([6a8ed0a](https://github.com/Les-Sherpas/overlord/commit/6a8ed0a759cce87db1b46899a6bb94745754280f))
* **guard:** merge admin ask and merge push ask raise no approval where the ladder gives no yes ([#204](https://github.com/Les-Sherpas/overlord/issues/204)) ([7a07242](https://github.com/Les-Sherpas/overlord/commit/7a07242bb1b1c0f14c8f62609253f5158e884101))
* **merge:** land a policy-blocked pull request only as the host's own user, never the App ([#204](https://github.com/Les-Sherpas/overlord/issues/204)) ([7a07242](https://github.com/Les-Sherpas/overlord/commit/7a07242bb1b1c0f14c8f62609253f5158e884101))
* **server:** enter a service's directory after dropping to its user ([#207](https://github.com/Les-Sherpas/overlord/issues/207)) ([2290164](https://github.com/Les-Sherpas/overlord/commit/229016494ce4d26308db80d311ed6b130fe42e49))
* **upgrade:** point the Vigie job at the pinned link and reload it ([#195](https://github.com/Les-Sherpas/overlord/issues/195)) ([f9efd53](https://github.com/Les-Sherpas/overlord/commit/f9efd539cafc43a0160a728eb0f0ba0a8c5f02d5))

## [10.22.1](https://github.com/Les-Sherpas/overlord/compare/v10.22.0...v10.22.1) (2026-12-15)


### Bug Fixes

* **build:** overlord compiles on macOS again ([#190](https://github.com/Les-Sherpas/overlord/issues/190)) ([4556f87](https://github.com/Les-Sherpas/overlord/commit/4556f874503812edd3eab3da87ffd09f70401872))
* **guard:** a commit or push where no checkout is yet is not refused ([#188](https://github.com/Les-Sherpas/overlord/issues/188)) ([c4e1417](https://github.com/Les-Sherpas/overlord/commit/c4e14171a265a438247b547155a01ef905322c7a))

## [10.22.0](https://github.com/Les-Sherpas/overlord/compare/v10.21.0...v10.22.0) (2026-12-15)


### Features

* **browser:** server Chrome that sessions drive, with a live view and takeover ([#168](https://github.com/Les-Sherpas/overlord/issues/168)) ([f713d0c](https://github.com/Les-Sherpas/overlord/commit/f713d0c7c3423cfee7560afca2facc3f0e9723fa))
* **github:** overlordd calls GitHub as its own App ([#164](https://github.com/Les-Sherpas/overlord/issues/164)) ([ed0b51c](https://github.com/Les-Sherpas/overlord/commit/ed0b51cee810f5cd9bde67f90acf2fda66408ae4))
* **guard:** secret scan lets values already in the base file through ([#167](https://github.com/Les-Sherpas/overlord/issues/167)) ([866ab99](https://github.com/Les-Sherpas/overlord/commit/866ab99adf757e713f2f4ed696a0ce19a9d9e5d3))
* **release:** apt.sherpas.com published from GitHub Actions ([#180](https://github.com/Les-Sherpas/overlord/issues/180)) ([6c1618f](https://github.com/Les-Sherpas/overlord/commit/6c1618fd46cfa5659e18ba39e954e3ecf45d23fe))
* **release:** server images built, pushed and signed on GitHub Actions ([#177](https://github.com/Les-Sherpas/overlord/issues/177)) ([57255ba](https://github.com/Les-Sherpas/overlord/commit/57255bab15cefc5b2fea0e38989ac16d2500ebfc))
* **vault:** short, plain Touch ID prompt for a vault grant ([#162](https://github.com/Les-Sherpas/overlord/issues/162)) ([970146b](https://github.com/Les-Sherpas/overlord/commit/970146b099c87fea3f3135490548e931bd65b8df))
* **web:** the main session's chat is never covered (rule one) ([#179](https://github.com/Les-Sherpas/overlord/issues/179)) ([32eea94](https://github.com/Les-Sherpas/overlord/commit/32eea94226bb250bce53e066a1b1affdab215b11))


### Bug Fixes

* **ci-main:** ticket a red restart whose checks name no attempt ([#184](https://github.com/Les-Sherpas/overlord/issues/184)) ([5f95596](https://github.com/Les-Sherpas/overlord/commit/5f955966e80d356c57fe4c8a1ff5b20c154d87d7))
* **ci:** a STALE check reads pending in the main-CI watch too ([#178](https://github.com/Les-Sherpas/overlord/issues/178)) ([2a50bcd](https://github.com/Les-Sherpas/overlord/commit/2a50bcd1c86cbc875d0667f295cb0d7d820b4732))
* **guard:** a repeated or glued `-c`/`--run` given to su, runuser, script, mise or nix-shell is read as the one they run ([#166](https://github.com/Les-Sherpas/overlord/issues/166)) ([a38bc06](https://github.com/Les-Sherpas/overlord/commit/a38bc06119710a23971afd886db4614526af005f))
* **guard:** alias definitions spend no push yes; wrappers read their last -c ([#166](https://github.com/Les-Sherpas/overlord/issues/166)) ([a38bc06](https://github.com/Les-Sherpas/overlord/commit/a38bc06119710a23971afd886db4614526af005f))
* **macos:** first install refuses a release whose signature does not verify ([#182](https://github.com/Les-Sherpas/overlord/issues/182)) ([dee4704](https://github.com/Les-Sherpas/overlord/commit/dee47040d892e48b3f5283c682f711fe0c5b201a))
* **merge:** a cancelled CI run is no check failure ([#174](https://github.com/Les-Sherpas/overlord/issues/174)) ([644787a](https://github.com/Les-Sherpas/overlord/commit/644787aad79ed370b1a4a4c27fb479f36cee4908))
* **release:** notarise Overlord.app on every release, no skip path ([#172](https://github.com/Les-Sherpas/overlord/issues/172)) ([b3fc1b4](https://github.com/Les-Sherpas/overlord/commit/b3fc1b444bcded130c672a08af0c6c8e06f89315))
* **stack:** renumber-accounts skips container storage; migration plan fixes ([#185](https://github.com/Les-Sherpas/overlord/issues/185)) ([f4c8aa4](https://github.com/Les-Sherpas/overlord/commit/f4c8aa445bb60dc269b0b3c6222cf12901a8c649))
* **upgrade:** verify the release signature on Mac upgrades and fence CI logs as untrusted ([#181](https://github.com/Les-Sherpas/overlord/issues/181)) ([b93b042](https://github.com/Les-Sherpas/overlord/commit/b93b0421fc91e52690dd16b5e855e04388439bbc))
* **vault:** a grant whose 1Password session expired is never handed back ([#173](https://github.com/Les-Sherpas/overlord/issues/173)) ([9cf2ff5](https://github.com/Les-Sherpas/overlord/commit/9cf2ff54ec93fa90988f7b8e1f5f9c931aebe0ed))
* **web,processes:** clipboard failure notice, runner output after done, settings prefetch ([#187](https://github.com/Les-Sherpas/overlord/issues/187)) ([8d34de4](https://github.com/Les-Sherpas/overlord/commit/8d34de40c78895767aac0389a6881cf0b2945cda))

## [10.21.0](https://github.com/Les-Sherpas/overlord/compare/v10.20.0...v10.21.0) (2026-12-15)


### Features

* **github:** sessions get GitHub tokens from overlordd (`POST /api/github/token`, `overlord git-credential`, a `gh` shim) ([#149](https://github.com/Les-Sherpas/overlord/issues/149)) ([2b5eb64](https://github.com/Les-Sherpas/overlord/commit/2b5eb6471382515a8890d70bc554116f9dcc2558))
* **github:** sessions get per-repository GitHub App tokens ([#160](https://github.com/Les-Sherpas/overlord/issues/160)) ([6876fa0](https://github.com/Les-Sherpas/overlord/commit/6876fa027018df2aa75134a4f520a026e0b83563))
* **isolation:** sessions run as their own Unix users ([#149](https://github.com/Les-Sherpas/overlord/issues/149)) ([2b5eb64](https://github.com/Les-Sherpas/overlord/commit/2b5eb6471382515a8890d70bc554116f9dcc2558))
* **isolation:** with_credentials runs as the calling session's Unix user under isolation ([#149](https://github.com/Les-Sherpas/overlord/issues/149)) ([2b5eb64](https://github.com/Les-Sherpas/overlord/commit/2b5eb6471382515a8890d70bc554116f9dcc2558))
* **merge:** merge.ignored-checks is empty by default (it was `pr / macos`) ([#163](https://github.com/Les-Sherpas/overlord/issues/163)) ([f684fba](https://github.com/Les-Sherpas/overlord/commit/f684fba574a9800bf8a2e423a0bccf4bd1fa11de))
* **node:** harden node exec, approvals, vault grants, node releases and the uplink ([#148](https://github.com/Les-Sherpas/overlord/issues/148)) ([888c0a6](https://github.com/Les-Sherpas/overlord/commit/888c0a6d19f01c06febce42629fffb961cbef508))
* **security:** API scopes, per-role MCP defaults, user approvals, untrusted notices ([#150](https://github.com/Les-Sherpas/overlord/issues/150)) ([5e6cb80](https://github.com/Les-Sherpas/overlord/commit/5e6cb8059fd3ea4ab027a495f31d35a5cb9104f5))
* **server:** run an Overlord server as an uncapped compose stack ([#165](https://github.com/Les-Sherpas/overlord/issues/165)) ([cc5ec55](https://github.com/Les-Sherpas/overlord/commit/cc5ec55c407e81cfc1c7fd5fb8f83ca37c1e7863))


### Bug Fixes

* **ci-main:** a main run that a newer push cancelled is no longer reported red ([#163](https://github.com/Les-Sherpas/overlord/issues/163)) ([f684fba](https://github.com/Les-Sherpas/overlord/commit/f684fba574a9800bf8a2e423a0bccf4bd1fa11de))
* **credentials:** refuse output transforms behind shell options and += assignments ([#157](https://github.com/Les-Sherpas/overlord/issues/157)) ([76e980a](https://github.com/Les-Sherpas/overlord/commit/76e980ac960277b1374193952aea6db62fc00131))
* **guard:** close the security study's guard gaps for non-main sessions ([#147](https://github.com/Les-Sherpas/overlord/issues/147)) ([061a0d4](https://github.com/Les-Sherpas/overlord/commit/061a0d4aa298824c74f6328facd7f362608860b1))
* **guard:** guard launches never spends a push yes ([#156](https://github.com/Les-Sherpas/overlord/issues/156)) ([2de1ea6](https://github.com/Les-Sherpas/overlord/commit/2de1ea688f0234c276588594a79b240d4d77edab))
* **guard:** refuse a scratch push after a nested shell repointed the remote ([#155](https://github.com/Les-Sherpas/overlord/issues/155)) ([c4ae00e](https://github.com/Les-Sherpas/overlord/commit/c4ae00e47150b1084691288c01f82498dd74acca))
* **guard:** secret scan of a push skips what a remote already holds ([#161](https://github.com/Les-Sherpas/overlord/issues/161)) ([4d077d3](https://github.com/Les-Sherpas/overlord/commit/4d077d3819986f467b07281f8032d83dff5d07b6))
* **guard:** workers can no longer reach GitHub admin endpoints, MCP delivery tools, git hooks/config, opaque scripts, or run when the guard checker is down ([#147](https://github.com/Les-Sherpas/overlord/issues/147)) ([061a0d4](https://github.com/Les-Sherpas/overlord/commit/061a0d4aa298824c74f6328facd7f362608860b1))
* **lavish:** override cross-spawn to 7.1.2 (ReDoS) ([#146](https://github.com/Les-Sherpas/overlord/issues/146)) ([602a69e](https://github.com/Les-Sherpas/overlord/commit/602a69e3db5a6b4c25a1d66f37fe3afc7b471b5c))
* **node:** a session moved back to the central keeps its overlord MCP tools ([#141](https://github.com/Les-Sherpas/overlord/issues/141)) ([8c57735](https://github.com/Les-Sherpas/overlord/commit/8c5773560aacdf48be5b7278866cc9cf66b1d2e6))
* **quality:** six minor behaviour bugs from round 3 ([#169](https://github.com/Les-Sherpas/overlord/issues/169)) ([99c868d](https://github.com/Les-Sherpas/overlord/commit/99c868dcc550b02c54f4c451b3d949e667ad5860))
* **release:** Developer ID sign Overlord.app, attest provenance, audit Rust deps, confine release secrets ([#142](https://github.com/Les-Sherpas/overlord/issues/142)) ([c48228d](https://github.com/Les-Sherpas/overlord/commit/c48228d52e8e2232054a334868269c1764df930e))
* **release:** Overlord.app is Developer ID signed (notarised once the notary key is set); release files carry build provenance ([#142](https://github.com/Les-Sherpas/overlord/issues/142)) ([c48228d](https://github.com/Les-Sherpas/overlord/commit/c48228d52e8e2232054a334868269c1764df930e))
* **sweeper:** a resolved note on an unassigned ticket no longer stops the broadcast ([#154](https://github.com/Les-Sherpas/overlord/issues/154)) ([cff76ef](https://github.com/Les-Sherpas/overlord/commit/cff76efccfeac7c74724e690c88ffc4f037a62be))

## [10.20.0](https://github.com/Les-Sherpas/overlord/compare/v10.19.0...v10.20.0) (2026-12-14)


### Features

* **node:** node_exec goes through the session guard ([#138](https://github.com/Les-Sherpas/overlord/issues/138)) ([89a0c2a](https://github.com/Les-Sherpas/overlord/commit/89a0c2a8513b54d4322cf7657847d3a7027ebfd8))
* **tasks:** the Status column leads with the fact that matters now ([#137](https://github.com/Les-Sherpas/overlord/issues/137)) ([eaa628d](https://github.com/Les-Sherpas/overlord/commit/eaa628dd62bb755c6e876ad164fe835e5bf19889))


### Bug Fixes

* **chat:** the transcript keeps following its end until the user scrolls away ([#132](https://github.com/Les-Sherpas/overlord/issues/132)) ([db740be](https://github.com/Les-Sherpas/overlord/commit/db740be43d4f5d5f76ad5f8fc5a1248c0c3c3ab4))
* **guard:** vault-habit refuses setting a vault session variable ([#139](https://github.com/Les-Sherpas/overlord/issues/139)) ([8f6d9ae](https://github.com/Les-Sherpas/overlord/commit/8f6d9ae4940b91a2dab1198833516a45ced07241))
* **node:** a node session's messages reach the main session ([#140](https://github.com/Les-Sherpas/overlord/issues/140)) ([9830378](https://github.com/Les-Sherpas/overlord/commit/983037809db54d7516762db192f63c98aa2d479d))
* **vault:** portable base64 in binary-value test, macOS gate on shell-running code ([#133](https://github.com/Les-Sherpas/overlord/issues/133)) ([08d4584](https://github.com/Les-Sherpas/overlord/commit/08d45844ab2b8432671f9021ecef0bf62e120a23))

## [10.19.0](https://github.com/Les-Sherpas/overlord/compare/v10.18.0...v10.19.0) (2026-12-14)


### Features

* **chat:** minimap fills its column on long conversations ([#121](https://github.com/Les-Sherpas/overlord/issues/121)) ([75adb06](https://github.com/Les-Sherpas/overlord/commit/75adb06d2d5c55552a5c7c8dec7a5c160fff6083))
* **db:** migration 106 stores check times and recent passed durations (check_durations) ([#122](https://github.com/Les-Sherpas/overlord/issues/122)) ([50a4a53](https://github.com/Les-Sherpas/overlord/commit/50a4a53f00e5d2adcca840aaecb552583e24c234))
* **nodes:** every node follows its central's release ([#128](https://github.com/Les-Sherpas/overlord/issues/128)) ([c485af4](https://github.com/Les-Sherpas/overlord/commit/c485af44c4c26d485e11d847dba85465d5a685e2))
* **release:** sign the vault helper with the Les Sherpas Developer ID ([#125](https://github.com/Les-Sherpas/overlord/issues/125)) ([3edd080](https://github.com/Les-Sherpas/overlord/commit/3edd0808b0a2c2af926227a40f43e2b90923cfba))
* **tasks:** animated CI progress in the task row and ticket panel ([#122](https://github.com/Les-Sherpas/overlord/issues/122)) ([50a4a53](https://github.com/Les-Sherpas/overlord/commit/50a4a53f00e5d2adcca840aaecb552583e24c234))


### Bug Fixes

* **ci:** release-gates runs when cut is skipped ([#130](https://github.com/Les-Sherpas/overlord/issues/130)) ([c45e3c7](https://github.com/Les-Sherpas/overlord/commit/c45e3c7afe4fc54b0dcfdeb653dbade9384df5a7))
* **vault:** refs with spaces, OTP codes, binary values and the default cwd of with_credentials ([#126](https://github.com/Les-Sherpas/overlord/issues/126)) ([f75a008](https://github.com/Les-Sherpas/overlord/commit/f75a00829d999b2a0ec4f19329a22aa67762836d))

## [10.18.0](https://github.com/Les-Sherpas/overlord/compare/v10.17.0...v10.18.0) (2026-12-14)


### Features

* **nodes:** overlord-node/1 gains the `vault` and `vault_result` frames and `load.capabilities`/`load.grants` ([#117](https://github.com/Les-Sherpas/overlord/issues/117)) ([20b1328](https://github.com/Les-Sherpas/overlord/commit/20b1328b3e4b87ce9d7463fb2bac4f96547fb61f))
* **vault:** agents get node-held 1Password and Bitwarden grants approved with Touch ID ([#117](https://github.com/Les-Sherpas/overlord/issues/117)) ([20b1328](https://github.com/Les-Sherpas/overlord/commit/20b1328b3e4b87ce9d7463fb2bac4f96547fb61f))


### Bug Fixes

* **asks:** a newer ask supersedes the session's open ones ([#118](https://github.com/Les-Sherpas/overlord/issues/118)) ([c08a25c](https://github.com/Les-Sherpas/overlord/commit/c08a25c5c70b2537524c2e50851e15a59bba1f76))
* **db:** migration 105 admits the `superseded` ask state ([#118](https://github.com/Les-Sherpas/overlord/issues/118)) ([c08a25c](https://github.com/Les-Sherpas/overlord/commit/c08a25c5c70b2537524c2e50851e15a59bba1f76))

## [10.17.0](https://github.com/Les-Sherpas/overlord/compare/v10.16.0...v10.17.0) (2026-12-14)


### Features

* **merge:** delta reviews, a green gate, and call-time renumbers of colliding migrations ([#107](https://github.com/Les-Sherpas/overlord/issues/107)) ([3e238a9](https://github.com/Les-Sherpas/overlord/commit/3e238a9e8d04ea0dee683cc57385856de06569e3))
* **merge:** the orchestrator renumbers colliding migrations at call time ([#106](https://github.com/Les-Sherpas/overlord/issues/106)) ([3e238a9](https://github.com/Les-Sherpas/overlord/commit/3e238a9e8d04ea0dee683cc57385856de06569e3))
* **merge:** the orchestrator renumbers colliding migrations at call time; no worker renumbers by hand ([#107](https://github.com/Les-Sherpas/overlord/issues/107)) ([3e238a9](https://github.com/Les-Sherpas/overlord/commit/3e238a9e8d04ea0dee683cc57385856de06569e3))
* **nodes:** run a command on a node directly with node_exec ([#111](https://github.com/Les-Sherpas/overlord/issues/111)) ([cfe73bc](https://github.com/Les-Sherpas/overlord/commit/cfe73bc9dc542a17a09ab8c9efc6bda9b180e347))
* **review:** a new head after an approval gets a delta review, and a review is asked only on a green head ([#107](https://github.com/Les-Sherpas/overlord/issues/107)) ([3e238a9](https://github.com/Les-Sherpas/overlord/commit/3e238a9e8d04ea0dee683cc57385856de06569e3))
* **review:** a push after an approval gets a delta review of what changed since it, and a review goes out only once the head's checks are green (migration step 104) ([#105](https://github.com/Les-Sherpas/overlord/issues/105)) ([3e238a9](https://github.com/Les-Sherpas/overlord/commit/3e238a9e8d04ea0dee683cc57385856de06569e3))
* **review:** delta review after an approval, and review only green heads ([#105](https://github.com/Les-Sherpas/overlord/issues/105)) ([3e238a9](https://github.com/Les-Sherpas/overlord/commit/3e238a9e8d04ea0dee683cc57385856de06569e3))
* **sessions:** hibernate idle sessions and trim their build output ([#108](https://github.com/Les-Sherpas/overlord/issues/108)) ([221e07e](https://github.com/Les-Sherpas/overlord/commit/221e07e35d902666c16329a0ec2fb3d8b684deaf))


### Bug Fixes

* **guard:** a push with git config handed in by `-c`, `--config-env`, `--git-dir` or a `GIT_CONFIG_*`/`GIT_DIR` variable is refused ([#113](https://github.com/Les-Sherpas/overlord/issues/113)) ([6877c64](https://github.com/Les-Sherpas/overlord/commit/6877c644291a72ff063701e94f9963f1ec2f8dc3))
* **guard:** refuse eval code that sets git config variables for the git it spawns ([#114](https://github.com/Les-Sherpas/overlord/issues/114)) ([c0ba697](https://github.com/Les-Sherpas/overlord/commit/c0ba697d28b210d52a6bcf3406cabef00a36eb3e))
* **guard:** security: orchestrator push reads remote config and refuses tags ([#112](https://github.com/Les-Sherpas/overlord/issues/112)) ([b4a1554](https://github.com/Les-Sherpas/overlord/commit/b4a15545fc3ee452acf07c12e32fe6f3e3f058c8))
* **guard:** security: refuse a push with env- or command-line-injected git config ([#113](https://github.com/Les-Sherpas/overlord/issues/113)) ([6877c64](https://github.com/Les-Sherpas/overlord/commit/6877c644291a72ff063701e94f9963f1ec2f8dc3))
* **merge:** attach the pull request of a slot a train carried before it existed ([#109](https://github.com/Les-Sherpas/overlord/issues/109)) ([2757f94](https://github.com/Les-Sherpas/overlord/commit/2757f94f4a0f015649f5051914e1127b8bd5c99b))
* **nodes:** show a node session's conversation, state and progress in the panel ([#116](https://github.com/Les-Sherpas/overlord/issues/116)) ([cfff17c](https://github.com/Les-Sherpas/overlord/commit/cfff17cc2669e6db620e37bba2b1704b6eab99fb))
* **settings:** a Vigie setting saved in Settings is written to Vigie ([#115](https://github.com/Les-Sherpas/overlord/issues/115)) ([a07979e](https://github.com/Les-Sherpas/overlord/commit/a07979e8e13689d331cf830d13e6f986f4754f15))

## [10.16.0](https://github.com/Les-Sherpas/overlord/compare/v10.15.1...v10.16.0) (2026-12-14)


### Features

* **chat:** keep earlier messages loaded across session switches and reloads ([#103](https://github.com/Les-Sherpas/overlord/issues/103)) ([1db37fb](https://github.com/Les-Sherpas/overlord/commit/1db37fb016638654beb745d4735bddd9bfd2e1bb))

## [10.15.1](https://github.com/Les-Sherpas/overlord/compare/v10.15.0...v10.15.1) (2026-12-14)


### Bug Fixes

* **ci:** the apt job mints the read token linux-apt.sh downloads the deb with ([1466f98](https://github.com/Les-Sherpas/overlord/commit/1466f9896f687f54f2b321d9f81af051b0adb4b0))
* **ci:** the apt job relies on the runner's AWS CLI ([10907c3](https://github.com/Les-Sherpas/overlord/commit/10907c38801538d0dc60c25a5df62f628accf454))

## [10.15.0](https://github.com/Les-Sherpas/overlord/compare/v10.14.0...v10.15.0) (2026-12-14)


### Features

* **chat:** minimap draws at a fixed scale, scrolls with the log, thicker cursor ([#94](https://github.com/Les-Sherpas/overlord/issues/94)) ([47ec120](https://github.com/Les-Sherpas/overlord/commit/47ec12061241d47f00c3b21d3e77aa5ecaf9524a))
* **ci:** migrate CI from Woodpecker to GitHub Actions ([10ca740](https://github.com/Les-Sherpas/overlord/commit/10ca7406d6cd380872e5159b0346cebb948c9de8))
* **merge:** keep a review verdict across a clean rebase ([#96](https://github.com/Les-Sherpas/overlord/issues/96)) ([e7a9093](https://github.com/Les-Sherpas/overlord/commit/e7a90933b4e91ffe90698679e9d9ba476ef4d251))
* **merge:** overlord lands every called slot; no session merges ([#98](https://github.com/Les-Sherpas/overlord/issues/98)) ([757cc20](https://github.com/Les-Sherpas/overlord/commit/757cc20e7754872c1831f4a1730816be523d6642))


### Bug Fixes

* **ci_main:** clear the clippy findings the build gate denies ([4e1f8fe](https://github.com/Les-Sherpas/overlord/commit/4e1f8fed5a6268752ce79c0f5cd669fefc596e88))
* **ci:** fail fast within a gate job; index YAML's boolean `on` key as a string ([5ee7fc5](https://github.com/Les-Sherpas/overlord/commit/5ee7fc54b3ae364604f93f083f6f63d612f91ea6))
* **ci:** the cargo-llvm-cov asset carries no version in its name ([c887e0b](https://github.com/Les-Sherpas/overlord/commit/c887e0bb2806c09962791d6e9ea739e61387e5fd))
* **merge:** decide slot overlap from changed files, not declared areas ([#95](https://github.com/Les-Sherpas/overlord/issues/95)) ([78a007b](https://github.com/Les-Sherpas/overlord/commit/78a007b297975b854cc876d54f2df34599ca4591))
* **review:** bound review sub-agents inside the review hold ([#97](https://github.com/Les-Sherpas/overlord/issues/97)) ([96c9d83](https://github.com/Les-Sherpas/overlord/commit/96c9d83f98393f468562abb24ba3821ae3c75197))

## [10.14.0](https://github.com/Les-Sherpas/overlord/compare/v10.13.0...v10.14.0) (2026-12-13)


### Features

* **chat:** wider minimap drawn in 2 px lines ([#89](https://github.com/Les-Sherpas/overlord/issues/89)) ([6aeb63a](https://github.com/Les-Sherpas/overlord/commit/6aeb63a184eb6718c4d1e45fc160231cd00442a3))
* **daemon:** run the passes an event makes due instead of waiting for the timer ([#61](https://github.com/Les-Sherpas/overlord/issues/61)) ([e9c0fca](https://github.com/Les-Sherpas/overlord/commit/e9c0fcaa2cb6dd76a2590de49794f1f60f387ecc))
* **db:** a migration states the constraints the code relies on ([#81](https://github.com/Les-Sherpas/overlord/issues/81)) ([922e634](https://github.com/Les-Sherpas/overlord/commit/922e6347687cb61d9d4c20d5fd98e9001db0d4ee))
* **db:** bound memory_docs, web_audit, watcher_history and ticket_history daily ([#80](https://github.com/Les-Sherpas/overlord/issues/80)) ([a414726](https://github.com/Les-Sherpas/overlord/commit/a414726affd1b50e139a09615933d0fe5ac66f68))
* **nodes:** move a session between holders ([#69](https://github.com/Les-Sherpas/overlord/issues/69)) ([ef51aed](https://github.com/Les-Sherpas/overlord/commit/ef51aeda0e305f3fc2f3bfa3997cf7d861ea1313))
* **settings:** expose the 44 timeout policy values as settings ([#66](https://github.com/Les-Sherpas/overlord/issues/66)) ([f839624](https://github.com/Les-Sherpas/overlord/commit/f8396241ed3a077966f376e4c18adbe4f121ba91))
* **usage:** rename and reorder Mimic accounts from the Usage panel ([#90](https://github.com/Les-Sherpas/overlord/issues/90)) ([cda97d5](https://github.com/Les-Sherpas/overlord/commit/cda97d500529abecfe0a1d15a868e675fe6ac2b5))


### Bug Fixes

* **config:** record CLI setting writes in the audit ([#83](https://github.com/Les-Sherpas/overlord/issues/83)) ([91afea7](https://github.com/Les-Sherpas/overlord/commit/91afea77e142642bd1ccfe238b731182e411182a))
* **db:** index the merge-event readers and normalise the stored repo case ([#79](https://github.com/Les-Sherpas/overlord/issues/79)) ([a4cf28b](https://github.com/Les-Sherpas/overlord/commit/a4cf28b83767ebe523ea21e854a83f8b1396d1d6))
* **reviewer:** recover a wedged reviewer and bound a subagent ([#82](https://github.com/Les-Sherpas/overlord/issues/82)) ([c947f0e](https://github.com/Les-Sherpas/overlord/commit/c947f0e53bbcd50d828c45754f49948a0c145377))
* **supervisor:** never count a ready slot held by merge.auto-merge as stuck ([#87](https://github.com/Les-Sherpas/overlord/issues/87)) ([c4a208f](https://github.com/Les-Sherpas/overlord/commit/c4a208fb7b4fe8584592544961fab7f9c011f0b2))

## [10.13.0](https://github.com/Les-Sherpas/overlord/compare/v10.12.0...v10.13.0) (2026-12-13)


### Features

* **backup:** alert when a configured target has no hourly schedule ([#75](https://github.com/Les-Sherpas/overlord/issues/75)) ([f043f88](https://github.com/Les-Sherpas/overlord/commit/f043f88e3d30813a021f3523c5f6e9041e2b5438))
* **chat:** draw a peer message sent by name as an IRC line ([#62](https://github.com/Les-Sherpas/overlord/issues/62)) ([4d13592](https://github.com/Les-Sherpas/overlord/commit/4d135920c420496de8a4d8c9946f5a0ce3e8f557))
* **chat:** the composer chip shows the model and effort Mimic served on auto ([#63](https://github.com/Les-Sherpas/overlord/issues/63)) ([fdcc2fb](https://github.com/Les-Sherpas/overlord/commit/fdcc2fbe7945f52c1ac923489b559f0e603c7e28))
* **nodes:** a node's session asks for a machine change with its own tool ([#60](https://github.com/Les-Sherpas/overlord/issues/60)) ([2526eb4](https://github.com/Les-Sherpas/overlord/commit/2526eb44b2ee4f399babdeafe1dcca9986d66d94))
* **nodes:** a node's session asks for a machine change with its own tool ([#60](https://github.com/Les-Sherpas/overlord/issues/60)) ([2526eb4](https://github.com/Les-Sherpas/overlord/commit/2526eb44b2ee4f399babdeafe1dcca9986d66d94))
* **rpc:** negotiate protocol v2 and reassemble chunked answers ([#77](https://github.com/Les-Sherpas/overlord/issues/77)) ([c816fbe](https://github.com/Les-Sherpas/overlord/commit/c816fbedcc41e992fe6224ac2e039ead64d5882b))
* **sessions:** resizable split between a task's summary and its history ([#57](https://github.com/Les-Sherpas/overlord/issues/57)) ([3b769ce](https://github.com/Les-Sherpas/overlord/commit/3b769ce2aa1169282c446070463132bdfd220650))
* **supervisor:** refuse a wait on main with no question, cap default delays at 15 min ([#59](https://github.com/Les-Sherpas/overlord/issues/59)) ([f13ea6d](https://github.com/Les-Sherpas/overlord/commit/f13ea6d549c7104789840868b556437e4e76a8ea))
* **web:** adapt the Processes page to a phone ([#54](https://github.com/Les-Sherpas/overlord/issues/54)) ([3b515fa](https://github.com/Les-Sherpas/overlord/commit/3b515fa9c5cb0c58dc2e17dfd9b34a61ead2d7df))


### Bug Fixes

* **chat:** a dropped event stream resumes from the session file; the watch keeps only the running turn ([#65](https://github.com/Les-Sherpas/overlord/issues/65)) ([617919d](https://github.com/Les-Sherpas/overlord/commit/617919defa53a106bff59cb4337caccc3efa737c))
* **chat:** align the composer with the message text ([#55](https://github.com/Les-Sherpas/overlord/issues/55)) ([b8718b1](https://github.com/Les-Sherpas/overlord/commit/b8718b118f34f199184a84a06b324b98ebc99353))
* **chat:** keep the conversation and let the reader load earlier pages ([#68](https://github.com/Les-Sherpas/overlord/issues/68)) ([cfe5ac6](https://github.com/Les-Sherpas/overlord/commit/cfe5ac610dc5634ceb317e47878148deac569517))
* **db:** index the sessions rename, clear incident orphans, drop stale schema docs ([#76](https://github.com/Les-Sherpas/overlord/issues/76)) ([d974960](https://github.com/Les-Sherpas/overlord/commit/d974960eb5aa53fd35440bab5225735efd182cd1))
* **rpc:** no child runs without its sessions row ([#72](https://github.com/Les-Sherpas/overlord/issues/72)) ([f604b22](https://github.com/Les-Sherpas/overlord/commit/f604b22fe9aed5e4573ca39c07d61b372ba05369))
* **sessions:** a session rename carries its tokens and the orphaned live ones are revoked ([#74](https://github.com/Les-Sherpas/overlord/issues/74)) ([ee65f44](https://github.com/Les-Sherpas/overlord/commit/ee65f44085be00c1103728c5afce103b5d7335b4))
* **sessions:** a session rename carries its tokens and the orphaned ones are revoked ([#74](https://github.com/Les-Sherpas/overlord/issues/74)) ([ee65f44](https://github.com/Les-Sherpas/overlord/commit/ee65f44085be00c1103728c5afce103b5d7335b4))
* **sessions:** one live singleton session per workspace ([#73](https://github.com/Les-Sherpas/overlord/issues/73)) ([a2238b3](https://github.com/Les-Sherpas/overlord/commit/a2238b3787727a36e836da464bcf0a977c4ab42c))
* **usage:** the status line says Mimic's fallback words ([#71](https://github.com/Les-Sherpas/overlord/issues/71)) ([8432543](https://github.com/Les-Sherpas/overlord/commit/8432543adc940075bf8d2cb37c20ef1925f9bc14))
* **web:** give the page title its room in a phone's header ([#58](https://github.com/Les-Sherpas/overlord/issues/58)) ([487424d](https://github.com/Les-Sherpas/overlord/commit/487424d1744aec672b98f629dee3bb1904e9f751))

## [10.12.0](https://github.com/Les-Sherpas/overlord/compare/v10.11.0...v10.12.0) (2026-12-13)


### Features

* **db:** migration 91 rebuilds `waits` so `kind` admits `node`; every row is kept ([#42](https://github.com/Les-Sherpas/overlord/issues/42)) ([bea0668](https://github.com/Les-Sherpas/overlord/commit/bea0668752f3cb77a6023ec87ce1360a62cf037b))
* **db:** migration 92 adds `subjects.placement`, what a ticket asked of placement at its dispatch ([#43](https://github.com/Les-Sherpas/overlord/issues/43)) ([f72b573](https://github.com/Les-Sherpas/overlord/commit/f72b5736332682de800314ca5fa0e47c37ba9ad8))
* **db:** sessions record the node they run on (migration 90, `sessions.node`) ([#41](https://github.com/Les-Sherpas/overlord/issues/41)) ([92c8717](https://github.com/Les-Sherpas/overlord/commit/92c8717368b4656efabfb98c584ecccd86836bc3))
* **node:** each node gets its own Mimic hub key, removed when it is revoked ([#45](https://github.com/Les-Sherpas/overlord/issues/45)) ([3b32398](https://github.com/Les-Sherpas/overlord/commit/3b323980aba2a7ccaef70d073216e46607350e01))
* **nodes:** a node session wears its node's badge on its task row and chat; its panel says node asleep and its last load ([#51](https://github.com/Les-Sherpas/overlord/issues/51)) ([3f94b51](https://github.com/Les-Sherpas/overlord/commit/3f94b514eb622c474954c01e0e8d4a5cfe5f1424))
* **nodes:** a silent node parks its sessions until the user chooses wait or fail; a revoked node stops ([#42](https://github.com/Les-Sherpas/overlord/issues/42)) ([bea0668](https://github.com/Les-Sherpas/overlord/commit/bea0668752f3cb77a6023ec87ce1360a62cf037b))
* **nodes:** an approved command's sudo asks for the password in the node's own dialog ([#53](https://github.com/Les-Sherpas/overlord/issues/53)) ([8bdf5b3](https://github.com/Les-Sherpas/overlord/commit/8bdf5b3580913e4b4003803a69f92bd31197bce9))
* **nodes:** approvals for machine changes on a node, bound to the command's SHA-256 ([#47](https://github.com/Les-Sherpas/overlord/issues/47)) ([235ccf3](https://github.com/Les-Sherpas/overlord/commit/235ccf378e85ae18ebd5af18661d146ea27c1f86))
* **nodes:** node sessions run with the merge guard and the overlord MCP ([#41](https://github.com/Les-Sherpas/overlord/issues/41)) ([92c8717](https://github.com/Les-Sherpas/overlord/commit/92c8717368b4656efabfb98c584ecccd86836bc3))
* **nodes:** place ticket sessions on enrolled nodes ([#43](https://github.com/Les-Sherpas/overlord/issues/43)) ([f72b573](https://github.com/Les-Sherpas/overlord/commit/f72b5736332682de800314ca5fa0e47c37ba9ad8))
* **nodes:** replica manifests, generated-content list and epoch leases ([#44](https://github.com/Les-Sherpas/overlord/issues/44)) ([4c1a029](https://github.com/Les-Sherpas/overlord/commit/4c1a029a363970815462bbbbe8883117d83bfd18))
* **nodes:** sessions placed on nodes survive a central restart ([#52](https://github.com/Les-Sherpas/overlord/issues/52)) ([e8f105d](https://github.com/Les-Sherpas/overlord/commit/e8f105d016e6d2a36852c8536dd94d9d3d1fbd81))
* **settings:** a model and an effort per role, not per session ([#49](https://github.com/Les-Sherpas/overlord/issues/49)) ([85b66ad](https://github.com/Les-Sherpas/overlord/commit/85b66ad8cb169d65ff06c971b44c592289ec0dab))
* **tickets:** free a closed ticket's build caches ([#46](https://github.com/Les-Sherpas/overlord/issues/46)) ([fa1895f](https://github.com/Les-Sherpas/overlord/commit/fa1895f18a02113fca4f898536a69635e0b347b9))
* **web:** adapt a session's page to a phone ([#50](https://github.com/Les-Sherpas/overlord/issues/50)) ([c3b5076](https://github.com/Les-Sherpas/overlord/commit/c3b5076b0bbbdbb897408b20cdc833fe69f29a82))

## [10.11.0](https://github.com/Les-Sherpas/overlord/compare/v10.10.0...v10.11.0) (2026-12-13)


### Features

* **web:** adapt the Memory page to a phone ([#39](https://github.com/Les-Sherpas/overlord/issues/39)) ([965ae69](https://github.com/Les-Sherpas/overlord/commit/965ae69ea6d6d049051a52c61e54065d8cf52ed7))

## [10.10.0](https://github.com/Les-Sherpas/overlord/compare/v10.9.0...v10.10.0) (2026-12-13)


### Features

* **prompts:** final prompt of a live session and a role ([#22](https://github.com/Les-Sherpas/overlord/issues/22)) ([f907baa](https://github.com/Les-Sherpas/overlord/commit/f907baaaf3c272d0e80ec62239e9c43a0e1400c3))
* **prompts:** shared parts Peers, Delivery basics and Delegate to omp ([#24](https://github.com/Les-Sherpas/overlord/issues/24)) ([d1dc870](https://github.com/Les-Sherpas/overlord/commit/d1dc870b3949fef8ad576272fe54c9958008fefb))
* **settings:** each role's Access tab lists what it is allowed and not, name by name ([#33](https://github.com/Les-Sherpas/overlord/issues/33)) ([325222a](https://github.com/Les-Sherpas/overlord/commit/325222a24f9ac7c3f31e745623e31dd86ab5b169))
* **settings:** history of each part and rule in Settings → Roles, with diff, restore and reset to shipped ([#37](https://github.com/Les-Sherpas/overlord/issues/37)) ([d961267](https://github.com/Les-Sherpas/overlord/commit/d961267bdb85c072d8e2f8faf0430f64c848e78a))
* **settings:** prompts API v1 for roles, stacks, parts and rules ([#17](https://github.com/Les-Sherpas/overlord/issues/17)) ([db5e487](https://github.com/Les-Sherpas/overlord/commit/db5e487a9afcb1ac5387ead0b80ceeb5cdb80b38))
* **settings:** Roles lists a stack naming a missing part, marked missing with a Remove ([#31](https://github.com/Les-Sherpas/overlord/issues/31)) ([0270a9f](https://github.com/Les-Sherpas/overlord/commit/0270a9fce9d11874c78c9afe6e5a34b447016ca3))
* **settings:** Settings → Roles with each role's prompt stack, part and rule editors ([#25](https://github.com/Les-Sherpas/overlord/issues/25)) ([70f59ae](https://github.com/Les-Sherpas/overlord/commit/70f59ae5d930c1cea646a1e0c77607cf296b7506))
* **settings:** shared parts in Settings → Roles: Shared group, part pages, fork, promote, include and exclude ([#34](https://github.com/Les-Sherpas/overlord/issues/34)) ([2aa5722](https://github.com/Les-Sherpas/overlord/commit/2aa5722bc8b7d71c45090537fe1c0db7a0be00b1))
* **settings:** show overlord's generated texts in each role's stack and assembly ([#19](https://github.com/Les-Sherpas/overlord/issues/19)) ([1a7d7be](https://github.com/Les-Sherpas/overlord/commit/1a7d7be0d53447aade94971443b090aa01fcb11f))
* **settings:** Task prompts and Voice sections beside Roles ([#32](https://github.com/Les-Sherpas/overlord/issues/32)) ([681b9be](https://github.com/Les-Sherpas/overlord/commit/681b9be4574c7148f72060eb0f361652f1d570b2))


### Bug Fixes

* **brief:** reviewer and orchestrator scratch clones go under $TMPDIR ([#12](https://github.com/Les-Sherpas/overlord/issues/12)) ([b37ea90](https://github.com/Les-Sherpas/overlord/commit/b37ea90c35ae52942955afaffac82fc8491e6ee9))
* **merge:** reassigning a ticket moves its live merge slots ([#21](https://github.com/Les-Sherpas/overlord/issues/21)) ([b996be7](https://github.com/Les-Sherpas/overlord/commit/b996be7999745f833e3f0fd03946c27a61fe6018))
* **merge:** tell both holders of a moved slot and end a train a main rename shadows ([#27](https://github.com/Les-Sherpas/overlord/issues/27)) ([9fe22f4](https://github.com/Les-Sherpas/overlord/commit/9fe22f4233c38ed0af3bbba54e55a6799b4b221b))
* **nodes:** a linked node is online for node list and node spawn ([#14](https://github.com/Les-Sherpas/overlord/issues/14)) ([89f97fe](https://github.com/Les-Sherpas/overlord/commit/89f97fe411ffc00387d1d3d8cca9eae9b8eb332e))
* **prompts:** free a deleted fork's id and name stack problems consistently ([#18](https://github.com/Les-Sherpas/overlord/issues/18)) ([a4bf99e](https://github.com/Les-Sherpas/overlord/commit/a4bf99e7667a9983c3ff940d32c19c5736ae672d))
* **prompts:** Merge and Lead System cite no rule their readers lack ([#26](https://github.com/Les-Sherpas/overlord/issues/26)) ([be9f444](https://github.com/Les-Sherpas/overlord/commit/be9f4448426c5ca012e0a503f87672ad9bdef9da))
* **sessions:** show a failed main session on the panel, and say what the restart cap counts ([#23](https://github.com/Les-Sherpas/overlord/issues/23)) ([178e852](https://github.com/Les-Sherpas/overlord/commit/178e8528e65627bd719c4c97bd8d9761ea2a354f))
* **sessions:** stop the 429 watch's spawn loop and cap a crashing session's restarts ([#16](https://github.com/Les-Sherpas/overlord/issues/16)) ([fd71ec2](https://github.com/Les-Sherpas/overlord/commit/fd71ec2f9f6fb6855445bb6081eb70f225910897))
* **settings:** a role prompt draft no longer reverts an edit saved elsewhere ([#36](https://github.com/Les-Sherpas/overlord/issues/36)) ([e80e4cc](https://github.com/Les-Sherpas/overlord/commit/e80e4cc3a680d57536b09d3053cc6b7d3b0f1e22))
* **settings:** a rule's history shows a move-only save and restores it ([#38](https://github.com/Les-Sherpas/overlord/issues/38)) ([979321c](https://github.com/Les-Sherpas/overlord/commit/979321cbffb42466b9258f61505bc3eba49a2f82))
* **settings:** the Access tab keeps its servers and skills when the verbs cannot be read ([#35](https://github.com/Les-Sherpas/overlord/issues/35)) ([d62a000](https://github.com/Les-Sherpas/overlord/commit/d62a0007caa79633c84ff60984eaaeedd8271792))

## [10.9.0](https://github.com/Les-Sherpas/overlord/compare/v10.8.0...v10.9.0) (2026-12-12)


### Features

* **nodes:** reach a session placed on a node through the session host ([#5](https://github.com/Les-Sherpas/overlord/issues/5)) ([c20fdab](https://github.com/Les-Sherpas/overlord/commit/c20fdabe8fcf221f42852852335a7944b86e95b7))
* **nodes:** run a session on a node from the central ([#8](https://github.com/Les-Sherpas/overlord/issues/8)) ([5c2928f](https://github.com/Les-Sherpas/overlord/commit/5c2928fc862dcc0b171c2140f1fa061845d5f7ae))
* **nodes:** run overlordd as a node of a central, linked by its uplink ([#4](https://github.com/Les-Sherpas/overlord/issues/4)) ([eea7580](https://github.com/Les-Sherpas/overlord/commit/eea758038758927e9b2f75503a82771a06d7cf88))


### Bug Fixes

* **nodes:** uplink ping deadlines, wss-only centrals, capped seq window, frames off the node loop ([#11](https://github.com/Les-Sherpas/overlord/issues/11)) ([3c09a7e](https://github.com/Les-Sherpas/overlord/commit/3c09a7e9bf8dd1de7a02d785bda992a0ad3a5ce8))
* **settings:** marketplace summary says disabled plugins' MCP servers off ([#9](https://github.com/Les-Sherpas/overlord/issues/9)) ([da70212](https://github.com/Les-Sherpas/overlord/commit/da7021219dc876ddb07ad246ad35509738121b98))

## [10.8.0](https://github.com/Les-Sherpas/overlord/compare/caf56bd632cafcf9f80414b4f19be601a14a7dc7...v10.8.0) (2026-12-12)


### Features

* **settings:** marketplaces get their own page ([#6](https://github.com/Les-Sherpas/overlord/issues/6)) ([88eee08](https://github.com/Les-Sherpas/overlord/commit/88eee08f3882d1313b661e2184897833a8007a79))


### Bug Fixes

* **merge:** mass-deletion guard answers before the hook deadline and checks --head ([#3](https://github.com/Les-Sherpas/overlord/issues/3)) ([63e0c07](https://github.com/Les-Sherpas/overlord/commit/63e0c07a0101df060c090635919f34f5a5e5bf6d))
* **sessions:** keep a session's TMPDIR across a relaunch on its conversation ([#2](https://github.com/Les-Sherpas/overlord/issues/2)) ([32867f9](https://github.com/Les-Sherpas/overlord/commit/32867f9a3d26c7290df09bce06d5a77056c5e505))

## [10.7.0](https://github.com/Les-Sherpas/overlord-archive/compare/v10.6.0...v10.7.0) (2026-12-12)


### Features

* **ci:** leak gate: gitleaks and a synthetic marker on every image and fixture ([#1295](https://github.com/Les-Sherpas/overlord-archive/issues/1295)) ([d20d2b4](https://github.com/Les-Sherpas/overlord-archive/commit/d20d2b4bd6f4950a547604f0ebc33300bd30b58e))


### Bug Fixes

* **ci:** linux-apt prunes old debs again, aws s3 rm takes no --no-progress ([#1292](https://github.com/Les-Sherpas/overlord-archive/issues/1292)) ([c647c48](https://github.com/Les-Sherpas/overlord-archive/commit/c647c48608cf720e2bada8b4156c86c72f16de58))
* **docker:** the compose stack's TS_TAILNET default is example.ts.net; a host that relied on the old default sets TS_TAILNET ([#1298](https://github.com/Les-Sherpas/overlord-archive/issues/1298)) ([16b511f](https://github.com/Les-Sherpas/overlord-archive/commit/16b511f38b862bd71b5b93a4a14256bc3370491d))
* **merge:** a reused repository name no longer credits or refuses its new pull requests ([#1293](https://github.com/Les-Sherpas/overlord-archive/issues/1293)) ([31c5c97](https://github.com/Les-Sherpas/overlord-archive/commit/31c5c97d54740d6609e169acf82c04a7b195f436))
* **merge:** stranded slots of a reused repository name leave its tickets' sets ([#1301](https://github.com/Les-Sherpas/overlord-archive/issues/1301)) ([3773d66](https://github.com/Les-Sherpas/overlord-archive/commit/3773d66d5b673020eff59a886e03a1a864f51263))
* **plugins:** a workspace where Chantiers ran keeps its board once the plugin stops defaulting to one ([#1299](https://github.com/Les-Sherpas/overlord-archive/issues/1299)) ([7f0895a](https://github.com/Les-Sherpas/overlord-archive/commit/7f0895a543e693d4b6a127991ca71e202b88d345))
* **secrets:** no built-in backup recipient, tailnet or plugin board ([#1299](https://github.com/Les-Sherpas/overlord-archive/issues/1299)) ([7f0895a](https://github.com/Les-Sherpas/overlord-archive/commit/7f0895a543e693d4b6a127991ca71e202b88d345))
* **tasks:** post-merge watch checks the base, one links read per workspace ([#1297](https://github.com/Les-Sherpas/overlord-archive/issues/1297)) ([6c0e226](https://github.com/Les-Sherpas/overlord-archive/commit/6c0e226e8ad8d9634dac289757f8e6321fe99572))

## [10.6.0](https://github.com/Les-Sherpas/overlord-archive/compare/v10.5.0...v10.6.0) (2026-12-12)


### Features

* **api:** a live session's exact system prompt, every part labelled ([#1278](https://github.com/Les-Sherpas/overlord-archive/issues/1278)) ([9c96970](https://github.com/Les-Sherpas/overlord-archive/commit/9c96970cb50b0e348ba24bb7f8e86c6d98d91267))
* **brief:** a merged, closed or red pull request is told to its session as a typed task-link notice ([#1284](https://github.com/Les-Sherpas/overlord-archive/issues/1284)) ([d5e6db9](https://github.com/Les-Sherpas/overlord-archive/commit/d5e6db98cf345433f31421f965ba070b5ffc46a7))
* **db:** `marketplace_tokens` names the secret each plugin marketplace takes its git token from (migration 82) ([#1270](https://github.com/Les-Sherpas/overlord-archive/issues/1270)) ([c84555f](https://github.com/Les-Sherpas/overlord-archive/commit/c84555fa408ac135c6504be86f7ffd184662834a))
* **merge:** a push or release pipeline red after a merge is told to the task's holder ([#1289](https://github.com/Les-Sherpas/overlord-archive/issues/1289)) ([5b36e87](https://github.com/Les-Sherpas/overlord-archive/commit/5b36e87ccffb22316fa4fffeda079fe5e2fadbc9))
* **merge:** a slot's pull request attaches itself once it opens on the slot's branch ([#1279](https://github.com/Les-Sherpas/overlord-archive/issues/1279)) ([47c48dc](https://github.com/Les-Sherpas/overlord-archive/commit/47c48dca32be83c7a4266e542e91e124e1ce5691))
* **merge:** migration 79 links every live merge slot to its task ([#1279](https://github.com/Les-Sherpas/overlord-archive/issues/1279)) ([47c48dc](https://github.com/Les-Sherpas/overlord-archive/commit/47c48dca32be83c7a4266e542e91e124e1ce5691))
* **merge:** the holder hears its task's pull requests: red check, merged, closed, all merged ([#1284](https://github.com/Les-Sherpas/overlord-archive/issues/1284)) ([d5e6db9](https://github.com/Les-Sherpas/overlord-archive/commit/d5e6db98cf345433f31421f965ba070b5ffc46a7))
* **plugins:** a private marketplace takes its git token from an Overlord secret ([#1270](https://github.com/Les-Sherpas/overlord-archive/issues/1270)) ([c84555f](https://github.com/Les-Sherpas/overlord-archive/commit/c84555fa408ac135c6504be86f7ffd184662834a))
* **plugins:** read omp's typed plugin JSON v1 for install, remove, upgrade and marketplace add ([#1268](https://github.com/Les-Sherpas/overlord-archive/issues/1268)) ([11a1802](https://github.com/Les-Sherpas/overlord-archive/commit/11a180287ee44fc6df06fd17c6fe2c62f375348b))
* **plugins:** Settings → Plugins lists omp's marketplaces and every plugin they offer ([#1269](https://github.com/Les-Sherpas/overlord-archive/issues/1269)) ([bfacaee](https://github.com/Les-Sherpas/overlord-archive/commit/bfacaeea1295e3a2a2b547aca640d95fa58c3807))
* **prompts:** ruled prompts are TOML documents with rules, examples and a fixed how-to-read section every session reads first ([#1280](https://github.com/Les-Sherpas/overlord-archive/issues/1280)) ([bbe23b4](https://github.com/Les-Sherpas/overlord-archive/commit/bbe23b4324ec7cfe5f6e60472cb4b219c4b72178))
* **prompts:** ruled prompts as typed TOML, one value set, a fixed how-to-read section ([#1280](https://github.com/Les-Sherpas/overlord-archive/issues/1280)) ([bbe23b4](https://github.com/Les-Sherpas/overlord-archive/commit/bbe23b4324ec7cfe5f6e60472cb4b219c4b72178))
* **settings:** the plugins' screen switch moves to Settings → Panel as "Show plugin tabs in the dock" ([#1269](https://github.com/Les-Sherpas/overlord-archive/issues/1269)) ([bfacaee](https://github.com/Les-Sherpas/overlord-archive/commit/bfacaeea1295e3a2a2b547aca640d95fa58c3807))
* **tasks:** a link's checks, stored per check; settled notices retried and told to carried slots ([#1287](https://github.com/Les-Sherpas/overlord-archive/issues/1287)) ([1e57487](https://github.com/Les-Sherpas/overlord-archive/commit/1e57487d8bf80f179df95aae877259dff9c3d964))
* **tasks:** a pull request's checks are kept per check on its task link; a merged or closed pull request's notice is retried until its session hears it ([#1287](https://github.com/Les-Sherpas/overlord-archive/issues/1287)) ([1e57487](https://github.com/Les-Sherpas/overlord-archive/commit/1e57487d8bf80f179df95aae877259dff9c3d964))
* **tasks:** adapt the Tasks page to a phone ([#1283](https://github.com/Les-Sherpas/overlord-archive/issues/1283)) ([669433c](https://github.com/Les-Sherpas/overlord-archive/commit/669433c958c02885aa52874956e2117640ea097a))
* **tasks:** the Tasks page shows every pull request of a task with its CI ([#1288](https://github.com/Les-Sherpas/overlord-archive/issues/1288)) ([7e55996](https://github.com/Les-Sherpas/overlord-archive/commit/7e55996acd48ffa06055f5888f00060f44ac0a57))


### Bug Fixes

* **ci:** a CI-red notice shows where the failed step failed, not the end of its log ([#1282](https://github.com/Les-Sherpas/overlord-archive/issues/1282)) ([fd0b08b](https://github.com/Les-Sherpas/overlord-archive/commit/fd0b08bca7ee8526fc88095f5090d22a33347362))
* **plugins:** a marketplace token goes only to github.com, never a dotless host ([#1290](https://github.com/Les-Sherpas/overlord-archive/issues/1290)) ([1efb914](https://github.com/Les-Sherpas/overlord-archive/commit/1efb914ff9a0a1367b6b0fef69a8be1514d10bff))
* **prompts:** an unreadable prompt override runs the shipped default and raises a note ([#1285](https://github.com/Les-Sherpas/overlord-archive/issues/1285)) ([c4603f8](https://github.com/Les-Sherpas/overlord-archive/commit/c4603f864e378e344e379b582b24aa5115ae0364))
* **prompts:** Common and Merge edits reach running sessions ([#1274](https://github.com/Les-Sherpas/overlord-archive/issues/1274)) ([7db4a0c](https://github.com/Les-Sherpas/overlord-archive/commit/7db4a0c2bd3845eb9c9033d710057d63f8a29974))


### Performance Improvements

* **merge:** one GitHub read per repository per round for the merge slots ([#1281](https://github.com/Les-Sherpas/overlord-archive/issues/1281)) ([041e5ee](https://github.com/Les-Sherpas/overlord-archive/commit/041e5ee36818b9e9fd81ce876d7d1bd914f5fe2e))
* **tasks:** the prs pass reads each repository once per round ([#1286](https://github.com/Les-Sherpas/overlord-archive/issues/1286)) ([84ae20c](https://github.com/Les-Sherpas/overlord-archive/commit/84ae20c2c9e98f3d3e9c6794cfe264fb898881e5))

## [10.5.0](https://github.com/Les-Sherpas/overlord-archive/compare/v10.4.0...v10.5.0) (2026-12-12)


### Features

* **api:** the brief's session rules as typed routes (/api/rules) ([#1273](https://github.com/Les-Sherpas/overlord-archive/issues/1273)) ([822c15c](https://github.com/Les-Sherpas/overlord-archive/commit/822c15c5066a0b6bf2e52f6526616502e612efa2))
* **merge:** wake the orchestrator when a slot's CI turns red ([#1271](https://github.com/Les-Sherpas/overlord-archive/issues/1271)) ([fef7b67](https://github.com/Les-Sherpas/overlord-archive/commit/fef7b671de5ab870ed04cb91c36233f68d04489a))


### Bug Fixes

* **tickets:** a merged pull request never closes its ticket ([#1275](https://github.com/Les-Sherpas/overlord-archive/issues/1275)) ([790d792](https://github.com/Les-Sherpas/overlord-archive/commit/790d792eeaeedc33c5c89bcf70bafcc5fabe41b1))

## [10.4.0](https://github.com/Les-Sherpas/overlord-archive/compare/v10.3.0...v10.4.0) (2026-12-12)


### Features

* **node:** node registry and enrollment on the central ([#1263](https://github.com/Les-Sherpas/overlord-archive/issues/1263)) ([e58272d](https://github.com/Les-Sherpas/overlord-archive/commit/e58272d720bf4db97c1c2c27508df95dc0992326))
* **node:** overlord-node/1 protocol contract ([#1260](https://github.com/Les-Sherpas/overlord-archive/issues/1260)) ([22db78b](https://github.com/Les-Sherpas/overlord-archive/commit/22db78b8cefec6a89ff51f32093b2568465fb889))
* **nodes:** place a ticket session on the central or a node ([#1262](https://github.com/Les-Sherpas/overlord-archive/issues/1262)) ([f9997a8](https://github.com/Les-Sherpas/overlord-archive/commit/f9997a894b34eeb1f977516273265d1351e263fd))
* **plugin-sdk:** the SDK describes and fakes the whole kit of contract 1.4 ([#1266](https://github.com/Les-Sherpas/overlord-archive/issues/1266)) ([735679c](https://github.com/Les-Sherpas/overlord-archive/commit/735679ccf3e097c8ba7201cc0992eb4ad112dbe4))
* **plugins:** files.read and artifacts waiting on you, for the Decisions plugin ([#1258](https://github.com/Les-Sherpas/overlord-archive/issues/1258)) ([47f80f8](https://github.com/Les-Sherpas/overlord-archive/commit/47f80f8a094295ad496fbad4a57cdf7b43ee3c9d))
* **plugins:** plugins move to their own repository, offered by plugins.marketplace ([#1261](https://github.com/Les-Sherpas/overlord-archive/issues/1261)) ([2640cd2](https://github.com/Les-Sherpas/overlord-archive/commit/2640cd2841f3022e219c2c233dab9d19c19be761))
* **plugins:** plugins read GitHub through a read-only github.graphql operation ([#1259](https://github.com/Les-Sherpas/overlord-archive/issues/1259)) ([a7b1fe6](https://github.com/Les-Sherpas/overlord-archive/commit/a7b1fe61186544c3d49de6c618063737d86e9ceb))
* **settings:** MCP server rows with a status dot, tools count and aligned controls ([#1255](https://github.com/Les-Sherpas/overlord-archive/issues/1255)) ([c402a70](https://github.com/Les-Sherpas/overlord-archive/commit/c402a70563f7d2ca8b8c8c9a2a1230a2fb51cc89))
* **upgrade:** Upgrade now installs the release on an apt server ([#1256](https://github.com/Les-Sherpas/overlord-archive/issues/1256)) ([7022453](https://github.com/Les-Sherpas/overlord-archive/commit/7022453eef0a882d2559cac89b06bf1d4c47ec22))


### Bug Fixes

* **release:** bump every workspace crate in Cargo.lock ([#1267](https://github.com/Les-Sherpas/overlord-archive/issues/1267)) ([df0181d](https://github.com/Les-Sherpas/overlord-archive/commit/df0181d0c21221eab3fbf502fb92d3347d557737))

## [10.3.0](https://github.com/Les-Sherpas/overlord-archive/compare/v10.2.0...v10.3.0) (2026-12-11)


### Features

* **settings:** MCP login works with overlordd on a server, through omp ([#1251](https://github.com/Les-Sherpas/overlord-archive/issues/1251)) ([7e6b0c7](https://github.com/Les-Sherpas/overlord-archive/commit/7e6b0c7a77f64dbcaa192e80de261adcaa5a04ed))


### Bug Fixes

* **doctor:** leave macOS's own tools out of the host check off macOS ([#1252](https://github.com/Les-Sherpas/overlord-archive/issues/1252)) ([6ef39a6](https://github.com/Les-Sherpas/overlord-archive/commit/6ef39a63c34cddec75232b8ee4ba0990aec51ce7))

## [10.2.0](https://github.com/Les-Sherpas/overlord-archive/compare/v10.1.0...v10.2.0) (2026-12-11)


### Features

* **roles:** show the ticket watchers in Roles & jobs ([#1250](https://github.com/Les-Sherpas/overlord-archive/issues/1250)) ([5d218dd](https://github.com/Les-Sherpas/overlord-archive/commit/5d218dd6c5700650f03b5f0278b390da1cd72cf6))
* **tasks:** say a watcher is failing, with its last error, on its task row ([#1249](https://github.com/Les-Sherpas/overlord-archive/issues/1249)) ([5af578a](https://github.com/Les-Sherpas/overlord-archive/commit/5af578a44dc68a9a64fafbe3f4fea04b0dc5e486))


### Bug Fixes

* **tasks:** a task row's click opens its details after a cold load ([#1248](https://github.com/Les-Sherpas/overlord-archive/issues/1248)) ([a2d1644](https://github.com/Les-Sherpas/overlord-archive/commit/a2d16440626f83fd6806434f4454e3a3013c347e))
* **terminal:** keep the shell's last row above the status bar ([#1245](https://github.com/Les-Sherpas/overlord-archive/issues/1245)) ([d0c6b32](https://github.com/Les-Sherpas/overlord-archive/commit/d0c6b3281a2b76646fecf6eb03b5a051c63a11a8))

## [10.1.0](https://github.com/Les-Sherpas/overlord-archive/compare/v10.0.0...v10.1.0) (2026-12-11)


### Features

* **guard:** ask the user's ladder before a push to a protected branch ([#1238](https://github.com/Les-Sherpas/overlord-archive/issues/1238)) ([3c47430](https://github.com/Les-Sherpas/overlord-archive/commit/3c474301877401d16320c813ad18819198c255e5))
* **plugins:** dock screens from omp plugins in sandboxed frames ([#1237](https://github.com/Les-Sherpas/overlord-archive/issues/1237)) ([31696c0](https://github.com/Les-Sherpas/overlord-archive/commit/31696c02fa9f5556d9c9ca99b2b6ef9f273539dd))
* **plugins:** Journal dock tab as a plugin ([#1243](https://github.com/Les-Sherpas/overlord-archive/issues/1243)) ([ef53b8b](https://github.com/Les-Sherpas/overlord-archive/commit/ef53b8b05d7cc396b21fe5ad76371dc92c4f0a0d))
* **plugins:** live topics, storage and settings for plugins ([#1242](https://github.com/Les-Sherpas/overlord-archive/issues/1242)) ([1df4aa2](https://github.com/Les-Sherpas/overlord-archive/commit/1df4aa2a34419635c92f94c03acacb3c7c29f2c5))
* **plugins:** permissions, consent and the versioned plugin API v1 ([#1240](https://github.com/Les-Sherpas/overlord-archive/issues/1240)) ([68a19d3](https://github.com/Les-Sherpas/overlord-archive/commit/68a19d34a334a94932cc5f1b7acc79e85c2e39a5))
* **plugins:** plugin SDK, template, dev folders and plugin check ([#1241](https://github.com/Les-Sherpas/overlord-archive/issues/1241)) ([67baec9](https://github.com/Les-Sherpas/overlord-archive/commit/67baec94dad7f3a4c46ef6dd0c3036a55d2106e9))
* **plugins:** Settings → Plugins: add, install, on/off, show here, upgrade, remove ([#1244](https://github.com/Les-Sherpas/overlord-archive/issues/1244)) ([64251cd](https://github.com/Les-Sherpas/overlord-archive/commit/64251cdae1eae3bc7b29a7b479093b705949f075))
* **profiles:** documentalist session profile for reports, documents and artifacts ([#1236](https://github.com/Les-Sherpas/overlord-archive/issues/1236)) ([ce219f1](https://github.com/Les-Sherpas/overlord-archive/commit/ce219f181444c1c0d2afd549f9c1c0c0fc9d1351))
* **web:** reload the app onto a new build after an upgrade ([#1231](https://github.com/Les-Sherpas/overlord-archive/issues/1231)) ([244c296](https://github.com/Les-Sherpas/overlord-archive/commit/244c29659bfa8dc5e60db04039642258810c6a2f))

## [10.0.0](https://github.com/Les-Sherpas/overlord-archive/compare/v9.8.1...v10.0.0) (2026-12-11)


### ⚠ BREAKING CHANGES

* **merge:** `merge.enabled.<repo>#<base>`, `merge.repo.<repo>.account|method` and `merge.default-off` are removed (see migration 71), `status.merge_lanes` is replaced by `auto_merge` and `auto_merge_change`, and the waiting kinds `lane_off` and `lane_busy` are now `merge_awaits_user` and `base_busy`. Set `merge.auto-merge` instead.

### Features

* **merge:** replace merge lanes with one auto-merge option ([#1229](https://github.com/Les-Sherpas/overlord-archive/issues/1229)) ([7c5f3e1](https://github.com/Les-Sherpas/overlord-archive/commit/7c5f3e10a5ff8475d54383adace7cb5706ecadb1))
* **skills:** omp loads the skills; Overlord keeps only the on/off switch ([#1224](https://github.com/Les-Sherpas/overlord-archive/issues/1224)) ([6a0197f](https://github.com/Les-Sherpas/overlord-archive/commit/6a0197fb9ca176f4c296c53c36dc48e731b5e056))
* **voice:** remove push-to-talk voice input ([88610b9](https://github.com/Les-Sherpas/overlord-archive/commit/88610b92ab27a66d527b0de1a6d378a891f32650))


### Bug Fixes

* **omp:** encrypt MCP logins under one key file every Overlord omp reads ([#1223](https://github.com/Les-Sherpas/overlord-archive/issues/1223)) ([bf189a2](https://github.com/Les-Sherpas/overlord-archive/commit/bf189a2fc47056dbcb8cbcc8987d02ad57305336))
* **skills:** migrate stored [@source](https://github.com/source) role skill entries ([#1227](https://github.com/Les-Sherpas/overlord-archive/issues/1227)) ([7c19b87](https://github.com/Les-Sherpas/overlord-archive/commit/7c19b87f36efdb1a999ea417e05320846ef0a5ea))

## [9.8.1](https://github.com/Les-Sherpas/overlord-archive/compare/v9.8.0...v9.8.1) (2026-12-11)


### Bug Fixes

* **merge:** oh-my-pi lane follows the move to Les-Sherpas ([#1222](https://github.com/Les-Sherpas/overlord-archive/issues/1222)) ([616f170](https://github.com/Les-Sherpas/overlord-archive/commit/616f1700d7078de2a4a09ab3a4de80fc07302f34))
* **settings:** read Vigie 0.2.1's Scout section as Scouts ([#1221](https://github.com/Les-Sherpas/overlord-archive/issues/1221)) ([a68640d](https://github.com/Les-Sherpas/overlord-archive/commit/a68640d07cc7ed48dc5dd9a8fee07a8e336411f7))
* **upgrade:** apply a core-template change by reloading the core job; dialogs never overflow ([#1219](https://github.com/Les-Sherpas/overlord-archive/issues/1219)) ([95b50de](https://github.com/Les-Sherpas/overlord-archive/commit/95b50de3804d0108c7c45aea514684951c63b8b9))

## [9.8.0](https://github.com/Les-Sherpas/overlord-archive/compare/v9.7.0...v9.8.0) (2026-12-11)


### Features

* **panel:** Keep in mind shows only what is left to do ([#1208](https://github.com/Les-Sherpas/overlord-archive/issues/1208)) ([4603bf2](https://github.com/Les-Sherpas/overlord-archive/commit/4603bf268dd278641c40e41db20cd975f548c1f8))
* **panel:** open a terminal in a dock tab, in the task's worktree ([#1200](https://github.com/Les-Sherpas/overlord-archive/issues/1200)) ([451ffa6](https://github.com/Les-Sherpas/overlord-archive/commit/451ffa649febda11a8de31e6c2e8e7391a051e70))


### Bug Fixes

* **ci:** keep panic unwinding on macOS, allow only the eh_frame linker message ([#1213](https://github.com/Les-Sherpas/overlord-archive/issues/1213)) ([196fa4c](https://github.com/Les-Sherpas/overlord-archive/commit/196fa4c9321ba78bc182349ceb591ac51e9bfe76))
* **daemon:** raise overlordd's open-files limit and alert before it runs out ([#1207](https://github.com/Les-Sherpas/overlord-archive/issues/1207)) ([4215ecb](https://github.com/Les-Sherpas/overlord-archive/commit/4215ecb103550def5a4e31f0a8f7246759931778))
* **terminal:** end shells a killed overlordd left, bound resize ([#1215](https://github.com/Les-Sherpas/overlord-archive/issues/1215)) ([3c628d1](https://github.com/Les-Sherpas/overlord-archive/commit/3c628d10a3e0aed726ac17e04f5df70bfa45259d))
* **test:** give each Vigie call its own environment's routes ([#1218](https://github.com/Les-Sherpas/overlord-archive/issues/1218)) ([729fbe2](https://github.com/Les-Sherpas/overlord-archive/commit/729fbe242d47a77823a3212dbaa533cc58df7593))

## [9.7.0](https://github.com/Les-Sherpas/overlord-archive/compare/v9.6.0...v9.7.0) (2026-12-10)


### Features

* **board-sync:** keep GitHub project [#4](https://github.com/Les-Sherpas/overlord-archive/issues/4) in step with issue and pull request lifecycles ([#1199](https://github.com/Les-Sherpas/overlord-archive/issues/1199)) ([58556c9](https://github.com/Les-Sherpas/overlord-archive/commit/58556c902c622f73b9a3a1dc27cd36d801cbc405))
* **chat:** the thread follows its end and fills the width by default ([#1201](https://github.com/Les-Sherpas/overlord-archive/issues/1201)) ([dd0bf4d](https://github.com/Les-Sherpas/overlord-archive/commit/dd0bf4de30b9b818284c285ab51cc5b11489d686))


### Bug Fixes

* **api:** add the sweeper to the Profile enum so sessions with that profile load ([#1205](https://github.com/Les-Sherpas/overlord-archive/issues/1205)) ([d7e7a17](https://github.com/Les-Sherpas/overlord-archive/commit/d7e7a177898702b33018459f018a29f5fcbbc27f))
* **build:** stop the macOS linker's __eh_frame warning failing the build ([#1203](https://github.com/Les-Sherpas/overlord-archive/issues/1203)) ([970febd](https://github.com/Les-Sherpas/overlord-archive/commit/970febd2cee8734b02fe6c04ac6030736357ee8a))

## [9.6.0](https://github.com/Les-Sherpas/overlord-archive/compare/v9.5.0...v9.6.0) (2026-12-10)


### Features

* **brief:** show the notes the sweeper closed, with their evidence and an Undo ([#1198](https://github.com/Les-Sherpas/overlord-archive/issues/1198)) ([f7212d2](https://github.com/Les-Sherpas/overlord-archive/commit/f7212d2bf1c3c4ba16b6c048c277adbff7bb6ca8))
* **chat:** composer ghost Use button reachable by screen readers on touch ([#1196](https://github.com/Les-Sherpas/overlord-archive/issues/1196)) ([601df07](https://github.com/Les-Sherpas/overlord-archive/commit/601df0786700be5437ff8b07c9868b9e62dce8a5))
* **chat:** show omp's proposed next message in the composer ([#1189](https://github.com/Les-Sherpas/overlord-archive/issues/1189)) ([08b2462](https://github.com/Les-Sherpas/overlord-archive/commit/08b246204981675e1e87cd644c09f7fa8aef418a))
* **db:** migration 66 — `sessions.profile` and `job_state.job` admit `sweeper`; `pins.keep_kind`, `resolved_by`, `evidence`, `told_ts`; tables `sweeper_checks`, `sweeper_runs`. ([#1192](https://github.com/Les-Sherpas/overlord-archive/issues/1192)) ([6e7a055](https://github.com/Les-Sherpas/overlord-archive/commit/6e7a0558bcc51ae32a2538434102d9c343d703c9))
* **main-session:** concise chat replies, checked by an eval ([#1191](https://github.com/Les-Sherpas/overlord-archive/issues/1191)) ([cc2c5ff](https://github.com/Les-Sherpas/overlord-archive/commit/cc2c5ff8c379bcaa5caa5de7379cd6b604d19a21))
* **memory:** Memory page with search, source filter and delete ([#1190](https://github.com/Les-Sherpas/overlord-archive/issues/1190)) ([d3f270f](https://github.com/Les-Sherpas/overlord-archive/commit/d3f270fe60657d49581162ff8bba8484b733b5ad))
* **reading:** Fluid width, XS text size, the prompt follows the text size ([#1194](https://github.com/Les-Sherpas/overlord-archive/issues/1194)) ([734fab6](https://github.com/Les-Sherpas/overlord-archive/commit/734fab6a0d46120e8cdd9c98c996f56aab2a2344))
* **sweeper:** a sweeper role resolves Keep in mind notes on verified evidence ([#1192](https://github.com/Les-Sherpas/overlord-archive/issues/1192)) ([6e7a055](https://github.com/Les-Sherpas/overlord-archive/commit/6e7a0558bcc51ae32a2538434102d9c343d703c9))
* **tasks:** short ticket titles, capped at 60 and checked by an eval ([#1182](https://github.com/Les-Sherpas/overlord-archive/issues/1182)) ([861f8ee](https://github.com/Les-Sherpas/overlord-archive/commit/861f8eeb5cd6daec93b6969b9390fccc26a58e0c))
* **theme:** Colors and Warm built-in colour themes ([#1183](https://github.com/Les-Sherpas/overlord-archive/issues/1183)) ([77b0f23](https://github.com/Les-Sherpas/overlord-archive/commit/77b0f23fa985f381036ff18baa8bde2262d2ca58))


### Bug Fixes

* **chat:** a tap on the composer focuses it; a Use button takes the proposal on touch ([#1193](https://github.com/Les-Sherpas/overlord-archive/issues/1193)) ([9848227](https://github.com/Les-Sherpas/overlord-archive/commit/98482277563371fcd99e5d27221b4ecc93a6f32e))
* **secrets:** prune the secret tool audit by window and row cap ([#1185](https://github.com/Les-Sherpas/overlord-archive/issues/1185)) ([32ad135](https://github.com/Les-Sherpas/overlord-archive/commit/32ad135ab49c26d54915ca3b48bf697f3431c2d3))
* **sweeper:** refuse notes it cannot classify ([#1197](https://github.com/Les-Sherpas/overlord-archive/issues/1197)) ([feb4d8e](https://github.com/Les-Sherpas/overlord-archive/commit/feb4d8ee1fb9e947643105e537d1d866f7fe76ba))


### Performance Improvements

* **chat:** audit only an accepted composer prediction ([#1195](https://github.com/Les-Sherpas/overlord-archive/issues/1195)) ([a8afa7e](https://github.com/Les-Sherpas/overlord-archive/commit/a8afa7ee0a972df8a63f511919c5d2d1cb1aa22e))

## [9.5.0](https://github.com/Les-Sherpas/overlord-archive/compare/v9.4.0...v9.5.0) (2026-12-10)


### Features

* **chat:** Prompt size setting for a smaller message box ([#1170](https://github.com/Les-Sherpas/overlord-archive/issues/1170)) ([61fd0e0](https://github.com/Les-Sherpas/overlord-archive/commit/61fd0e046dbdb3974fcf461f0ce2bdf6324b7de7))
* **chat:** the prompt box spans the page to the right pane ([#1172](https://github.com/Les-Sherpas/overlord-archive/issues/1172)) ([43b30ab](https://github.com/Les-Sherpas/overlord-archive/commit/43b30ab74b1fd4e9c688f9a12a07d068eb61c6fe))
* **config:** main session sets its own secrets, authorized per change ([#1181](https://github.com/Les-Sherpas/overlord-archive/issues/1181)) ([b3ad94d](https://github.com/Les-Sherpas/overlord-archive/commit/b3ad94db4fe30c8060ac4fc30edf6d3a2303c913))
* **macos:** Overlord.app has the green telescope icon ([#1176](https://github.com/Les-Sherpas/overlord-archive/issues/1176)) ([6034268](https://github.com/Les-Sherpas/overlord-archive/commit/60342688889030e4bfc4ebc664068ebf3a6caeb7))
* **mcp:** report /api/mcp tool calls to PostHog MCP Analytics ([#1177](https://github.com/Les-Sherpas/overlord-archive/issues/1177)) ([c8b869e](https://github.com/Les-Sherpas/overlord-archive/commit/c8b869e455d6f9e672d4ad051a38b774e99991b2))
* **reading:** draw every Text size step at 1/1.2 of its size ([#1169](https://github.com/Les-Sherpas/overlord-archive/issues/1169)) ([5c4c40e](https://github.com/Les-Sherpas/overlord-archive/commit/5c4c40e5a1f631bf7b33d41c829cd6fce9f1dbb1))
* **reading:** Tight spacing in Settings › Reading ([#1179](https://github.com/Les-Sherpas/overlord-archive/issues/1179)) ([bb8fe0f](https://github.com/Les-Sherpas/overlord-archive/commit/bb8fe0f06f04db3e17aebe874bd620e54377f1fa))
* **shell:** resize the left pane by dragging its edge ([#1173](https://github.com/Les-Sherpas/overlord-archive/issues/1173)) ([6be9880](https://github.com/Les-Sherpas/overlord-archive/commit/6be9880d0833b76ca77da25780ded6c3c2c29794))
* **shell:** session, agent and subagent counts in the status strip ([#1178](https://github.com/Les-Sherpas/overlord-archive/issues/1178)) ([25c8ea9](https://github.com/Les-Sherpas/overlord-archive/commit/25c8ea915c45793186d9dfb40144ff1093aca685))
* **web:** cats walk the whole width of the window ([#1171](https://github.com/Les-Sherpas/overlord-archive/issues/1171)) ([e59c1f7](https://github.com/Les-Sherpas/overlord-archive/commit/e59c1f739a063d06c10d0030df532f2521ad0f99))


### Bug Fixes

* **skills:** add a source over the marketplace its old name left behind ([#1175](https://github.com/Les-Sherpas/overlord-archive/issues/1175)) ([021d7c0](https://github.com/Les-Sherpas/overlord-archive/commit/021d7c0c599f5adbdb9bff1323af8c911854d24d))
* **todos:** pager sits flush with the window's bottom strip ([#1180](https://github.com/Les-Sherpas/overlord-archive/issues/1180)) ([cae077d](https://github.com/Les-Sherpas/overlord-archive/commit/cae077d12b38498aed629c7dbfcca124a3d8e8db))

## [9.4.0](https://github.com/Les-Sherpas/overlord-archive/compare/v9.3.0...v9.4.0) (2026-12-10)


### Features

* **settings:** colour themes imported and exported as YAML ([#1162](https://github.com/Les-Sherpas/overlord-archive/issues/1162)) ([1eac06c](https://github.com/Les-Sherpas/overlord-archive/commit/1eac06c2c42c73452a25e3b515562cdd56259e5c))
* **settings:** default every role to every MCP server and skill ([#1160](https://github.com/Les-Sherpas/overlord-archive/issues/1160)) ([738b2dc](https://github.com/Les-Sherpas/overlord-archive/commit/738b2dccafefa61fda2f713c343ad18addcf47a6))
* **settings:** passkeys under Security, Secrets & backup split into Security and Data ([#1161](https://github.com/Les-Sherpas/overlord-archive/issues/1161)) ([08a1c0d](https://github.com/Les-Sherpas/overlord-archive/commit/08a1c0db11d8d31be6bf6ed5624e08e5d6678d2e))
* **usage:** scrub the week forecast, link accounts to refills ([#1167](https://github.com/Les-Sherpas/overlord-archive/issues/1167)) ([183ebe6](https://github.com/Les-Sherpas/overlord-archive/commit/183ebe6d0abb632db2e4c2da971e7cfef2856245))

## [9.3.0](https://github.com/Les-Sherpas/overlord-archive/compare/v9.2.0...v9.3.0) (2026-12-10)


### Features

* **reading:** JetBrains Mono with ligatures and Nerd Font glyphs as the default reading face ([#1153](https://github.com/Les-Sherpas/overlord-archive/issues/1153)) ([70dc9c5](https://github.com/Les-Sherpas/overlord-archive/commit/70dc9c5849c4db00d4fc58b6074b72c35895fe80))
* **tasks:** never truncate a task's title; its age leads the summary line ([#1154](https://github.com/Les-Sherpas/overlord-archive/issues/1154)) ([7f52e92](https://github.com/Les-Sherpas/overlord-archive/commit/7f52e92eafaf85880faf744121d48d5e41017328))


### Bug Fixes

* **macos:** harden OverlordCore signing key handling and uninstall ([#1157](https://github.com/Les-Sherpas/overlord-archive/issues/1157)) ([5f396d7](https://github.com/Les-Sherpas/overlord-archive/commit/5f396d7fa7c38b0008e37bc89897c51afcac0b8f))
* **macos:** keep privacy grants across upgrades with a stable signed OverlordCore.app ([#1152](https://github.com/Les-Sherpas/overlord-archive/issues/1152)) ([b49be5f](https://github.com/Les-Sherpas/overlord-archive/commit/b49be5f553ef957c0a80353148ce2d34046e1d3c))
* **skills:** keep both of two concurrent skill toggles ([#1158](https://github.com/Les-Sherpas/overlord-archive/issues/1158)) ([3de774d](https://github.com/Les-Sherpas/overlord-archive/commit/3de774d3a3437ff27dd5f29eb9af88e4845c82c4))
* **web:** square the active nav item's left border ([#1159](https://github.com/Les-Sherpas/overlord-archive/issues/1159)) ([cc1391b](https://github.com/Les-Sherpas/overlord-archive/commit/cc1391bce1beb6cd97f8ba82be214373fe1eaece))

## [9.2.0](https://github.com/Les-Sherpas/overlord-archive/compare/v9.1.0...v9.2.0) (2026-12-09)


### Features

* **settings:** turn the skills of a source on or off ([#1147](https://github.com/Les-Sherpas/overlord-archive/issues/1147)) ([43bfe5d](https://github.com/Les-Sherpas/overlord-archive/commit/43bfe5d65693e13feed950420356082b202af977))
* **upgrade:** follow the move of overlord and mimic to Les-Sherpas ([#1151](https://github.com/Les-Sherpas/overlord-archive/issues/1151)) ([273411a](https://github.com/Les-Sherpas/overlord-archive/commit/273411a1edeb68284eddea646ee702cb4b28bc32))


### Bug Fixes

* **release:** the tap takes the runtime tarball and SHA256SUMS ([#1137](https://github.com/Les-Sherpas/overlord-archive/issues/1137)) ([1875867](https://github.com/Les-Sherpas/overlord-archive/commit/18758673e616af2b4a482f65b998a4fa0d6d54b5))

## [9.1.0](https://github.com/Les-Sherpas/overlord-archive/compare/v9.0.1...v9.1.0) (2026-12-09)


### Features

* **brief:** Keep in mind as a stack of notes ([#1140](https://github.com/Les-Sherpas/overlord-archive/issues/1140)) ([8650493](https://github.com/Les-Sherpas/overlord-archive/commit/865049330488c32c4e866a3bca8a62eed4dfe1e8))
* **notify:** the inbox replaces toasts ([#1143](https://github.com/Les-Sherpas/overlord-archive/issues/1143)) ([23cf25f](https://github.com/Les-Sherpas/overlord-archive/commit/23cf25fcba055192a191e082ea81b2745b437f9c))


### Bug Fixes

* **brief,voice-input:** Cite explains a missing main session; one source for the omp version ([#1141](https://github.com/Les-Sherpas/overlord-archive/issues/1141)) ([203d29e](https://github.com/Les-Sherpas/overlord-archive/commit/203d29ef407fc582a5e451341ace3382a1923d37))
* **ci-main:** the fix ticket knows its repo, and an already-cut release is not a red main ([#1133](https://github.com/Les-Sherpas/overlord-archive/issues/1133)) ([470794b](https://github.com/Les-Sherpas/overlord-archive/commit/470794bd72b933eea43b4872e4d63b64b4478003))
* **composer:** one model and thinking chip, its popover anchored, contained and dismissable ([#1135](https://github.com/Les-Sherpas/overlord-archive/issues/1135)) ([71c454a](https://github.com/Les-Sherpas/overlord-archive/commit/71c454a455b1d9e903e1638192c58953deb588f7))
* **db:** two first opens of a fresh database never see 'database is locked' ([#1145](https://github.com/Les-Sherpas/overlord-archive/issues/1145)) ([b954003](https://github.com/Les-Sherpas/overlord-archive/commit/b954003060784e015d98fe1dd907919a84616a09))
* **inbox:** Keep in mind notes stay in the Brief ([#1142](https://github.com/Les-Sherpas/overlord-archive/issues/1142)) ([57c4910](https://github.com/Les-Sherpas/overlord-archive/commit/57c49106fa5d166004462768ccc9ca998cb8ba53))
* **upgrade:** Vigie restarts and is verified after an upgrade ([#1144](https://github.com/Les-Sherpas/overlord-archive/issues/1144)) ([b120d1f](https://github.com/Les-Sherpas/overlord-archive/commit/b120d1f4d62403e31f3c99af091b217b3c1b411b))
* **voice-input:** plain wording for the speech model and omp requirement ([#1136](https://github.com/Les-Sherpas/overlord-archive/issues/1136)) ([4957806](https://github.com/Les-Sherpas/overlord-archive/commit/49578067cca2a0b5f96d81af3363d6ade8152646))
* **voice-input:** the microphone worklet is a same-origin asset, allowed by the app's CSP ([#1138](https://github.com/Les-Sherpas/overlord-archive/issues/1138)) ([9d14abc](https://github.com/Les-Sherpas/overlord-archive/commit/9d14abcc914333b38ddd0194acd4706812a91af2))

## [9.0.1](https://github.com/Les-Sherpas/overlord-archive/compare/v9.0.0...v9.0.1) (2026-12-09)


### Bug Fixes

* **release:** cut resumes after the release PR merged, never self-admin-merges ([#1126](https://github.com/Les-Sherpas/overlord-archive/issues/1126)) ([7e0e09a](https://github.com/Les-Sherpas/overlord-archive/commit/7e0e09a044f1fcb08c3e322e3b9d3d10b50fa102))
* **vigie:** client contract follows the pinned Vigie, checked in CI ([#1131](https://github.com/Les-Sherpas/overlord-archive/issues/1131)) ([bae8e63](https://github.com/Les-Sherpas/overlord-archive/commit/bae8e63a788fa5e3caea85657792adf2cd2a9693))
* **voice:** the Voice carry logs why it settled ([#1127](https://github.com/Les-Sherpas/overlord-archive/issues/1127)) ([03dc96b](https://github.com/Les-Sherpas/overlord-archive/commit/03dc96b5b89c553f69e2488f717b799f786a8c76))

## [9.0.0](https://github.com/Les-Sherpas/overlord-archive/compare/v8.6.0...v9.0.0) (2026-12-09)

### ⚠ BREAKING CHANGES

* Overlord no longer writes skills into the agent dir; add a skill source in Settings > Skills (the default one is spare-cycles/overlord-skills). Stamped copies earlier releases wrote are removed at launch.

### Features

* **voice-input:** push to talk with a local Parakeet model ([#1124](https://github.com/Les-Sherpas/overlord-archive/issues/1124)) ([01b984f](https://github.com/Les-Sherpas/overlord-archive/commit/01b984f94ec472be1f251d742743de7494b699f6))
* **voice:** one source of truth, read with overlord voice ([#1122](https://github.com/Les-Sherpas/overlord-archive/issues/1122)) ([bb42efd](https://github.com/Les-Sherpas/overlord-archive/commit/bb42efd169af359d5b2c141d19b280e8abf5cb37))
* **skills:** skills come from optional sources, the default is spare-cycles/overlord-skills ([#1121](https://github.com/Les-Sherpas/overlord-archive/issues/1121)) ([d9286ed](https://github.com/Les-Sherpas/overlord-archive/commit/d9286ed7048406990041c534cca5896860b6e005))
* **prompts:** the user's name is a setting, nothing personal is hard-coded, prompts compressed ([#1123](https://github.com/Les-Sherpas/overlord-archive/issues/1123)) ([f5bc0de](https://github.com/Les-Sherpas/overlord-archive/commit/f5bc0def26726cd2f5dd419102be40422b5edc6b))
* **web:** composer grows to 5 lines and keeps each chat's draft ([#1119](https://github.com/Les-Sherpas/overlord-archive/issues/1119)) ([8b6831e](https://github.com/Les-Sherpas/overlord-archive/commit/8b6831e4f819ed816d3db618c2a010c241e27812))
* **settings:** shorten every setting description to two or three sentences ([#1120](https://github.com/Les-Sherpas/overlord-archive/issues/1120)) ([7f012a9](https://github.com/Les-Sherpas/overlord-archive/commit/7f012a9332a3a3dffed9040499ab6f73600bc1fb))
* **settings:** MCP panel puts Overlord on top, splits row actions, no side scroll ([#1118](https://github.com/Les-Sherpas/overlord-archive/issues/1118)) ([4a92e39](https://github.com/Les-Sherpas/overlord-archive/commit/4a92e39184b4c92979f25e896380184a987766dc))
* **guard:** admin-merge refusal becomes the user's ladder, on by default ([#1092](https://github.com/Les-Sherpas/overlord-archive/issues/1092)) ([69af2ee](https://github.com/Les-Sherpas/overlord-archive/commit/69af2ee24441f3455c361871ab2d04e51885e8f8))
* **merge:** a red head is never ready, reviewed or left waiting ([#1108](https://github.com/Les-Sherpas/overlord-archive/issues/1108)) ([90a9034](https://github.com/Les-Sherpas/overlord-archive/commit/90a903403473eb74fbc991ce50ab7d81a4cca6b7))

### Bug Fixes

* **db:** two writers on one database never see 'database is locked' ([#1116](https://github.com/Les-Sherpas/overlord-archive/issues/1116)) ([4b45828](https://github.com/Les-Sherpas/overlord-archive/commit/4b45828091f09173f760c2dd7228a86efdda3e42))
* **merge:** a slot whose migration steps collide with main is not callable ([#1117](https://github.com/Les-Sherpas/overlord-archive/issues/1117)) ([f8dbceb](https://github.com/Les-Sherpas/overlord-archive/commit/f8dbceb5e07c9f743fb596e2118b49d624c92289))
* **reviewer:** an idle reviewer holding a review is nudged, then replaced ([#1096](https://github.com/Les-Sherpas/overlord-archive/issues/1096)) ([bfaba81](https://github.com/Les-Sherpas/overlord-archive/commit/bfaba817afe04b6e20b2c8617a03a1e76166e7c7))

## [8.6.0](https://github.com/Les-Sherpas/overlord-archive/compare/v8.5.0...v8.6.0) (2026-12-09)

### Features

* **prompts:** split the Lead's SOUL into Lead System and Lead Personality ([#1088](https://github.com/Les-Sherpas/overlord-archive/issues/1088)) ([f7a0ef6](https://github.com/Les-Sherpas/overlord-archive/commit/f7a0ef6559feb8eb5e326463e8bf7ce5c705070a))
* **mcp:** tool descriptions come from verb help, in tool terms, linted ([#1086](https://github.com/Les-Sherpas/overlord-archive/issues/1086)) ([e2b4c5d](https://github.com/Les-Sherpas/overlord-archive/commit/e2b4c5d3019dd786c1823a811457d0d7d6ffc0aa))
* **web:** the composer, command-bar design ([#1097](https://github.com/Les-Sherpas/overlord-archive/issues/1097)) ([581b664](https://github.com/Les-Sherpas/overlord-archive/commit/581b664f256580a8e4fbca2917f914ae542c27af))

### Bug Fixes

* **web:** the task table's PR column reads closed, expired and same-numbered PRs right ([#1101](https://github.com/Les-Sherpas/overlord-archive/issues/1101)) ([f95aed9](https://github.com/Les-Sherpas/overlord-archive/commit/f95aed966ba85c887c4f3ff5947ce0cef6108f19))
* **reviewer:** a pinned review is dispatched, queued and escalated, never parked ([#1102](https://github.com/Les-Sherpas/overlord-archive/issues/1102)) ([67a0e08](https://github.com/Les-Sherpas/overlord-archive/commit/67a0e0801bb52b0059081cbbc255c349a0670d64))
* **merge:** ignored checks are a setting, and a callable notice is recorded once sent ([#1111](https://github.com/Les-Sherpas/overlord-archive/issues/1111)) ([d6fce1d](https://github.com/Les-Sherpas/overlord-archive/commit/d6fce1daf062093983b22d9cdfae46d2d454b966))
* **merge:** a slot that becomes callable tells the orchestrator ([#1110](https://github.com/Les-Sherpas/overlord-archive/issues/1110)) ([b68cdd1](https://github.com/Les-Sherpas/overlord-archive/commit/b68cdd17596349b59307aff3fd64870f8e24120b))
* **merge:** a slot's head is a full sha, and the same commit never re-asks a review ([#1109](https://github.com/Les-Sherpas/overlord-archive/issues/1109)) ([40b5f83](https://github.com/Les-Sherpas/overlord-archive/commit/40b5f8309aea4cb94d286c68080ca4503679d3d3))
* **brief:** a note reads once, toggles on its chevron, and stays still ([#1106](https://github.com/Les-Sherpas/overlord-archive/issues/1106)) ([d794c24](https://github.com/Les-Sherpas/overlord-archive/commit/d794c24344b5b805bb2ea5bedf5173ba2034c8df))
* **progress:** calibrated progress from milestones, with an eval ([#1099](https://github.com/Les-Sherpas/overlord-archive/issues/1099)) ([28b44de](https://github.com/Les-Sherpas/overlord-archive/commit/28b44decbd82512d8476fd58e544bf9b80428f6d))
* **web:** the composer is one row, as designed ([#1104](https://github.com/Les-Sherpas/overlord-archive/issues/1104)) ([7848d2b](https://github.com/Les-Sherpas/overlord-archive/commit/7848d2b422743585403ee6bb0625dde32d9c4423))
* **web:** the icon rail has no counts and one gap from the top ([#1105](https://github.com/Les-Sherpas/overlord-archive/issues/1105)) ([303dd8b](https://github.com/Les-Sherpas/overlord-archive/commit/303dd8ba048e2bc59f5303e63bfff24f9132a0b3))
* **prompts:** name tool arguments in snake_case ([#1103](https://github.com/Les-Sherpas/overlord-archive/issues/1103)) ([6d0078f](https://github.com/Les-Sherpas/overlord-archive/commit/6d0078f2fba7a6c0975556e7486444aba2e0d20d))
* **notices:** name the tool, not a shell verb ([#1100](https://github.com/Les-Sherpas/overlord-archive/issues/1100)) ([fb077f4](https://github.com/Les-Sherpas/overlord-archive/commit/fb077f46c4c49ca9732b7e1534a4729f0d6de568))
* **merge:** unattached slots no longer block ready ones ([#1082](https://github.com/Les-Sherpas/overlord-archive/issues/1082)) ([cfbcb04](https://github.com/Les-Sherpas/overlord-archive/commit/cfbcb0495935ef38387505ab2105f8b64049f8d0))
* **pins:** a one-sentence note's body stays empty; the MCP login pin keeps its names whole ([#1089](https://github.com/Les-Sherpas/overlord-archive/issues/1089)) ([89078e3](https://github.com/Les-Sherpas/overlord-archive/commit/89078e3d3204240c0ce5d21006e507b24393c27d))
* **web:** a pin wait names the note's title and draws its Markdown body apart ([#1098](https://github.com/Les-Sherpas/overlord-archive/issues/1098)) ([9393c38](https://github.com/Les-Sherpas/overlord-archive/commit/9393c3806ccea9eecc468d17bc416c1c90bd4210))
* **release:** the release commit lands, syncs past its squash merge, and tags even when main moved ([b8c365c](https://github.com/Les-Sherpas/overlord-archive/commit/b8c365cfa7a8f339c9190892dec0c5e759060274))

### Code Refactoring

* **release:** release recipes run through one Python CLI with a Rich progress bar and an --agent report ([#1113](https://github.com/Les-Sherpas/overlord-archive/issues/1113)) ([e274694](https://github.com/Les-Sherpas/overlord-archive/commit/e27469404867377b36bafbf45ec8b52acae45fe8))

## [8.5.0](https://github.com/Les-Sherpas/overlord-archive/compare/v8.4.0...v8.5.0) (2026-12-09)

### Features

* **release:** prompts consistency, usage forecast, note titles and pins polish ([71a48d7](https://github.com/Les-Sherpas/overlord-archive/commit/71a48d701796bb6eb3a308d4e5d8896b2570c759))
* **web:** merge state in the task table's PR column ([#1087](https://github.com/Les-Sherpas/overlord-archive/issues/1087)) ([3be9925](https://github.com/Les-Sherpas/overlord-archive/commit/3be992528abe139a839b3345b021b7c90d14a9cf))

### Bug Fixes

* **web:** one spacing rhythm for the left rail ([#1090](https://github.com/Les-Sherpas/overlord-archive/issues/1090)) ([e981342](https://github.com/Les-Sherpas/overlord-archive/commit/e9813420c83f96b34eee2d69700fd892049ecde1))

## [8.4.0](https://github.com/Les-Sherpas/overlord-archive/compare/v8.3.0...v8.4.0) (2026-12-09)

### Features

* **merge:** squash merges land Conventional Commit subjects for release-please ([#1075](https://github.com/Les-Sherpas/overlord-archive/issues/1075)) ([85c77ec](https://github.com/Les-Sherpas/overlord-archive/commit/85c77ecd9452fb480cd44ba77365911d015a89d8))

### Bug Fixes

* **prompts:** ship the /voice skill; every prompt template's placeholders pinned by tests ([#1078](https://github.com/Les-Sherpas/overlord-archive/issues/1078)) ([1d9bc58](https://github.com/Les-Sherpas/overlord-archive/commit/1d9bc585e1ea40ce28adca490d40c81768a43ef5))

## [8.3.0](https://github.com/Les-Sherpas/overlord-archive/compare/v8.2.0...v8.3.0) (2026-12-08)


### Features

* **tasks:** the task detail shows the ticket's history as a newest-first timeline (migration 54) ([#1068](https://github.com/Les-Sherpas/overlord-archive/issues/1068))
* **tasks:** task notes render as Markdown in the detail pane, one plain line in rows ([#1061](https://github.com/Les-Sherpas/overlord-archive/issues/1061))
* **brief:** Keep in mind notes are Markdown, multi-line, up to 1200 characters ([#1063](https://github.com/Les-Sherpas/overlord-archive/issues/1063))
* **merge:** merge slots replace merge tickets: a session orders a slot early, gets its number, and is called by the orchestrator (migration 55); sessions re-read their briefs after the upgrade ([#1069](https://github.com/Les-Sherpas/overlord-archive/issues/1069))
* **guard:** the strike system is removed, guard refusals stay (migration 53) ([#1065](https://github.com/Les-Sherpas/overlord-archive/issues/1065))
* **release:** releases are built on Woodpecker: macOS on the Mac agent, release-please and the Homebrew tap on Linux ([#1067](https://github.com/Les-Sherpas/overlord-archive/issues/1067))
* **ci:** macOS workflows hold no host state and pass no token on git's command line ([#1071](https://github.com/Les-Sherpas/overlord-archive/issues/1071))
* **mcp:** one quiet Medium Keep in mind pin lists expired MCP logins, only for servers a role uses ([#1060](https://github.com/Les-Sherpas/overlord-archive/issues/1060))
* **ci-main:** follow main's CI on Woodpecker; delete main.yml ([#1062](https://github.com/Les-Sherpas/overlord-archive/issues/1062)) ([78de04b](https://github.com/Les-Sherpas/overlord-archive/commit/78de04b35fa90b8928afd38a4ffdeea60d4e4655))
* **ci-main:** tell main's session when a push never got a Woodpecker status ([#1064](https://github.com/Les-Sherpas/overlord-archive/issues/1064)) ([f3ca99a](https://github.com/Les-Sherpas/overlord-archive/commit/f3ca99a3d8d25a0064ba5ac1cdb2f0c1a20a91bd))

### Bug Fixes

* **files:** the viewer no longer crops content in Full screen; wide tables and code reflow ([#1066](https://github.com/Les-Sherpas/overlord-archive/issues/1066))

### Upgrade notes

* Three database migrations (53-55) run on the first start of 8.3.0: strikes dropped, task history added, merge tickets converted to merge slots.
* The merge flow changes: `merge_request` and `merge_withdraw` are gone; sessions use `merge_order`, `merge_attach`, `merge_update`, `merge_cancel`. Sessions briefed before the upgrade still name `merge_request` until re-briefed.

## [8.2.0](https://github.com/Les-Sherpas/overlord-archive/compare/v8.1.0...v8.2.0) (2026-12-08)


### Features

* **upgrade:** choose the update channel like Mimic: spare-cycles releases or the Les-Sherpas Homebrew tap ([#1050](https://github.com/Les-Sherpas/overlord-archive/issues/1050)) ([7fa9c51](https://github.com/Les-Sherpas/overlord-archive/commit/7fa9c51136cf4765996528bfce5e1b022893532e))
* **brief:** Cite button on Keep in mind notes ([#1051](https://github.com/Les-Sherpas/overlord-archive/issues/1051)) ([f994845](https://github.com/Les-Sherpas/overlord-archive/commit/f994845731628c98d9de70c768ae0b4e499723f8))
* **panel:** Restart overlord below Sign out, with a confirmation modal ([#1052](https://github.com/Les-Sherpas/overlord-archive/issues/1052)) ([21d4880](https://github.com/Les-Sherpas/overlord-archive/commit/21d4880e31ea026a2d53d286b09138b8483a2b36))
* **web:** Tasks ID column first, ticket id copies on click ([#1053](https://github.com/Les-Sherpas/overlord-archive/issues/1053)) ([459aea3](https://github.com/Les-Sherpas/overlord-archive/commit/459aea3bd8cd783517bcd72a8e07cd00593ea456))
* **panel:** every right-side panel opens as a tab of the right dock ([#1055](https://github.com/Les-Sherpas/overlord-archive/issues/1055)) ([6015aad](https://github.com/Les-Sherpas/overlord-archive/commit/6015aadaf6c1d0e19b47870a741a023446b88d1d))
* **omp:** sessions run the user's omp and share its per-user root (browser relay, natives) ([#1058](https://github.com/Les-Sherpas/overlord-archive/issues/1058)) ([a55d60c](https://github.com/Les-Sherpas/overlord-archive/commit/a55d60c556a51e8c3bd8b558069fb915c99c7b85))


### Bug Fixes

* **composer:** show a pasted image at once, hold Send while it is prepared, drop a repeated paste ([#1054](https://github.com/Les-Sherpas/overlord-archive/issues/1054)) ([d091914](https://github.com/Les-Sherpas/overlord-archive/commit/d09191492f549a7cab78ed0dc8211a50324847f8))
* **mcp:** MCP logins are omp's: the page says what omp says, a dead login is a note, a login reloads the sessions ([#1057](https://github.com/Les-Sherpas/overlord-archive/issues/1057)) ([bc0ebc8](https://github.com/Les-Sherpas/overlord-archive/commit/bc0ebc8de42da6572386ddcabc5ff97812e66c49))


## [8.1.0](https://github.com/Les-Sherpas/overlord-archive/compare/v8.0.0...v8.1.0) (2026-12-08)


### Features

* **supervisor:** a session can wait on the main session's answer without idle nudges ([#1049](https://github.com/Les-Sherpas/overlord-archive/issues/1049)) ([6532a06](https://github.com/Les-Sherpas/overlord-archive/commit/6532a06416be2dae536e72893eecd21c9519100c))


### Bug Fixes

* **inbox:** a delegating todo no longer blanks the Inbox ([#1046](https://github.com/Les-Sherpas/overlord-archive/issues/1046)) ([eccd2af](https://github.com/Les-Sherpas/overlord-archive/commit/eccd2af306f2cb900d56e53f21534ee0f5ea37d0))
* **settings:** role access is stored, reaches resumed sessions, and the page says which session awaits a restart ([#1048](https://github.com/Les-Sherpas/overlord-archive/issues/1048)) ([1d6a28b](https://github.com/Les-Sherpas/overlord-archive/commit/1d6a28b9207a11b6b22ca4931ea8ee1d448d545f))

## [8.0.0](https://github.com/Les-Sherpas/overlord-archive/compare/v7.4.0...v8.0.0) (2026-12-08)


### ⚠ BREAKING CHANGES

* **inbox:** no To check list, no todo review: scout findings are todos at once ([#1041](https://github.com/Les-Sherpas/overlord-archive/issues/1041))

### Features

* **inbox:** no To check list, no todo review: scout findings are todos at once ([#1041](https://github.com/Les-Sherpas/overlord-archive/issues/1041)) ([ba27f49](https://github.com/Les-Sherpas/overlord-archive/commit/ba27f49973b8bea01867e7df2070eb6f98c350ad))
* **settings:** friendly cron editor and readable Schedules screen ([#1044](https://github.com/Les-Sherpas/overlord-archive/issues/1044)) ([e1e57da](https://github.com/Les-Sherpas/overlord-archive/commit/e1e57da5ef22cb2b96a59a170a3ded07b63e473a))
* **settings:** MCP servers, skills and per-role access page ([#1045](https://github.com/Les-Sherpas/overlord-archive/issues/1045)) ([647872e](https://github.com/Les-Sherpas/overlord-archive/commit/647872e04310420bea7a84d0457afd82f7417f14))


### Bug Fixes

* **chat:** no ghost copy of a message naming a skill mid-sentence ([#1043](https://github.com/Les-Sherpas/overlord-archive/issues/1043)) ([b6d8644](https://github.com/Les-Sherpas/overlord-archive/commit/b6d8644b3cb98653a4fc779e1e53c0569baa057b))

## [7.4.0](https://github.com/Les-Sherpas/overlord-archive/compare/v7.3.0...v7.4.0) (2026-12-07)


### Features

* **chat:** /new starts a fresh conversation ([#1039](https://github.com/Les-Sherpas/overlord-archive/issues/1039)) ([6095ab1](https://github.com/Les-Sherpas/overlord-archive/commit/6095ab17fe1535ccd52c78fbfd693ea6483a0060))
* **chat:** attach any file to a prompt, a large video included, or say why not ([#1040](https://github.com/Les-Sherpas/overlord-archive/issues/1040)) ([7bcc1ef](https://github.com/Les-Sherpas/overlord-archive/commit/7bcc1ef00809b2f871305a7b77af992d953ab48b))


### Bug Fixes

* **chat:** @ mentions list folders, filter by path, and say when nothing matches ([#1038](https://github.com/Les-Sherpas/overlord-archive/issues/1038)) ([4cb7a26](https://github.com/Les-Sherpas/overlord-archive/commit/4cb7a262b39a203f46689ab11a4e48c3734c921c))
* **chat:** /tree rewinds the conversation view, not only the agent's leaf ([#1036](https://github.com/Les-Sherpas/overlord-archive/issues/1036)) ([acfd900](https://github.com/Les-Sherpas/overlord-archive/commit/acfd9004811529d23ca3cb958b674d9490b8aa34))

## [7.3.0](https://github.com/Les-Sherpas/overlord-archive/compare/v7.2.0...v7.3.0) (2026-12-07)


### Features

* **web:** settings never paint text yellow or red; callouts only when it matters ([#1032](https://github.com/Les-Sherpas/overlord-archive/issues/1032)) ([7a5ac8e](https://github.com/Les-Sherpas/overlord-archive/commit/7a5ac8ee8e58b27536e85261faa837161e714f2a))


### Bug Fixes

* **web:** drop the main session's row from the Brief tab ([#1033](https://github.com/Les-Sherpas/overlord-archive/issues/1033)) ([2118822](https://github.com/Les-Sherpas/overlord-archive/commit/21188227f6fb30cdc91fddad9f904d83e38181a4))

## [7.2.0](https://github.com/Les-Sherpas/overlord-archive/compare/v7.1.1...v7.2.0) (2026-12-07)


### Features

* a Merge train column in the Tasks table, from a train id on the table row ([#1016](https://github.com/Les-Sherpas/overlord-archive/issues/1016)) ([e87230a](https://github.com/Les-Sherpas/overlord-archive/commit/e87230ae1a3717095b16bf4a6112d554ab383a7e))
* **docker:** bring Vigie into the compose, behind a profile ([#1024](https://github.com/Les-Sherpas/overlord-archive/issues/1024)) ([6b0a3e8](https://github.com/Les-Sherpas/overlord-archive/commit/6b0a3e895d7ebe2e0838104cf641b83361c59e45))
* **memory:** local hybrid memory (BM25 + vectors, RRF, rerank) as the default backend ([#1030](https://github.com/Les-Sherpas/overlord-archive/issues/1030)) ([84f7faf](https://github.com/Les-Sherpas/overlord-archive/commit/84f7faf6d9392e5c2f86a5f7cf7971cb85f560f8))
* **panel:** progress behind an Experimental flag (off), and an Experimental settings section ([#1026](https://github.com/Les-Sherpas/overlord-archive/issues/1026)) ([fea5b34](https://github.com/Les-Sherpas/overlord-archive/commit/fea5b34b147ae5cc86ebb595e79e7a897b58abb8))
* **web:** ticket panel drops its label column, values take the full width ([#1029](https://github.com/Les-Sherpas/overlord-archive/issues/1029)) ([5e0e680](https://github.com/Les-Sherpas/overlord-archive/commit/5e0e68062df9f7d4567ce1f592eb04f3980731ed))


### Bug Fixes

* **docker:** install rsync and the other runtime programs the image lacked; doctor and boot check them ([#1027](https://github.com/Les-Sherpas/overlord-archive/issues/1027)) ([dfa9e25](https://github.com/Les-Sherpas/overlord-archive/commit/dfa9e258fec960fca0ef71f8c111cb39aa154f8e))

## [7.1.1](https://github.com/Les-Sherpas/overlord-archive/compare/v7.1.0...v7.1.1) (2026-12-07)


### Bug Fixes

* **docker:** tailscale follows overlord restarts; document the deploy command ([#1022](https://github.com/Les-Sherpas/overlord-archive/issues/1022)) ([61da488](https://github.com/Les-Sherpas/overlord-archive/commit/61da488823fa37b4eb0320f18de4d0c48ef79a04))
* **sessions:** record a spawned session's row before its child starts, so its MCP discovery finds its tools ([#1023](https://github.com/Les-Sherpas/overlord-archive/issues/1023)) ([c191598](https://github.com/Les-Sherpas/overlord-archive/commit/c19159840e006ec066eb5a4462ce7ddb2922bc9d))
* **web:** unit tests time out at 20 s, not vitest's 5 s, so CI's slow coverage run stops flaking the inbox selection test ([#1020](https://github.com/Les-Sherpas/overlord-archive/issues/1020)) ([72484d5](https://github.com/Les-Sherpas/overlord-archive/commit/72484d52e20003f0e1237ca116ca61214e57c1b6))

## [7.1.0](https://github.com/Les-Sherpas/overlord-archive/compare/v7.0.0...v7.1.0) (2026-12-07)


### Features

* **alerts:** host alerts over the API, drawn in the Alerts band ([#1018](https://github.com/Les-Sherpas/overlord-archive/issues/1018)) ([26e6895](https://github.com/Les-Sherpas/overlord-archive/commit/26e6895dcc400a78496e09cb23cabee5b07375e3))
* **web:** chat minimap a third as wide, markers on the right ([#1012](https://github.com/Les-Sherpas/overlord-archive/issues/1012)) ([0466c46](https://github.com/Les-Sherpas/overlord-archive/commit/0466c46897d3f8996c72e97f5f0104783a74c3da))


### Bug Fixes

* **web:** navigate without waiting on page reads, and show a wait while a chat loads ([#1015](https://github.com/Les-Sherpas/overlord-archive/issues/1015)) ([5ca2f84](https://github.com/Les-Sherpas/overlord-archive/commit/5ca2f8471e05dee0c7deb48a302ce11d5419f16c))

## [7.0.0](https://github.com/Les-Sherpas/overlord-archive/compare/v6.6.0...v7.0.0) (2026-12-07)


### ⚠ BREAKING CHANGES

* **vigie:** Integrations settings tab; to-dos only through Vigie, native to-do store removed ([#1011](https://github.com/Les-Sherpas/overlord-archive/issues/1011))

### Features

* **docker:** run Overlord in Docker over Tailscale; drop Raven leftovers ([#1007](https://github.com/Les-Sherpas/overlord-archive/issues/1007)) ([7dee0d3](https://github.com/Les-Sherpas/overlord-archive/commit/7dee0d39df077067630f07b6d92ced651012a8bd))
* **doctor:** install Vigie from its private release (pin vigie 0.1.0) ([#1002](https://github.com/Les-Sherpas/overlord-archive/issues/1002)) ([9aa8c48](https://github.com/Les-Sherpas/overlord-archive/commit/9aa8c489abaf53c6396e0568dee8c6d8cb235eda))
* **mimic:** read /status and /requests from the gateway when Mimic is on another host ([#1010](https://github.com/Les-Sherpas/overlord-archive/issues/1010)) ([2cde807](https://github.com/Les-Sherpas/overlord-archive/commit/2cde807a84645d7f0ac027cfc70d8ecdf0331c25))
* **sessions:** one skill source, lean MCP set per profile, scout failures told once per episode ([#997](https://github.com/Les-Sherpas/overlord-archive/issues/997)) ([6588d0e](https://github.com/Les-Sherpas/overlord-archive/commit/6588d0e838938c6716dde3e9985e45968f3d3132))
* **vigie:** Integrations settings tab; to-dos only through Vigie, native to-do store removed ([#1011](https://github.com/Les-Sherpas/overlord-archive/issues/1011)) ([3a36660](https://github.com/Les-Sherpas/overlord-archive/commit/3a36660a3eb83c54eea123d78ea2880a59340d49))


### Bug Fixes

* **ci:** web-e2e on main: Vigie read secret, no-Vigie mode, settings spec under the dock ([#999](https://github.com/Les-Sherpas/overlord-archive/issues/999)) ([83bb45c](https://github.com/Les-Sherpas/overlord-archive/commit/83bb45cd3f1fc75f3100d44d0fa6138ab0d80a39))
* **cli:** --repo owner/name resolves for a client that sent no working directory ([#1008](https://github.com/Les-Sherpas/overlord-archive/issues/1008)) ([d118177](https://github.com/Les-Sherpas/overlord-archive/commit/d11817731465b458fbf60cbadc92663b2f4b080a))
* **mcp-auth:** ask omp whether an MCP server needs a login ([#1009](https://github.com/Les-Sherpas/overlord-archive/issues/1009)) ([f8841d1](https://github.com/Les-Sherpas/overlord-archive/commit/f8841d1a4216219360c40a084f97e61cecce4214))
* **sessions:** per-workspace MCP overlay files, deleted when the setting is emptied ([#998](https://github.com/Les-Sherpas/overlord-archive/issues/998)) ([4c74c03](https://github.com/Les-Sherpas/overlord-archive/commit/4c74c033e122e25f661cd574d5eaecc987464a35))
* **test:** main's rust job: mesh hang-up test is Linux-safe, nextest runs every test ([#1005](https://github.com/Les-Sherpas/overlord-archive/issues/1005)) ([38326f0](https://github.com/Les-Sherpas/overlord-archive/commit/38326f062f58e59d02d6c604986dde092a9e3c12))
* **test:** the apply-defaults test tolerates a build dir outside the checkout (CI) ([#1006](https://github.com/Les-Sherpas/overlord-archive/issues/1006)) ([403e243](https://github.com/Les-Sherpas/overlord-archive/commit/403e2437a048b2a7f993ce66d824408a7b9c85a3))
* **web:** a leaving list row closes its gap with its fade ([#995](https://github.com/Les-Sherpas/overlord-archive/issues/995)) ([4e1bb73](https://github.com/Les-Sherpas/overlord-archive/commit/4e1bb73029a8dd724f06b0c086f4454d6766f406))
* **web:** main's e2e: ask card's shortcut contrast, Big latency spec waits for the joined stream ([#1003](https://github.com/Les-Sherpas/overlord-archive/issues/1003)) ([bae00d3](https://github.com/Les-Sherpas/overlord-archive/commit/bae00d3c1e4697739220f6ae1ded345af523ee36))
* **web:** the folded rail's home takes its clicks ([#1000](https://github.com/Les-Sherpas/overlord-archive/issues/1000)) ([346a5e7](https://github.com/Les-Sherpas/overlord-archive/commit/346a5e717d75befb37ad4ea006efbf87e1519bbb))

## [6.6.0](https://github.com/Les-Sherpas/overlord-archive/compare/v6.5.0...v6.6.0) (2026-12-06)


### Features

* **brief:** speed-over-history, agent-native-code, decide-yourself ask; cut the worker brief ([#973](https://github.com/Les-Sherpas/overlord-archive/issues/973)) ([0b98d64](https://github.com/Les-Sherpas/overlord-archive/commit/0b98d64631c359253b831c635135980c004ce5fa))
* **guard:** judge the git target, not the command text; add history-rewrite candidates ([#975](https://github.com/Les-Sherpas/overlord-archive/issues/975)) ([23d5e90](https://github.com/Les-Sherpas/overlord-archive/commit/23d5e90d0ff0b6b0fb6b96d6c1c5500c603d9eee))
* **lavish:** artifacts in the right dock, cited into the author's chat ([#992](https://github.com/Les-Sherpas/overlord-archive/issues/992)) ([df7b9b9](https://github.com/Les-Sherpas/overlord-archive/commit/df7b9b9d87f30b3bf24c5c6a716fdde158089c32))
* **lavish:** overlord lavish design/playbook with Overlord's design block; design rule publishes to Overlord ([#974](https://github.com/Les-Sherpas/overlord-archive/issues/974)) ([d6c082e](https://github.com/Les-Sherpas/overlord-archive/commit/d6c082ead8a60aac9b087a4660ab98ee2d633902))
* **merge:** merge trains: one PR carries several, one review and one grant merge them all ([#989](https://github.com/Les-Sherpas/overlord-archive/issues/989)) ([b9dcbfb](https://github.com/Les-Sherpas/overlord-archive/commit/b9dcbfb28b8c60e0084eeb46561a5fc6f3ebc672))
* **scout:** scans message the main session only for decisions; unclear goes to the Inbox's To check list ([#977](https://github.com/Les-Sherpas/overlord-archive/issues/977)) ([f635189](https://github.com/Les-Sherpas/overlord-archive/commit/f635189ab1d738b4c111e4298ccd3c1141cdac7c))
* **vigie:** the Overlord side of Vigie: client, forwarding, events, e2e, cutover/rollback/bundle ([#991](https://github.com/Les-Sherpas/overlord-archive/issues/991)) ([cf573ad](https://github.com/Les-Sherpas/overlord-archive/commit/cf573adc03b15eae281c11b7a6278d9f991f94fa))
* **web:** one right dock: Brief, Files, Ticket and Artifacts as tabs ([#970](https://github.com/Les-Sherpas/overlord-archive/issues/970)) ([648c00e](https://github.com/Les-Sherpas/overlord-archive/commit/648c00e697e4b238e3730d89a41a5d5d72fae03a))


### Bug Fixes

* **tickets:** a ticket's open pull requests hold it open, and each can have its merge ticket ([#994](https://github.com/Les-Sherpas/overlord-archive/issues/994)) ([624b118](https://github.com/Les-Sherpas/overlord-archive/commit/624b118ad80ace17edd0f667a07fb302e1c4779c))

## [6.5.0](https://github.com/Les-Sherpas/overlord-archive/compare/v6.4.0...v6.5.0) (2026-12-06)


### Features

* **chat:** the floating buttons fade and scale in and out (motion M8) ([#956](https://github.com/Les-Sherpas/overlord-archive/issues/956)) ([cfd0a55](https://github.com/Les-Sherpas/overlord-archive/commit/cfd0a55dc8bcf58832cd8d52bbf9d9a6122bfa7f))
* **web:** live state changes cross-fade the chip and tint the row; counts roll (motion M4, M9) ([#957](https://github.com/Les-Sherpas/overlord-archive/issues/957)) ([8f9d5a7](https://github.com/Les-Sherpas/overlord-archive/commit/8f9d5a7fe1d46fa3a5d1d359a45b3380b197efea))
* **web:** Motion installed, one reduced-motion source, one animated fold ([#948](https://github.com/Les-Sherpas/overlord-archive/issues/948)) ([1c31031](https://github.com/Les-Sherpas/overlord-archive/commit/1c310317f673ee43d0058e4e7252d8f093ab2d35))
* **web:** one animated-list primitive: rows leave, siblings close up, Undo reopens the gap (motion M1, M3, M11) ([#960](https://github.com/Les-Sherpas/overlord-archive/issues/960)) ([0ee25a8](https://github.com/Les-Sherpas/overlord-archive/commit/0ee25a8284b240db2cd4fd91ae5fe81f547032dd))
* **web:** panels move on one clock (motion M5, M7, M10, M12) ([#958](https://github.com/Les-Sherpas/overlord-archive/issues/958)) ([64dbf13](https://github.com/Les-Sherpas/overlord-archive/commit/64dbf13de50d21706a3ecf505ee4b0d069de1409))
* **web:** the ask dialog stays and steps through the asks (motion M2) ([#962](https://github.com/Les-Sherpas/overlord-archive/issues/962)) ([8abf4ad](https://github.com/Les-Sherpas/overlord-archive/commit/8abf4ad03aad932ac160346f8c8a49a47aaefb5c))
* **web:** the rail folds on the shared motion tokens (motion M6) ([#954](https://github.com/Les-Sherpas/overlord-archive/issues/954)) ([18d2664](https://github.com/Les-Sherpas/overlord-archive/commit/18d26645177bc4c5cbad54aff2e5f04fb6d578b2))
* **web:** the ticket panel's state line, progress with its confidence, tidier facts ([#964](https://github.com/Les-Sherpas/overlord-archive/issues/964)) ([6fc5218](https://github.com/Les-Sherpas/overlord-archive/commit/6fc521832685fd5fcd63e98c905626f19a766979))


### Bug Fixes

* **chat:** a scroll up from the end stays where the user left it ([#950](https://github.com/Les-Sherpas/overlord-archive/issues/950)) ([38ba6c2](https://github.com/Les-Sherpas/overlord-archive/commit/38ba6c2f6bccc141eb88622efe793729ae24825f))
* **chat:** a sent message shows the moment the user sends it ([#952](https://github.com/Les-Sherpas/overlord-archive/issues/952)) ([9b31bf8](https://github.com/Les-Sherpas/overlord-archive/commit/9b31bf89055acde55bcb100f9990e4947c402e1a))
* **chat:** minimap a page margin from the panel's edge, wider in a wide gutter ([#943](https://github.com/Les-Sherpas/overlord-archive/issues/943)) ([e527144](https://github.com/Les-Sherpas/overlord-archive/commit/e527144166ed184e95a640d4df4cbc7da58d36ee))
* **scout:** Slack judge knows the user's groups, names and bots; findings name messages by key ([#947](https://github.com/Les-Sherpas/overlord-archive/issues/947)) ([5224a21](https://github.com/Les-Sherpas/overlord-archive/commit/5224a212c2d4fb4e477115ced85bac6fe2bf7f93))
* **scout:** transcribe WhatsApp voice notes before judging them ([#965](https://github.com/Les-Sherpas/overlord-archive/issues/965)) ([8ce71ff](https://github.com/Les-Sherpas/overlord-archive/commit/8ce71ffeeb49588981f2d1c491fb5d71839f2b1c))
* **watcher:** cut leaked tool-call markup from a ticket state's free text ([#971](https://github.com/Les-Sherpas/overlord-archive/issues/971)) ([d9f9fec](https://github.com/Les-Sherpas/overlord-archive/commit/d9f9fec8fd1c79d5b82075363ba16540eaa65ac7))
* **web:** a pinned document's relative pictures and links resolve against the file ([#969](https://github.com/Les-Sherpas/overlord-archive/issues/969)) ([7cf67cf](https://github.com/Les-Sherpas/overlord-archive/commit/7cf67cf05b22b11450ea0161ad95d11b0d37b8e2))
* **web:** the e2e failures and flakes left on main ([#966](https://github.com/Les-Sherpas/overlord-archive/issues/966)) ([5059b81](https://github.com/Les-Sherpas/overlord-archive/commit/5059b816b9e9031a216e240e7c4fd9dbfcaf9a8d))
* **web:** the latency e2e probes read only their own run, so --repeat-each holds ([#968](https://github.com/Les-Sherpas/overlord-archive/issues/968)) ([df0e9fe](https://github.com/Les-Sherpas/overlord-archive/commit/df0e9fe9ff4b85b21f5ebc9d1f14b840771910ff))

## [6.4.0](https://github.com/Les-Sherpas/overlord-archive/compare/v6.3.0...v6.4.0) (2026-12-06)


### Features

* **asks:** read an ask by the tool-call id its [ask &lt;id&gt;] names (ask show, ask list) ([#927](https://github.com/Les-Sherpas/overlord-archive/issues/927)) ([993741e](https://github.com/Les-Sherpas/overlord-archive/commit/993741e4526f83a8c0b959f9cf91cb65ab7e9320))
* **brief:** title row first, questions band below it; drop the chat header's asks link ([#925](https://github.com/Les-Sherpas/overlord-archive/issues/925)) ([f82a584](https://github.com/Les-Sherpas/overlord-archive/commit/f82a584eab46e37d07a1c9bc69bcaff68729f6dc))
* **chat:** minimap wider, 12 px from the text, no legend button ([#932](https://github.com/Les-Sherpas/overlord-archive/issues/932)) ([8edb192](https://github.com/Les-Sherpas/overlord-archive/commit/8edb19218d9a704288a56f971be0b9ecdf0cc012))
* **chat:** one EventLine for the transcript's action and event lines ([#939](https://github.com/Les-Sherpas/overlord-archive/issues/939)) ([2a25c13](https://github.com/Les-Sherpas/overlord-archive/commit/2a25c13a77dc54f8fb54bb67f7e1aa18d0cb636b))
* **watchers:** a waiting state with what it waits on; blocked reserved and never bare ([#934](https://github.com/Les-Sherpas/overlord-archive/issues/934)) ([91d6ffa](https://github.com/Les-Sherpas/overlord-archive/commit/91d6ffa78bc774df673200cc02e0e09fb2976d1c))
* **web:** one footer strip across the window (global layout, PR 3) ([#937](https://github.com/Les-Sherpas/overlord-archive/issues/937)) ([67c79a0](https://github.com/Les-Sherpas/overlord-archive/commit/67c79a053b1323c18d544010465a81110f984470))
* **web:** one header line and a named layer scale (global layout, PR 1) ([#933](https://github.com/Les-Sherpas/overlord-archive/issues/933)) ([1fd4191](https://github.com/Les-Sherpas/overlord-archive/commit/1fd4191d4327b31eac04e7269b8052d55cee201e))
* **web:** settings as a page, the dialog removed (global layout, PR 5) ([#940](https://github.com/Les-Sherpas/overlord-archive/issues/940)) ([7939dbb](https://github.com/Les-Sherpas/overlord-archive/commit/7939dbbe0f9a47719937f86bcd2128bad7d7544b))
* **web:** the Brief on the ruler (global layout, PR 4) ([#938](https://github.com/Les-Sherpas/overlord-archive/issues/938)) ([dc1ccc0](https://github.com/Les-Sherpas/overlord-archive/commit/dc1ccc0a4cbf943afd9aa917573a3f3735475713))
* **web:** the rail's head on the header line, home as its first item (global layout, PR 2) ([#935](https://github.com/Les-Sherpas/overlord-archive/issues/935)) ([d1288e4](https://github.com/Les-Sherpas/overlord-archive/commit/d1288e4c1df9ef7d8f78715c05546c417596edd8))


### Bug Fixes

* **chat:** excerpt comment field stays inside the transcript and hides with its text ([#931](https://github.com/Les-Sherpas/overlord-archive/issues/931)) ([8fe2371](https://github.com/Les-Sherpas/overlord-archive/commit/8fe237112ea147f18fbbc71a26cf7dec55be4412))
* **scout:** Slack judge knows the user's id, reads empty-text alerts, and a busy day costs 26 calls instead of 146 ([#930](https://github.com/Les-Sherpas/overlord-archive/issues/930)) ([eb82422](https://github.com/Les-Sherpas/overlord-archive/commit/eb824223bb02ff4ea2a241651df1525cc47f7d30))
* **tokens:** a refused start no longer revokes the session's working token ([#924](https://github.com/Les-Sherpas/overlord-archive/issues/924)) ([4b60ec5](https://github.com/Les-Sherpas/overlord-archive/commit/4b60ec5925d37b67d2022fb9f22b4c66f38ad923))

## [6.3.0](https://github.com/Les-Sherpas/overlord-archive/compare/v6.2.2...v6.3.0) (2026-12-06)


### Features

* **brief:** question band as rows, with dismiss and Dismiss all ([#921](https://github.com/Les-Sherpas/overlord-archive/issues/921)) ([b179ef6](https://github.com/Les-Sherpas/overlord-archive/commit/b179ef6748cd5419576ab60668a961dbdc6e2d71))
* **lead:** an answer that ends on a decision acts or asks yes/no, never offers (+ ask-not-offer evals) ([#915](https://github.com/Les-Sherpas/overlord-archive/issues/915)) ([85d12cd](https://github.com/Les-Sherpas/overlord-archive/commit/85d12cd1349ed1d8ba0196a9511b0c918158aaa4))
* **pins:** undo a pin's Mark done (pin undone, POST /pins/{id}/undone, Brief toast Undo) ([#923](https://github.com/Les-Sherpas/overlord-archive/issues/923)) ([a5352dd](https://github.com/Les-Sherpas/overlord-archive/commit/a5352dd666ec786be311b8ce591520903b7d018f))
* **skills:** ship impeccable and lavish, pin every shipped skill and the tools they run ([#919](https://github.com/Les-Sherpas/overlord-archive/issues/919)) ([a8048aa](https://github.com/Les-Sherpas/overlord-archive/commit/a8048aaeb50d261b430a5f0d85acb5bd1bf9ddc9))
* **web:** Brief keeps notes and documents in one list, drops the Todos tab ([#918](https://github.com/Les-Sherpas/overlord-archive/issues/918)) ([ece679c](https://github.com/Les-Sherpas/overlord-archive/commit/ece679c4957977297840b8692490abd4c40d7168))
* **worker:** brief rule design (impeccable critique, then lavish alternatives) ([#917](https://github.com/Les-Sherpas/overlord-archive/issues/917)) ([1b20a3c](https://github.com/Les-Sherpas/overlord-archive/commit/1b20a3c100471a528012ef9751ff102a55da64f5))


### Bug Fixes

* **scout:** Slack probe stalls on a busy day, chat findings refused as duplicates, NONE findings become todos ([#914](https://github.com/Les-Sherpas/overlord-archive/issues/914)) ([b5f535e](https://github.com/Les-Sherpas/overlord-archive/commit/b5f535e2f1c2098991c888a3f4cd81d4a8e77017))
* **web:** the chat ToC's icon column is a spine, its titles back when the gutter fits them ([#920](https://github.com/Les-Sherpas/overlord-archive/issues/920)) ([a13249f](https://github.com/Les-Sherpas/overlord-archive/commit/a13249f75fa08b6e230782e422bf6b6b9f4c55cc))

## [6.2.2](https://github.com/Les-Sherpas/overlord-archive/compare/v6.2.1...v6.2.2) (2026-12-05)


### Bug Fixes

* **inbox:** the pager stays at the bottom of the panel when the list is short ([#912](https://github.com/Les-Sherpas/overlord-archive/issues/912)) ([ef061bf](https://github.com/Les-Sherpas/overlord-archive/commit/ef061bfc5ca769d892a08e53db3d061d8bc98097))

## [6.2.1](https://github.com/Les-Sherpas/overlord-archive/compare/v6.2.0...v6.2.1) (2026-12-05)


### Bug Fixes

* **scout:** MCP header commands see OVERLORD_EXE; iMessage reads every chat when none listed ([#910](https://github.com/Les-Sherpas/overlord-archive/issues/910)) ([776d857](https://github.com/Les-Sherpas/overlord-archive/commit/776d857db88f077e650e8ef038b36acae988eab6))

## [6.2.0](https://github.com/Les-Sherpas/overlord-archive/compare/v6.1.1...v6.2.0) (2026-12-05)


### Features

* **web:** IRC messages as collapsed one-liners in the chat ([#907](https://github.com/Les-Sherpas/overlord-archive/issues/907)) ([d700e29](https://github.com/Les-Sherpas/overlord-archive/commit/d700e2969f8d89c81bf4cc09133f01323ae72c8e))
* **web:** rail shows running task and job counts ([#909](https://github.com/Les-Sherpas/overlord-archive/issues/909)) ([624fbe4](https://github.com/Les-Sherpas/overlord-archive/commit/624fbe4afc8fe0adedae50d238beaf3cc69034af))

## [6.1.1](https://github.com/Les-Sherpas/overlord-archive/compare/v6.1.0...v6.1.1) (2026-12-05)


### Miscellaneous Chores

* release 6.1.1 ([32cdd31](https://github.com/Les-Sherpas/overlord-archive/commit/32cdd31238d90a602a550f8beea6ec56bc771660))

## [6.1.0](https://github.com/Les-Sherpas/overlord-archive/compare/v6.0.0...v6.1.0) (2026-12-05)


### Features

* overlordd's notices reach sessions over omp's IRC, never as the user's prompt ([#897](https://github.com/Les-Sherpas/overlord-archive/issues/897)) ([b03e86d](https://github.com/Les-Sherpas/overlord-archive/commit/b03e86d1b28c981748bfa0ca3d42f692205f3927))
* **swarm:** one session per ticket ([#903](https://github.com/Les-Sherpas/overlord-archive/issues/903)) ([2ff2365](https://github.com/Les-Sherpas/overlord-archive/commit/2ff23654c1d3a31431e2d3f27bbcf3991d73aee5))
* the Gmail scout and Gmail todo replies go through the Google MCP servers ([#890](https://github.com/Les-Sherpas/overlord-archive/issues/890)) ([511e18a](https://github.com/Les-Sherpas/overlord-archive/commit/511e18a1de95f737f2d52236cda2a32e3bc065c8))
* the Tasks page says what every open task waits on ([#895](https://github.com/Les-Sherpas/overlord-archive/issues/895)) ([ff7bbe0](https://github.com/Les-Sherpas/overlord-archive/commit/ff7bbe0bcc52705bc3e30091187e3aa254b05111))
* **web:** a task's watcher summary wraps to two lines in the Tasks table ([#898](https://github.com/Les-Sherpas/overlord-archive/issues/898)) ([ccbede4](https://github.com/Les-Sherpas/overlord-archive/commit/ccbede48a2cc4e36300a6ad8e774b4da1dfe1ba2))
* **web:** the main-session chat moves into the rail's head as "Chat" ([#888](https://github.com/Les-Sherpas/overlord-archive/issues/888)) ([fab88df](https://github.com/Les-Sherpas/overlord-archive/commit/fab88df34002973fc556f1f45cef9fbd94f0a8d0))
* **web:** the orchestrator and the review pool on Roles & jobs ([#896](https://github.com/Les-Sherpas/overlord-archive/issues/896)) ([d4d7bd0](https://github.com/Les-Sherpas/overlord-archive/commit/d4d7bd0bc0b27853f86d34872e1c9a5aca44e2e6))
* **web:** the Tasks table's State column draws each state tag as a chip ([#891](https://github.com/Les-Sherpas/overlord-archive/issues/891)) ([9591167](https://github.com/Les-Sherpas/overlord-archive/commit/9591167b98e9d2d9adfcde866f2fea717b321935))


### Bug Fixes

* a parked or queued task keeps showing its last state, marked as held ([#904](https://github.com/Les-Sherpas/overlord-archive/issues/904)) ([94ba75a](https://github.com/Les-Sherpas/overlord-archive/commit/94ba75a899155e1f5cf491510b2305e32f1d0176))
* **brief:** collapsed right rail's top lines up with the page header ([#899](https://github.com/Les-Sherpas/overlord-archive/issues/899)) ([f7d5a01](https://github.com/Les-Sherpas/overlord-archive/commit/f7d5a010a672186af9fb1f1c129d988ccb05d357))
* **chat:** a steered ask answer draws where it landed; a backgrounded call stops reading running ([#894](https://github.com/Les-Sherpas/overlord-archive/issues/894)) ([bbe9ed0](https://github.com/Les-Sherpas/overlord-archive/commit/bbe9ed082c900cbcd2e0a7d9ce77ab941f4c3fc2))
* **reconcile:** record the orchestrator's and reviewers' activity like workers' ([#893](https://github.com/Les-Sherpas/overlord-archive/issues/893)) ([33fb3a6](https://github.com/Les-Sherpas/overlord-archive/commit/33fb3a69d967b673ce2398c748458685ebe9a0e5))
* **todo:** a delegated Gmail send reads the servers' prose answer ([#900](https://github.com/Les-Sherpas/overlord-archive/issues/900)) ([f86be50](https://github.com/Les-Sherpas/overlord-archive/commit/f86be50afb1304a18656f5f13130bb6b4692a578))
* **usage:** read Mimic's /status and /requests on its control API, not at mimic.url ([#889](https://github.com/Les-Sherpas/overlord-archive/issues/889)) ([6cc8659](https://github.com/Les-Sherpas/overlord-archive/commit/6cc86595321cd50b3e6adf597354dfc8b6ced742))
* **watcher,reconcile:** a closed ticket shows its final state; a merged ticket awaiting close is not nudged ([#901](https://github.com/Les-Sherpas/overlord-archive/issues/901)) ([2e1635c](https://github.com/Les-Sherpas/overlord-archive/commit/2e1635c80e3e2fa24a98629e0da9b4a863791e34))
* **watcher:** a reused session's new ticket no longer gets its first state from the previous ticket ([#887](https://github.com/Les-Sherpas/overlord-archive/issues/887)) ([6cae87a](https://github.com/Les-Sherpas/overlord-archive/commit/6cae87a6664b7ebbdf54e86be2cdb4d08c474e6f))

## [6.0.0](https://github.com/Les-Sherpas/overlord-archive/compare/v5.3.0...v6.0.0) (2026-12-05)


### ⚠ BREAKING CHANGES

* Upgrading needs `packaging/macos/install --latest`: the raven LaunchAgent is removed, so the LaunchAgents change and auto-upgrade stops with exit 3; the installer unloads raven. Rolling back across migration 33 means restoring the pre-upgrade backup. `overlord msg`, `signal-main`, `wake`, `sync`, `raven-mcp`, `messaging.backend`, `POST /api/messages`, `Snapshot.signals` and the ticket reply fields are gone.
* Mimic is the only model gateway (one URL, one key; generated models.yml) ([#884](https://github.com/Les-Sherpas/overlord-archive/issues/884))
* scouts and the triager no longer run as sessions. Profile::Scout/Triager and their per-role settings are removed, as are the verbs scout spawn|retire, triager spawn|show, todo propose and todo followup-result. Legacy scout and triager sessions are retired at boot.
* omp reaches Overlord's tools over MCP HTTP; the overlord mcp bridge is gone ([#879](https://github.com/Les-Sherpas/overlord-archive/issues/879))
* overlordd hosts every session's omp; the session host is gone ([#878](https://github.com/Les-Sherpas/overlord-archive/issues/878))
* runtime.* rows are gone; a session whose omp is missing fails to start; install omp >= 19.4.0 (brew install can1357/tap/omp).

### Features

* merge tickets granted by an orchestrator agent replace the merge queue ([#876](https://github.com/Les-Sherpas/overlord-archive/issues/876)) ([d031fde](https://github.com/Les-Sherpas/overlord-archive/commit/d031fde71f6c8959ed261414bf1db237f80fb247))
* Mimic is the only model gateway (one URL, one key; generated models.yml) ([#884](https://github.com/Les-Sherpas/overlord-archive/issues/884)) ([f2554ce](https://github.com/Les-Sherpas/overlord-archive/commit/f2554cef78527871144f33d10d97cd8f8e924e00))
* omp is Overlord's only runtime; remove the native agent and dead code ([#877](https://github.com/Les-Sherpas/overlord-archive/issues/877)) ([594a23e](https://github.com/Les-Sherpas/overlord-archive/commit/594a23ed7121069b7aced7dcd6066307774224b5))
* omp reaches Overlord's tools over MCP HTTP; the overlord mcp bridge is gone ([#879](https://github.com/Les-Sherpas/overlord-archive/issues/879)) ([d85f079](https://github.com/Les-Sherpas/overlord-archive/commit/d85f0792d0c593c6824ddc517091eda341d2228a))
* omp reaches overlordd's MCP logins through overlord mcp-auth token ([#882](https://github.com/Les-Sherpas/overlord-archive/issues/882)) ([9d13a61](https://github.com/Les-Sherpas/overlord-archive/commit/9d13a610e35b18e2ecfc67a8528e4b7876855131))
* one change stream per front replaces the web app's polls; Overlord.app opens the client file's overlordd ([#886](https://github.com/Les-Sherpas/overlord-archive/issues/886)) ([963317d](https://github.com/Les-Sherpas/overlord-archive/commit/963317d7752c08903b1cd0763136701c8937b8ff))
* overlordd hosts every session's omp; the session host is gone ([#878](https://github.com/Les-Sherpas/overlord-archive/issues/878)) ([a513c3e](https://github.com/Les-Sherpas/overlord-archive/commit/a513c3e0c18ce821a565b5356b2a7bde27163643))
* scouts and triage without sessions; sessions delegate to omp sub-agents ([#883](https://github.com/Les-Sherpas/overlord-archive/issues/883)) ([bc0a3f7](https://github.com/Les-Sherpas/overlord-archive/commit/bc0a3f706554a3c6546a611d4dcc67e5dcb53b0e))
* sessions run on a contained omp by default, native agent per role ([#874](https://github.com/Les-Sherpas/overlord-archive/issues/874)) ([f15b806](https://github.com/Les-Sherpas/overlord-archive/commit/f15b8060def1ff88b0c390152a26ab8ef2df623a))
* sessions talk over omp's IRC; the mailbox, raven and the doorbell are gone ([#885](https://github.com/Les-Sherpas/overlord-archive/issues/885)) ([8833e06](https://github.com/Les-Sherpas/overlord-archive/commit/8833e06e47a0bee3e42bf89a5d85fb6210914480))


### Bug Fixes

* **agent:** start a server again when its handshake gets a JSON-RPC error ([#870](https://github.com/Les-Sherpas/overlord-archive/issues/870)) ([d549eb2](https://github.com/Les-Sherpas/overlord-archive/commit/d549eb29dabf710ae07731b2ddbe6429a4e33377))
* **setup:** write each provider's model list, so omp can resolve its models ([#875](https://github.com/Les-Sherpas/overlord-archive/issues/875)) ([57f3963](https://github.com/Les-Sherpas/overlord-archive/commit/57f39633233712ac5348f056525ccf9dbcb6e9ad))
* **web:** minimap spans the whole chat panel, legend button top-left ([#873](https://github.com/Les-Sherpas/overlord-archive/issues/873)) ([e91b2d2](https://github.com/Les-Sherpas/overlord-archive/commit/e91b2d2fc52c06e42504af48d486ff854c1a0dc5))

## [5.3.0](https://github.com/Les-Sherpas/overlord-archive/compare/v5.2.0...v5.3.0) (2026-12-04)


### Features

* **chat:** keep code blocks inside the reading column, with a wrap setting ([#865](https://github.com/Les-Sherpas/overlord-archive/issues/865)) ([f05dfda](https://github.com/Les-Sherpas/overlord-archive/commit/f05dfdafc5f0b19da27e49bdd3ce34fb9229e577))
* **processes:** processing queue off by default ([#869](https://github.com/Les-Sherpas/overlord-archive/issues/869)) ([e3d17e9](https://github.com/Les-Sherpas/overlord-archive/commit/e3d17e946791e7ce099251b460c2ef2b0f2b45b0))


### Bug Fixes

* **catalog:** take each model's window and output limit from /v1/models ([#866](https://github.com/Les-Sherpas/overlord-archive/issues/866)) ([2a04ad8](https://github.com/Les-Sherpas/overlord-archive/commit/2a04ad83c237a67dac357aa5d3c8c73582046327))

## [5.2.0](https://github.com/Les-Sherpas/overlord-archive/compare/v5.1.0...v5.2.0) (2026-12-04)


### Features

* **setup:** one-form setup that connects a model and opens the main session ([#861](https://github.com/Les-Sherpas/overlord-archive/issues/861)) ([171fb56](https://github.com/Les-Sherpas/overlord-archive/commit/171fb568acf75310826f89b3c5c11ed5ca5735fc))


### Bug Fixes

* **macos:** Overlord.app launches on macOS 26, its executable a Mach-O ([#860](https://github.com/Les-Sherpas/overlord-archive/issues/860)) ([054d6b4](https://github.com/Les-Sherpas/overlord-archive/commit/054d6b48fa86af84968b0705f5a90186ac10d79e))

## [5.1.0](https://github.com/Les-Sherpas/overlord-archive/compare/v5.0.2...v5.1.0) (2026-12-04)


### Features

* **macos:** Overlord.app has the ring icon ([#857](https://github.com/Les-Sherpas/overlord-archive/issues/857)) ([4481702](https://github.com/Les-Sherpas/overlord-archive/commit/4481702be7d231175a7d23a3d6468161b705da41))


### Bug Fixes

* **packaging:** brew upgrade moves the runtime, not only Overlord.app ([#859](https://github.com/Les-Sherpas/overlord-archive/issues/859)) ([f0157e0](https://github.com/Les-Sherpas/overlord-archive/commit/f0157e02e84c0e13b612a97794582b4f9223daf4))

## [5.0.2](https://github.com/Les-Sherpas/overlord-archive/compare/v5.0.1...v5.0.2) (2026-12-04)


### Bug Fixes

* **web:** a passkey with no clientExtensionResults signs in, and an unsent request no longer reads as an outage ([#855](https://github.com/Les-Sherpas/overlord-archive/issues/855)) ([93346b5](https://github.com/Les-Sherpas/overlord-archive/commit/93346b593b7dfe2b70a642ec6a303184a17266d1))

## [5.0.1](https://github.com/Les-Sherpas/overlord-archive/compare/v5.0.0...v5.0.1) (2026-12-04)


### Bug Fixes

* **agent:** a turn says it settled only once the agent is idle ([#851](https://github.com/Les-Sherpas/overlord-archive/issues/851)) ([54a91a2](https://github.com/Les-Sherpas/overlord-archive/commit/54a91a2956a1ceb01cc56c210479e59c2f9271b8))
* **install:** a fresh install no longer stops on a missing model provider; doctor --host drops raven ([#853](https://github.com/Les-Sherpas/overlord-archive/issues/853)) ([1ac3cdb](https://github.com/Les-Sherpas/overlord-archive/commit/1ac3cdb47165b13e2bcc216002f0fdbe8f24e69b))
* **web:** /tasks is a flat list of tasks; no session row, no session name ([#843](https://github.com/Les-Sherpas/overlord-archive/issues/843)) ([b69ced5](https://github.com/Les-Sherpas/overlord-archive/commit/b69ced5078bd5d9d69d734bd5e57001e77e68128))

## [5.0.0](https://github.com/Les-Sherpas/overlord-archive/compare/v4.1.0...v5.0.0) (2026-12-04)


### ⚠ BREAKING CHANGES

* `overlord agent-import` is removed; nothing is read from ~/.omp. Recorded sessions outside the agent dir are no longer copied in.

### Features

* **release:** ship Overlord.app as a release zip and a Homebrew cask ([#840](https://github.com/Les-Sherpas/overlord-archive/issues/840)) ([ff83bae](https://github.com/Les-Sherpas/overlord-archive/commit/ff83bae5205e4ff82fbaeb60d0970fedce0c453a))
* run Overlord with no omp: drop the importer, mount overlord's MCP tools built in ([#845](https://github.com/Les-Sherpas/overlord-archive/issues/845)) ([b54eee0](https://github.com/Les-Sherpas/overlord-archive/commit/b54eee0959c6602dd039d45d7ac159b010f03776))


### Bug Fixes

* **upgrade:** compare LaunchAgent templates as launchd loads them ([#841](https://github.com/Les-Sherpas/overlord-archive/issues/841)) ([c613484](https://github.com/Les-Sherpas/overlord-archive/commit/c6134841d24debbd14f4bd23375c9904c796868c))

## [4.1.0](https://github.com/Les-Sherpas/overlord-archive/compare/v4.0.0...v4.1.0) (2026-12-03)


### Features

* **merge:** a ready row merges within one tick — 1 s fingerprint poll, 2.5 s live period, idle stays idle ([#826](https://github.com/Les-Sherpas/overlord-archive/issues/826)) ([b5e0bd5](https://github.com/Les-Sherpas/overlord-archive/commit/b5e0bd5164fd9ecebe499f1a7ee39eba90a2f478))
* **merge:** test once on the landed tree; push CI skips a proven tree ([#835](https://github.com/Les-Sherpas/overlord-archive/issues/835)) ([6219623](https://github.com/Les-Sherpas/overlord-archive/commit/621962309db7ebcc288a448bae7bba8c03af35bc))
* **watcher:** a ticket's state is a tag of at most two words, with its own Tasks column ([#829](https://github.com/Les-Sherpas/overlord-archive/issues/829)) ([b548d69](https://github.com/Les-Sherpas/overlord-archive/commit/b548d69dd5528452d1e26c53d81b2b8761f3d43c))


### Bug Fixes

* **merge:** read a process's group from /proc on Linux, as getpgid asserts on group 0 ([#827](https://github.com/Les-Sherpas/overlord-archive/issues/827)) ([0b56531](https://github.com/Les-Sherpas/overlord-archive/commit/0b565314f14bd60ca18bb3c45cee0069e4ab44b0))
* **watcher:** only the ticket its session is on is watched and shows a progress ([#831](https://github.com/Les-Sherpas/overlord-archive/issues/831)) ([d7ac80c](https://github.com/Les-Sherpas/overlord-archive/commit/d7ac80c2e2509114cf0571cd8fffb12205a81571))
* **web:** /tree lists newest first and rewinds in one click ([#828](https://github.com/Les-Sherpas/overlord-archive/issues/828)) ([3cad83f](https://github.com/Les-Sherpas/overlord-archive/commit/3cad83ffc9219d6ce4a44dcd43f3b9be25834808))

## [4.0.0](https://github.com/Les-Sherpas/overlord-archive/compare/v3.1.1...v4.0.0) (2026-12-03)


### ⚠ BREAKING CHANGES

* **auth:** passkeys must be enrolled again after upgrading: the upgrade clears the passkeys made before and their sessions; the sign-in page then offers the first passkey, made with the token in $OVERLORD_STATE_DIR/web-enroll-token, as on a fresh install.
* Overlord leaves omp: one runtime, no omp anywhere ([#807](https://github.com/Les-Sherpas/overlord-archive/issues/807))

### Features

* **auth:** passkeys verified by webauthn-rs; old passkeys cleared, enrol once ([#813](https://github.com/Les-Sherpas/overlord-archive/issues/813)) ([a9c2890](https://github.com/Les-Sherpas/overlord-archive/commit/a9c289039ef9d0ac464bd96535f60246a019651c))
* **merge:** sticky reviewer, 5-min reviewer nudge, review asked at enqueue ([#825](https://github.com/Les-Sherpas/overlord-archive/issues/825)) ([07c9724](https://github.com/Les-Sherpas/overlord-archive/commit/07c9724c0b671405128c031bc8231f424749534e))
* **web:** each ask in the Asks section reads as its own row ([#817](https://github.com/Les-Sherpas/overlord-archive/issues/817)) ([b669f84](https://github.com/Les-Sherpas/overlord-archive/commit/b669f844a1dcdff180e5d1cd3e37029b9309aded))
* **web:** streamed replies, transcript scrolling, search ranking and shortcuts on libraries ([#814](https://github.com/Les-Sherpas/overlord-archive/issues/814)) ([b87e348](https://github.com/Les-Sherpas/overlord-archive/commit/b87e3481d9bb02fc943f8a9fab3e4741d8b9ae24))


### Bug Fixes

* **web:** Tasks panel — label the main session, name + doing per row, drop idle/standing/reuse noise ([#818](https://github.com/Les-Sherpas/overlord-archive/issues/818)) ([8ab0cb9](https://github.com/Les-Sherpas/overlord-archive/commit/8ab0cb93e7c895128e66cd46f2c701e8f4847693))
* **web:** the chat navigator spans the panel down to the composer ([#820](https://github.com/Les-Sherpas/overlord-archive/issues/820)) ([94dd61d](https://github.com/Les-Sherpas/overlord-archive/commit/94dd61d20831b3dd116914cb7bcc21ad4e19735d))


### Code Refactoring

* Overlord leaves omp: one runtime, no omp anywhere ([#807](https://github.com/Les-Sherpas/overlord-archive/issues/807)) ([9c5b6fc](https://github.com/Les-Sherpas/overlord-archive/commit/9c5b6fc5c6b83e5ddb7280b3c1914648247d3f40))

## [3.1.1](https://github.com/Les-Sherpas/overlord-archive/compare/v3.1.0...v3.1.1) (2026-12-03)


### Bug Fixes

* **release:** release-please bumps overlord-agent and overlord-session in Cargo.lock, so the release builds with --locked ([#815](https://github.com/Les-Sherpas/overlord-archive/issues/815)) ([751ca56](https://github.com/Les-Sherpas/overlord-archive/commit/751ca5629d8099f616f8eb5fbb736be7235d7a31))

## [3.1.0](https://github.com/Les-Sherpas/overlord-archive/compare/v3.0.0...v3.1.0) (2026-12-03)


### Features

* **agent:** browser tool driving Chrome over CDP (chromiumoxide) ([#802](https://github.com/Les-Sherpas/overlord-archive/issues/802)) ([3b933b1](https://github.com/Les-Sherpas/overlord-archive/commit/3b933b1a88b4d07b567f44593fbd8a2d38e79130))
* **agent:** computer use toolset on macOS behind computerUse; the one documented unsafe call ([#803](https://github.com/Les-Sherpas/overlord-archive/issues/803)) ([ec290fd](https://github.com/Les-Sherpas/overlord-archive/commit/ec290fd629d7fbfa1cbeb933b30d8785436be619))
* **agent:** context compaction and session tree in the native agent ([#795](https://github.com/Les-Sherpas/overlord-archive/issues/795)) ([09501b0](https://github.com/Les-Sherpas/overlord-archive/commit/09501b0699641c5506d010c1da70ce247b85e5c5))
* **agent:** native agent loop and the RPC server the supervisor drives ([#790](https://github.com/Les-Sherpas/overlord-archive/issues/790)) ([1d07293](https://github.com/Les-Sherpas/overlord-archive/commit/1d07293b369d5f4eb08a873b5a89895d81bd2251))
* **agent:** native Anthropic provider and one-shot model calls ([#784](https://github.com/Les-Sherpas/overlord-archive/issues/784)) ([a9c2d3d](https://github.com/Les-Sherpas/overlord-archive/commit/a9c2d3d1c19bbc3f70607a65bf9314b460747a09))
* **agent:** native core tools (bash, async jobs, read, write, edit, grep, glob) ([#793](https://github.com/Les-Sherpas/overlord-archive/issues/793)) ([6484295](https://github.com/Les-Sherpas/overlord-archive/commit/6484295fac86f2c6c41bc0f0c3e065659d3577a5))
* **agent:** native lead tools (ask, ticket_card) and wake ([#800](https://github.com/Les-Sherpas/overlord-archive/issues/800)) ([f1d2f70](https://github.com/Les-Sherpas/overlord-archive/commit/f1d2f708eb06c76629529f1c4f1a8aae1c46089f))
* **agent:** native MCP client over the agent dir's mcp.json ([#792](https://github.com/Les-Sherpas/overlord-archive/issues/792)) ([a9c3a00](https://github.com/Les-Sherpas/overlord-archive/commit/a9c3a00ad0f2abbd4393b374fa260eedaf03338e))
* **agent:** native merge guard, processing queue and run_process ([#798](https://github.com/Les-Sherpas/overlord-archive/issues/798)) ([9c9bcd5](https://github.com/Les-Sherpas/overlord-archive/commit/9c9bcd5ee19130a94bc04c8077f869970358e333))
* **agent:** native model catalog and selector resolution ([#786](https://github.com/Les-Sherpas/overlord-archive/issues/786)) ([7387fa0](https://github.com/Les-Sherpas/overlord-archive/commit/7387fa06e61de2a64fb423ee5b5c3e913f833909))
* **agent:** slash commands, skill prompts, [@path](https://github.com/path) mentions and the bash RPC in the native agent ([#799](https://github.com/Les-Sherpas/overlord-archive/issues/799)) ([d593965](https://github.com/Les-Sherpas/overlord-archive/commit/d593965a2242e076f55fead720edbd73a54ab9ff))
* **agent:** todo, task and wait tools with shipped subagent definitions ([#796](https://github.com/Les-Sherpas/overlord-archive/issues/796)) ([9083ca4](https://github.com/Les-Sherpas/overlord-archive/commit/9083ca4df44362042bed914ee1d29282e17ff565))
* **agent:** web search through Anthropic's server tool, pause_turn continuation, transcript drawing ([#801](https://github.com/Les-Sherpas/overlord-archive/issues/801)) ([ad7d421](https://github.com/Les-Sherpas/overlord-archive/commit/ad7d42106b0a062cbd620874789d29d58ef4a862))
* **evals:** the lead evals mine Overlord's session files and stub the native lead's tools ([#804](https://github.com/Les-Sherpas/overlord-archive/issues/804)) ([782af8e](https://github.com/Les-Sherpas/overlord-archive/commit/782af8e3d135d7e012f0e350b46603057b254464))
* **import:** one-time read-only import out of omp into Overlord's agent dir ([#788](https://github.com/Les-Sherpas/overlord-archive/issues/788)) ([7c73ea4](https://github.com/Les-Sherpas/overlord-archive/commit/7c73ea495588eb6abcecbf1208685bf6099f32c9))
* **mcp:** native MCP OAuth on rmcp, MCP logins in settings, and the import of omp's MCP tokens ([#797](https://github.com/Les-Sherpas/overlord-archive/issues/797)) ([6ab2395](https://github.com/Les-Sherpas/overlord-archive/commit/6ab239583aef0b754dcac9d6a008ab6397fd78c1))
* **overlord:** every agent role runs on the native agent by default ([#806](https://github.com/Les-Sherpas/overlord-archive/issues/806)) ([7d2459b](https://github.com/Les-Sherpas/overlord-archive/commit/7d2459bb0f87a496d6748a852c67edfc596b199d))
* **rpc:** per-role runtime rows; sessions run natively or on omp, resuming omp sessions from a copy ([#794](https://github.com/Les-Sherpas/overlord-archive/issues/794)) ([0681f22](https://github.com/Les-Sherpas/overlord-archive/commit/0681f2233bbf6239763235cb19053b243e0da434))
* **session:** overlord-session reads and writes omp-format session files ([#783](https://github.com/Les-Sherpas/overlord-archive/issues/783)) ([b8f81fd](https://github.com/Les-Sherpas/overlord-archive/commit/b8f81fdbc36853e8b70a0142139c4b4d39c080d2))
* **usage:** Mimic's status is the only usage source; omp's agent.db and logs are no longer read ([#789](https://github.com/Les-Sherpas/overlord-archive/issues/789)) ([35cf2fe](https://github.com/Les-Sherpas/overlord-archive/commit/35cf2fe51ce4b3179754965bab02f33debe1dc7e))


### Bug Fixes

* overlord's repository is spare-cycles/overlord again ([#782](https://github.com/Les-Sherpas/overlord-archive/issues/782)) ([903f8a8](https://github.com/Les-Sherpas/overlord-archive/commit/903f8a83123c3f29bd2469c4583f6ba0117945c8))
* **web:** /tasks is the sessions' table again; the strip and the lanes board go ([#780](https://github.com/Les-Sherpas/overlord-archive/issues/780)) ([c08599c](https://github.com/Les-Sherpas/overlord-archive/commit/c08599cafaca5fe5e352b0bd9d5a8affab63593d))

## [3.0.0](https://github.com/Les-Sherpas/overlord-archive/compare/v2.0.0...v3.0.0) (2026-12-02)


### ⚠ BREAKING CHANGES

* **web:** a Tasks board leads, sessions become a strip; ticket's default word is task ([#778](https://github.com/Les-Sherpas/overlord-archive/issues/778))

### Features

* **web:** a Tasks board leads, sessions become a strip; ticket's default word is task ([#778](https://github.com/Les-Sherpas/overlord-archive/issues/778)) ([a64baf3](https://github.com/Les-Sherpas/overlord-archive/commit/a64baf3b616abbe863b24ba2433eac0bd05263df))

## [2.0.0](https://github.com/Les-Sherpas/overlord-archive/compare/v1.13.0...v2.0.0) (2026-12-02)


### ⚠ BREAKING CHANGES

* sessions replace agents; the lead becomes the main session ([#773](https://github.com/Les-Sherpas/overlord-archive/issues/773))

### Features

* **merge:** pass every 15 s while a row waits on GitHub ([#775](https://github.com/Les-Sherpas/overlord-archive/issues/775)) ([e49ac0c](https://github.com/Les-Sherpas/overlord-archive/commit/e49ac0c46f4de811b9c686e096d43f5914ddb32d))
* sessions replace agents; the lead becomes the main session ([#773](https://github.com/Les-Sherpas/overlord-archive/issues/773)) ([44ee182](https://github.com/Les-Sherpas/overlord-archive/commit/44ee182649500611ab0a1052649dcdddd835ac2b))


### Bug Fixes

* **client:** a state dir of its own never falls back to the live overlordd ([#776](https://github.com/Les-Sherpas/overlord-archive/issues/776)) ([505f17d](https://github.com/Les-Sherpas/overlord-archive/commit/505f17dbd16d85519330bd4168e60af201f2660e))
* **restore:** a running agent keeps its token: restore mints one only for an omp it starts ([#770](https://github.com/Les-Sherpas/overlord-archive/issues/770)) ([beb7e17](https://github.com/Les-Sherpas/overlord-archive/commit/beb7e176d964ab41977e160a6bab2fb38ac1b359))

## [1.13.0](https://github.com/Les-Sherpas/overlord-archive/compare/v1.12.1...v1.13.0) (2026-12-01)


### Features

* **chat:** minimap drawn like VS Code's, Code or Blocks style, full height ([#771](https://github.com/Les-Sherpas/overlord-archive/issues/771)) ([0198c8b](https://github.com/Les-Sherpas/overlord-archive/commit/0198c8b2f70ff6d64b393d392dd67f4fb57b71d8))

## [1.12.1](https://github.com/Les-Sherpas/overlord-archive/compare/v1.12.0...v1.12.1) (2026-12-01)


### Bug Fixes

* **mcp:** `overlord mcp` serves empty when omp leaves `${OVERLORD_TOKEN}` unresolved, so agent-skills' entry works in any session ([#767](https://github.com/Les-Sherpas/overlord-archive/issues/767)) ([a757df8](https://github.com/Les-Sherpas/overlord-archive/commit/a757df892606a31e9940cad432abaa953bae54c2))
* **merge:** base CI reads the base's commit statuses beside its check runs ([#768](https://github.com/Les-Sherpas/overlord-archive/issues/768)) ([cbd0a72](https://github.com/Les-Sherpas/overlord-archive/commit/cbd0a720f670b2ea444e86dc6c2a4c8adab73b2a))

## [1.12.0](https://github.com/Les-Sherpas/overlord-archive/compare/v1.11.0...v1.12.0) (2026-12-01)


### Features

* **chat:** a navigator beside the conversation, contents or minimap, coloured by kind (off by default) ([#757](https://github.com/Les-Sherpas/overlord-archive/issues/757)) ([0c2295e](https://github.com/Les-Sherpas/overlord-archive/commit/0c2295ea46eaa701047902cd1fb9c722918d48d3))
* **chat:** drop the per-turn avatar, name and time header and its indent ([#750](https://github.com/Les-Sherpas/overlord-archive/issues/750)) ([90138f6](https://github.com/Les-Sherpas/overlord-archive/commit/90138f631c2129a9b980da78c797ba88d16aea09))
* **extensions:** wake and ask reach overlordd over its API; a wake names the inbox tool when the session has it ([#762](https://github.com/Les-Sherpas/overlord-archive/issues/762)) ([2de696c](https://github.com/Les-Sherpas/overlord-archive/commit/2de696c03bbb67d47478ffc8086a9ab302e1149e))
* **guard:** once a session has its overlord tools, its role's verbs are refused in the shell, naming the tool ([#763](https://github.com/Les-Sherpas/overlord-archive/issues/763)) ([a03f00d](https://github.com/Les-Sherpas/overlord-archive/commit/a03f00d2902c56190e2b120812b72b2d05a9bd54))
* **lead:** Keep in mind, not chat or ask; evals for the lead's recent behaviour ([#756](https://github.com/Les-Sherpas/overlord-archive/issues/756)) ([39a4891](https://github.com/Les-Sherpas/overlord-archive/commit/39a4891e5ae8b6c879799f026a88e7a10f15ffaa))
* **mcp:** /api/mcp serves each agent its role's overlord verbs as tools ([#758](https://github.com/Les-Sherpas/overlord-archive/issues/758)) ([837f22e](https://github.com/Les-Sherpas/overlord-archive/commit/837f22eeb72eea8639baa247e22b8e6dcddc030c))
* **mcp:** `overlord mcp` relays an agent's omp to /api/mcp; doctor checks its entry ([#759](https://github.com/Les-Sherpas/overlord-archive/issues/759)) ([8e28ec1](https://github.com/Les-Sherpas/overlord-archive/commit/8e28ec1a9f98332d878c71cd160a187624071e18))
* **prompts:** every brief and the lead skill name the overlord verbs as the role's MCP tools ([#764](https://github.com/Les-Sherpas/overlord-archive/issues/764)) ([b1d0e9f](https://github.com/Les-Sherpas/overlord-archive/commit/b1d0e9ff88e691b1c4bddcee975c4c13c0622626))
* **watchers:** call the model directly, never through omp ([#754](https://github.com/Les-Sherpas/overlord-archive/issues/754)) ([a34d5ce](https://github.com/Les-Sherpas/overlord-archive/commit/a34d5ce0de579533dd421db1410e5caec8dc48a6))
* **web:** resizable, remembered table columns; Tasks summary under the title ([#749](https://github.com/Les-Sherpas/overlord-archive/issues/749)) ([191b27b](https://github.com/Les-Sherpas/overlord-archive/commit/191b27b0494d3c50c6a8336b5a2b3a68fe18feea))
* **web:** the lead's asks live only in the Brief; collapsed, the Brief is a rail with counts ([#748](https://github.com/Les-Sherpas/overlord-archive/issues/748)) ([00738b5](https://github.com/Les-Sherpas/overlord-archive/commit/00738b546a943e4f09e519f2cd1dfacbfb52dc90))


### Bug Fixes

* **chat:** navigator titles request capped under the server's 4000 refs; [#757](https://github.com/Les-Sherpas/overlord-archive/issues/757) review leftovers ([#766](https://github.com/Les-Sherpas/overlord-archive/issues/766)) ([14f607b](https://github.com/Les-Sherpas/overlord-archive/commit/14f607bbade5032184503273688e38cbbc7d3703))
* **chat:** queue a follow-up on omp's keys and tell it from a steer at a glance ([#747](https://github.com/Les-Sherpas/overlord-archive/issues/747)) ([27c3b83](https://github.com/Les-Sherpas/overlord-archive/commit/27c3b83e86f187e0cbb6d712baf35cf5b2c7579c))
* **chat:** the Start of reply pill no longer covers the conversation's last lines ([#751](https://github.com/Les-Sherpas/overlord-archive/issues/751)) ([78c16e2](https://github.com/Les-Sherpas/overlord-archive/commit/78c16e2ba5bc99104f942d822d0b22c6543adcac))
* **merge:** overlord's lane waits on GitHub CI instead of re-running its checks locally ([#761](https://github.com/Les-Sherpas/overlord-archive/issues/761)) ([291f96c](https://github.com/Les-Sherpas/overlord-archive/commit/291f96c60e19a02e0db44c632af1cf4f8231d11a))
* **merge:** read a commit status (StatusContext) as a check, never a nameless pending one ([#765](https://github.com/Les-Sherpas/overlord-archive/issues/765)) ([4553474](https://github.com/Les-Sherpas/overlord-archive/commit/455347445d3016bc535d2965b2b0cc807cdd4e76))
* **tasks:** dock a ticket's panel beside the table, not under the list ([#752](https://github.com/Les-Sherpas/overlord-archive/issues/752)) ([8428d8d](https://github.com/Les-Sherpas/overlord-archive/commit/8428d8d11ea887c6fbb0436bd6d1e91eebbc79f1))
* **web-fake:** boot the fake stack's init against its own overlordd, never the live one ([#755](https://github.com/Les-Sherpas/overlord-archive/issues/755)) ([f5f4ec4](https://github.com/Les-Sherpas/overlord-archive/commit/f5f4ec4ec0ede07b2125336c84000afc5cf33b80))

## [1.11.0](https://github.com/Les-Sherpas/overlord-archive/compare/v1.10.0...v1.11.0) (2026-12-01)


### Features

* **agent-side:** wake, guard facts, process queue and brief over overlordd's API ([#742](https://github.com/Les-Sherpas/overlord-archive/issues/742)) ([72cef9d](https://github.com/Les-Sherpas/overlord-archive/commit/72cef9d0f5ad967eaa0b374d20304c76ea4e7668))
* **api:** client tokens: an agent's minted at each spawn, the user's per client, proven over the API ([#726](https://github.com/Les-Sherpas/overlord-archive/issues/726)) ([3756cef](https://github.com/Les-Sherpas/overlord-archive/commit/3756cef528a7db27dd9afcafec2834e510cca2bc))
* **api:** POST /api/verb: overlordd runs a verb for its client, as the principal its token proved ([#729](https://github.com/Les-Sherpas/overlord-archive/issues/729)) ([31c2ea6](https://github.com/Les-Sherpas/overlord-archive/commit/31c2ea662a9fa99c8fcc387fe406ba4b7a1e4402))
* **ask:** the lead's async ask: one form card in the chat and the Brief ([#738](https://github.com/Les-Sherpas/overlord-archive/issues/738)) ([3eb94d4](https://github.com/Les-Sherpas/overlord-archive/commit/3eb94d459e056d00746b0ca45e810e514e6d78d2))
* **chat:** apply the readability report: reading column, type, rhythm, contrast, Reading setting ([#739](https://github.com/Les-Sherpas/overlord-archive/issues/739)) ([d7ab5e7](https://github.com/Les-Sherpas/overlord-archive/commit/d7ab5e73a0d1f3ca8bb0024ae89265d19dd66158))
* **cli:** overlord is overlordd's client: every agent verb runs through POST /api/verb ([#733](https://github.com/Les-Sherpas/overlord-archive/issues/733)) ([681545b](https://github.com/Les-Sherpas/overlord-archive/commit/681545b57b81a86decf0d6ebb80fb466e058bb34))
* **guard:** remove the lead guard ([#741](https://github.com/Les-Sherpas/overlord-archive/issues/741)) ([ce67b2d](https://github.com/Les-Sherpas/overlord-archive/commit/ce67b2d4abd513b4d0367114ef3e818c0721f7a4))
* **inbox:** change a todo's priority and state inline with a dropdown ([#730](https://github.com/Les-Sherpas/overlord-archive/issues/730)) ([2339140](https://github.com/Les-Sherpas/overlord-archive/commit/2339140785c27ba009a356a4e0eb786dd79070ba))
* **merge:** a merged report pins itself under Documents ([#734](https://github.com/Les-Sherpas/overlord-archive/issues/734)) ([a6350cb](https://github.com/Les-Sherpas/overlord-archive/commit/a6350cb5c541392e1f7673c61d549049b514bc2b))
* **pins:** one pin per document; the lead hears of each automatic pin ([#746](https://github.com/Les-Sherpas/overlord-archive/issues/746)) ([5da33ba](https://github.com/Les-Sherpas/overlord-archive/commit/5da33ba59c38b4f3c0a9a690d2fdba72927e9ed7))
* **processes:** exempt declared services from the queue, add untrack ([#731](https://github.com/Les-Sherpas/overlord-archive/issues/731)) ([8aedbe7](https://github.com/Les-Sherpas/overlord-archive/commit/8aedbe7a4db8242b64bd832d299a716be47dc3d5))
* **settings:** Delegate everything to Mimic ([#743](https://github.com/Les-Sherpas/overlord-archive/issues/743)) ([2e03ff2](https://github.com/Les-Sherpas/overlord-archive/commit/2e03ff21f1dbe9753f23978a47dcc2fcd77e1664))
* **settings:** merge lanes in two lists, tagged only where they differ ([#736](https://github.com/Les-Sherpas/overlord-archive/issues/736)) ([4e95687](https://github.com/Les-Sherpas/overlord-archive/commit/4e95687d7528d8024c02cc82c97393f16abff56a))
* **settings:** split Roles & models into Models and Roles ([#732](https://github.com/Les-Sherpas/overlord-archive/issues/732)) ([565788b](https://github.com/Les-Sherpas/overlord-archive/commit/565788b86e5a871deecb4cc56ebf34b5683f2e6c))
* **watchers:** Overlords: a per-ticket watcher every ~30 s, its state in the panel ([#745](https://github.com/Les-Sherpas/overlord-archive/issues/745)) ([d5d8dab](https://github.com/Les-Sherpas/overlord-archive/commit/d5d8dabc853231120d1b7adf61d02891149c7111))
* **web:** every header control one outer height ([#723](https://github.com/Les-Sherpas/overlord-archive/issues/723)) ([296f5e8](https://github.com/Les-Sherpas/overlord-archive/commit/296f5e84af431111b0ca069da4bef71e5faba4e4))
* **web:** Inbox rows on two lines, the excerpt under the title; tables keep their rounded corners ([#725](https://github.com/Les-Sherpas/overlord-archive/issues/725)) ([804628e](https://github.com/Les-Sherpas/overlord-archive/commit/804628efdf66d5b05a9bcfd4d0313fa070e30b68))


### Bug Fixes

* **fallback:** a provider fallback is a temporary per-ticket override ([#735](https://github.com/Les-Sherpas/overlord-archive/issues/735)) ([4cb323a](https://github.com/Les-Sherpas/overlord-archive/commit/4cb323a0a8b4857e8028fac3e7c83444ec072e81))
* **panel:** Delete on a held ticket takes it off its agent first, then deletes ([#721](https://github.com/Les-Sherpas/overlord-archive/issues/721)) ([1a3d81f](https://github.com/Les-Sherpas/overlord-archive/commit/1a3d81f2451b56ad6d0f9e1788ccd30a7d0d4a90))
* **todo:** a todo shows when it was requested, not when it was recorded ([#727](https://github.com/Les-Sherpas/overlord-archive/issues/727)) ([eb3b3c4](https://github.com/Les-Sherpas/overlord-archive/commit/eb3b3c4403b7d9e3f9d70980d3bc3cedeb873c7a))
* **web:** make every notification dismissible ([#728](https://github.com/Les-Sherpas/overlord-archive/issues/728)) ([6a9b4e1](https://github.com/Les-Sherpas/overlord-archive/commit/6a9b4e1fd94ab26b09b8134662ce03fe93afb573))

## [1.10.0](https://github.com/Les-Sherpas/overlord-archive/compare/v1.9.0...v1.10.0) (2026-12-01)


### Features

* **todo:** commitments the user makes themselves: flagged, in progress, deadline, done reply ([#720](https://github.com/Les-Sherpas/overlord-archive/issues/720)) ([ac34caa](https://github.com/Les-Sherpas/overlord-archive/commit/ac34caafc506dd6cc6c08a34fd487a4ec9d9d66f))


### Bug Fixes

* **web:** usage Details accounts show what's left, like the status line ([#718](https://github.com/Les-Sherpas/overlord-archive/issues/718)) ([8a1f5da](https://github.com/Les-Sherpas/overlord-archive/commit/8a1f5da8dae891d0cacfd99e7f00f6b550e50321))

## [1.9.0](https://github.com/Les-Sherpas/overlord-archive/compare/v1.8.0...v1.9.0) (2026-12-01)


### Features

* **chat:** inline chips for skills, commands, tickets and files in the composer and the transcript ([#715](https://github.com/Les-Sherpas/overlord-archive/issues/715)) ([e97d91b](https://github.com/Les-Sherpas/overlord-archive/commit/e97d91b7b5b25c2e25cd50eff2187833fad887dd))
* **inbox:** one set of todo actions, as a ⋯ menu on rows and as groups in the panel and selection bar ([#713](https://github.com/Les-Sherpas/overlord-archive/issues/713)) ([3a376cc](https://github.com/Les-Sherpas/overlord-archive/commit/3a376ccb397fcfa9df36334bf1dbf85882b9b19c))
* **todo:** follow-ups: Yes/No answers, commitments and calendar changes from a todo ([#717](https://github.com/Les-Sherpas/overlord-archive/issues/717)) ([b371af7](https://github.com/Les-Sherpas/overlord-archive/commit/b371af7b3dfd93a936dabc0d90aae65be3dcbbf3))
* **todo:** the todo state `investigating` is `in_progress` ("In progress") ([#716](https://github.com/Les-Sherpas/overlord-archive/issues/716)) ([3863c87](https://github.com/Les-Sherpas/overlord-archive/commit/3863c873f6525747dc6fec40e7edfa1b088445e5))

## [1.8.0](https://github.com/Les-Sherpas/overlord-archive/compare/v1.7.0...v1.8.0) (2026-11-30)


### Features

* **dispatch:** dispatch.do-skill replaces lead.do-skill ([#711](https://github.com/Les-Sherpas/overlord-archive/issues/711)) ([e12cc39](https://github.com/Les-Sherpas/overlord-archive/commit/e12cc39aace20259edd6f72481f36afca951598f))
* **inbox:** row actions (Send, Postpone; Mark as Stale/Noise/Done/Cancelled) and a Noise state ([#712](https://github.com/Les-Sherpas/overlord-archive/issues/712)) ([f35a703](https://github.com/Les-Sherpas/overlord-archive/commit/f35a7038f795de20bfe18b033e70e49607668bc4))


### Bug Fixes

* **chat:** slash completion mid-sentence (inline omp skills) ([#710](https://github.com/Les-Sherpas/overlord-archive/issues/710)) ([bd57c05](https://github.com/Les-Sherpas/overlord-archive/commit/bd57c0505ccea05d70ac5e445ecbec79f2c191ef))
* **inbox:** no empty band under the pager at the end of the list ([#707](https://github.com/Les-Sherpas/overlord-archive/issues/707)) ([3e70aad](https://github.com/Les-Sherpas/overlord-archive/commit/3e70aad1eae4dea6fbb0a2668822538a7c2126c0))
* **web:** table pages keep their header, column header and group row in view while scrolled ([#709](https://github.com/Les-Sherpas/overlord-archive/issues/709)) ([01c9aee](https://github.com/Les-Sherpas/overlord-archive/commit/01c9aee73e1a5e615a33adf6dfd8bf3ae2479686))

## [1.7.0](https://github.com/Les-Sherpas/overlord-archive/compare/v1.6.0...v1.7.0) (2026-11-30)


### Features

* **brief:** Send, Stale, Done and Cancelled on each Todos-tab row, with undo; age from the message ([#702](https://github.com/Les-Sherpas/overlord-archive/issues/702)) ([3d351c0](https://github.com/Les-Sherpas/overlord-archive/commit/3d351c08013ab5ec2410547b5e36ed1246287ea5))
* **chat:** stop the turn and send a queued message ([#705](https://github.com/Les-Sherpas/overlord-archive/issues/705)) ([5da1973](https://github.com/Les-Sherpas/overlord-archive/commit/5da1973701f387c276c4badad9f7ad7c9c4fe08b))
* **inbox:** Attention, Priority, State, Age and Source filters; default hides closed ([#703](https://github.com/Les-Sherpas/overlord-archive/issues/703)) ([a358ed7](https://github.com/Les-Sherpas/overlord-archive/commit/a358ed7693b6f32f2dae5cddf0c8c844bac4da11))
* **inbox:** numbered pages, bands as tabs, real source marks, cited age ([#697](https://github.com/Les-Sherpas/overlord-archive/issues/697)) ([6a9044f](https://github.com/Les-Sherpas/overlord-archive/commit/6a9044fdc22f22dcd1929fffe15e9ba11b5decd0))
* **lead:** the quiet lead ([#698](https://github.com/Les-Sherpas/overlord-archive/issues/698)) ([588a44d](https://github.com/Les-Sherpas/overlord-archive/commit/588a44d9c0d5c8168d6a2069b2b912cb25719f08))
* scout source icons: official logo by default, custom upload, one mark everywhere ([#699](https://github.com/Les-Sherpas/overlord-archive/issues/699)) ([7ff4fe5](https://github.com/Les-Sherpas/overlord-archive/commit/7ff4fe54e8aaea78e27107bb487fc8447da6bf9e))
* **web:** drop the new-todos row from the Needs you strip ([#695](https://github.com/Les-Sherpas/overlord-archive/issues/695)) ([6fd1b7e](https://github.com/Les-Sherpas/overlord-archive/commit/6fd1b7e5739527e70faea71d8cba65044546864c))
* **web:** hide the Brief column from its own button ([#692](https://github.com/Les-Sherpas/overlord-archive/issues/692)) ([f641b7c](https://github.com/Les-Sherpas/overlord-archive/commit/f641b7c9734d9d06d67f8bbd0737b1e8b22c4e2b))
* **web:** Overlord as an installable PWA ([#704](https://github.com/Les-Sherpas/overlord-archive/issues/704)) ([7001d05](https://github.com/Les-Sherpas/overlord-archive/commit/7001d056fc8b5aaf86177416cd16fb79b4d0fb45))
* **web:** rule the status bar's zones apart ([#696](https://github.com/Les-Sherpas/overlord-archive/issues/696)) ([d27ff87](https://github.com/Les-Sherpas/overlord-archive/commit/d27ff87c1bba5455f085dd9f43f8e3e4016e849e))


### Bug Fixes

* **chat:** show a skill invocation as the user's typed words, live and after a reload ([#706](https://github.com/Les-Sherpas/overlord-archive/issues/706)) ([e299f57](https://github.com/Les-Sherpas/overlord-archive/commit/e299f57aa72f20bcf914e3100ceeaf25d721d181))
* **lead:** a todo the user hands off from the panel wakes the lead ([#700](https://github.com/Les-Sherpas/overlord-archive/issues/700)) ([a05f6d4](https://github.com/Les-Sherpas/overlord-archive/commit/a05f6d46a43a77a6cbe8b383944d2e05f78f73ef))
* **web:** the wheel outside the transcript no longer scrolls the chat page away ([#694](https://github.com/Les-Sherpas/overlord-archive/issues/694)) ([d73a923](https://github.com/Les-Sherpas/overlord-archive/commit/d73a9232fd47698cf7e89ba0354a689a9d134cba))

## [1.6.0](https://github.com/Les-Sherpas/overlord-archive/compare/v1.5.0...v1.6.0) (2026-11-30)


### Features

* **dispatch:** dispatch makes the ticket's worktree, moves the agent into it and prompts /skill:do ([#677](https://github.com/Les-Sherpas/overlord-archive/issues/677)) ([564da3a](https://github.com/Les-Sherpas/overlord-archive/commit/564da3a7fc1dabbba263ecbccd8ea2907d6fbdec))
* **merge:** the row panel lists what blocks a waiting PR, each blocker linked ([#684](https://github.com/Les-Sherpas/overlord-archive/issues/684)) ([414a825](https://github.com/Les-Sherpas/overlord-archive/commit/414a825cb962c7efac83b7465ae35c884279fbda))
* overlord's repository is Les-Sherpas/overlord ([#678](https://github.com/Les-Sherpas/overlord-archive/issues/678)) ([efa1f51](https://github.com/Les-Sherpas/overlord-archive/commit/efa1f510d5a5a31989d36c2609bc3bca071c04b3))
* **processes:** the pool's budget and admission count the Mac's measured CPU and memory ([#682](https://github.com/Les-Sherpas/overlord-archive/issues/682)) ([c7f1c5c](https://github.com/Les-Sherpas/overlord-archive/commit/c7f1c5cb9aca4f761d952e13144dc12e6d3e6ccd))
* **prompts:** Settings → Prompts overrides the shipped system prompts; Voice prompt and /voice skill ([#676](https://github.com/Les-Sherpas/overlord-archive/issues/676)) ([8fe7e1b](https://github.com/Les-Sherpas/overlord-archive/commit/8fe7e1bfd2cedde22b24002d01793827aa61df57))
* the lead's Brief beside the chat; lead pins end on their own ([#691](https://github.com/Les-Sherpas/overlord-archive/issues/691)) ([90eb511](https://github.com/Les-Sherpas/overlord-archive/commit/90eb5113b3e9cf9002ee26e2209977157a50411e))
* **todos:** the todo gate is opt-in (todos.triage, off by default) ([#688](https://github.com/Les-Sherpas/overlord-archive/issues/688)) ([11fb9cf](https://github.com/Les-Sherpas/overlord-archive/commit/11fb9cfa965980421a12cb811a674f39f7080f36))
* **todo:** the Inbox pages, filters and searches on the server ([#690](https://github.com/Les-Sherpas/overlord-archive/issues/690)) ([37299f1](https://github.com/Les-Sherpas/overlord-archive/commit/37299f1e40d8f4abd44b5addeb8884aaa07e2630))
* **web:** context meter and Summarise button in the status bar ([#680](https://github.com/Les-Sherpas/overlord-archive/issues/680)) ([4206f74](https://github.com/Les-Sherpas/overlord-archive/commit/4206f74d162f7f7a336d37915f14179dd4523702))
* **web:** Inbox todo details in a docked side panel, on a shared side-panel shell with the merge row panel ([#685](https://github.com/Les-Sherpas/overlord-archive/issues/685)) ([c66e1f8](https://github.com/Les-Sherpas/overlord-archive/commit/c66e1f891a8c59b306f8a6a436b2fd3a6278256d))


### Bug Fixes

* **merge:** a row held by a dependency reads 'review: not asked yet' ([#683](https://github.com/Les-Sherpas/overlord-archive/issues/683)) ([d29f307](https://github.com/Les-Sherpas/overlord-archive/commit/d29f3075186a343baff6eae2de850900ac0adfb6))
* **scout:** the first scan reads scout.backfill-days, and a spent Slack budget no longer stalls the backfill ([#687](https://github.com/Les-Sherpas/overlord-archive/issues/687)) ([be949ac](https://github.com/Les-Sherpas/overlord-archive/commit/be949ac06e610e87b73eb038c58560667e4fa7cd))
* **watch:** bound the agent host's replay so a busy agent's chat stops flickering ([#686](https://github.com/Les-Sherpas/overlord-archive/issues/686)) ([9a3850f](https://github.com/Les-Sherpas/overlord-archive/commit/9a3850fc81f91e17746f13f8b4219fc70aa1c1cf))
* **web:** the merge row panel's Close sits at the header's right ([#681](https://github.com/Les-Sherpas/overlord-archive/issues/681)) ([b61b65e](https://github.com/Les-Sherpas/overlord-archive/commit/b61b65e105c3d3f9bcb3a205ec92af994c782e34))

## [1.5.0](https://github.com/Les-Sherpas/overlord-archive/compare/v1.4.0...v1.5.0) (2026-11-29)


### Features

* lead.do-skill starts each Lead brief with /skill:do ([#673](https://github.com/Les-Sherpas/overlord-archive/issues/673)) ([ca274bf](https://github.com/Les-Sherpas/overlord-archive/commit/ca274bf43bc856e1848f368e37296768298279ff))


### Bug Fixes

* **settings:** lead.do-skill's note no longer asks for the lead guard off ([#675](https://github.com/Les-Sherpas/overlord-archive/issues/675)) ([05b5559](https://github.com/Les-Sherpas/overlord-archive/commit/05b55592afd4472389f7d5250f238861c4cdd351))

## [1.4.0](https://github.com/Les-Sherpas/overlord-archive/compare/v1.3.0...v1.4.0) (2026-11-29)


### Features

* **web:** merge queue as a table with a docked row panel; phone sheets for every menu and select ([#671](https://github.com/Les-Sherpas/overlord-archive/issues/671)) ([a6da5b1](https://github.com/Les-Sherpas/overlord-archive/commit/a6da5b14560309fc42216c0a06c5c51c3a309132))

## [1.3.0](https://github.com/Les-Sherpas/overlord-archive/compare/v1.2.0...v1.3.0) (2026-11-29)


### Features

* remove the AWS and GCP features ([#666](https://github.com/Les-Sherpas/overlord-archive/issues/666)) ([d55fd87](https://github.com/Les-Sherpas/overlord-archive/commit/d55fd87853621b0cba7253407f8cb851971fd848))
* **web:** a real empty state for list pages, with Clear filters when a view hides every row ([#665](https://github.com/Les-Sherpas/overlord-archive/issues/665)) ([923b679](https://github.com/Les-Sherpas/overlord-archive/commit/923b679e5c3665165465537437ac64432c849b8e))
* **web:** the lead's status is a dot on the chat button's icon, not a line under it ([#669](https://github.com/Les-Sherpas/overlord-archive/issues/669)) ([c3fbe1a](https://github.com/Les-Sherpas/overlord-archive/commit/c3fbe1a9dc030d4334d5fdf334a3d721c5b4b132))


### Bug Fixes

* **daemon:** a restart releases its dead run's job claims at once ([#668](https://github.com/Les-Sherpas/overlord-archive/issues/668)) ([30b1b3a](https://github.com/Les-Sherpas/overlord-archive/commit/30b1b3ac19d50a564502b7e3a1a63196ffb77cd8))
* **web:** the list pages' empty state fills the area, centred, with no dashed card ([#670](https://github.com/Les-Sherpas/overlord-archive/issues/670)) ([f864187](https://github.com/Les-Sherpas/overlord-archive/commit/f864187e18226fe7fd2e09ce7e7cd9c944a2efe1))

## [1.2.0](https://github.com/Les-Sherpas/overlord-archive/compare/v1.1.0...v1.2.0) (2026-11-29)


### Features

* **web:** the rail's logo zone is back above the chat with the lead ([#662](https://github.com/Les-Sherpas/overlord-archive/issues/662)) ([da14069](https://github.com/Les-Sherpas/overlord-archive/commit/da140691aa40fb3909ecde746053f6bf5e3c7a7b))

## [1.1.0](https://github.com/Les-Sherpas/overlord-archive/compare/v1.0.1...v1.1.0) (2026-11-29)


### Features

* **upgrade:** Check now in the upgrade dialog; the dialog closes once an upgrade starts ([#659](https://github.com/Les-Sherpas/overlord-archive/issues/659)) ([9d1579c](https://github.com/Les-Sherpas/overlord-archive/commit/9d1579c1fb21f55b83b0332945914a743516cda9))

## [1.0.1](https://github.com/Les-Sherpas/overlord-archive/compare/v1.0.0...v1.0.1) (2026-11-29)


### Bug Fixes

* **release:** build the runtime on macos-15, macos-14 is retired ([#654](https://github.com/Les-Sherpas/overlord-archive/issues/654)) ([a40e306](https://github.com/Les-Sherpas/overlord-archive/commit/a40e3060a248bd3f507ac8257abec8d2d481ba93))
* sanitize the whole repository (262 defects fixed on proof) ([#658](https://github.com/Les-Sherpas/overlord-archive/issues/658)) ([86c46c4](https://github.com/Les-Sherpas/overlord-archive/commit/86c46c420a655f7021dec71e767d9fce49836484))
* **scout:** read a self-corrected answer, run a batch again when its answer is not a verdict ([#657](https://github.com/Les-Sherpas/overlord-archive/issues/657)) ([11ca236](https://github.com/Les-Sherpas/overlord-archive/commit/11ca23686736816de910befc03f111d89d9b9d23))
* **settings:** resetting an agent's model gives it the workspace's again ([#656](https://github.com/Les-Sherpas/overlord-archive/issues/656)) ([1fc8b3a](https://github.com/Les-Sherpas/overlord-archive/commit/1fc8b3a7f424b049e1a7a93f8836389190f019ef))

## [1.0.0](https://github.com/Les-Sherpas/overlord-archive/compare/v0.3.0...v1.0.0) (2026-11-29)


### Features

* **release:** release-please and a macOS arm64 runtime build attached to each GitHub Release ([#645](https://github.com/Les-Sherpas/overlord-archive/issues/645)) ([f1e8cb5](https://github.com/Les-Sherpas/overlord-archive/commit/f1e8cb5d896239c6c0ad4fd852a5d4c49345bdfd))
* **upgrade:** install and upgrade only from GitHub Releases, no checkout ([#650](https://github.com/Les-Sherpas/overlord-archive/issues/650)) ([72217c1](https://github.com/Les-Sherpas/overlord-archive/commit/72217c1d39a2cfa76d38b53e3d272c8511831550))
* **web:** OVERLORD_WEB_RP_ID is an overlordd.json setting ([#644](https://github.com/Les-Sherpas/overlord-archive/issues/644)) ([b504aff](https://github.com/Les-Sherpas/overlord-archive/commit/b504affb81291545e5a144bcf215a4ab4cf420be))


### Bug Fixes

* **model:** one-shot runs take any provider omp can run ([#647](https://github.com/Les-Sherpas/overlord-archive/issues/647)) ([840954a](https://github.com/Les-Sherpas/overlord-archive/commit/840954aff6d3bc3b25658b4b90b611c90e1ae793))
* **release:** release-please bumps the workspace crates in Cargo.lock ([#652](https://github.com/Les-Sherpas/overlord-archive/issues/652)) ([1c0b442](https://github.com/Les-Sherpas/overlord-archive/commit/1c0b442c3485fdb0f0844313d82fb82da63e61a4))
* **web:** settings rows share one fixed control column; the pane never scrolls sideways ([#648](https://github.com/Les-Sherpas/overlord-archive/issues/648)) ([c7a88cd](https://github.com/Les-Sherpas/overlord-archive/commit/c7a88cd50dc7931fbbf0d880f503b4aa8339b1a2))
* **web:** the merge chain's row keeps its width as its gate ends ([#649](https://github.com/Les-Sherpas/overlord-archive/issues/649)) ([2fe695b](https://github.com/Les-Sherpas/overlord-archive/commit/2fe695b191b993cd35fbbf335062ac6ee3893c6f))
