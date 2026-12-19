# écluse standalone: cutover checklist

Design: `ecluse-standalone-design` (approved). Build ticket: `ecluse-standalone-build`. Each step below changes live
merging or live infrastructure and **waits for Loup's go**; nothing here was applied. Order matters: a step's rollback is
valid only until the next step ran.

Already merged, no effect on live merging: Les-Sherpas/ecluse#1 (standalone crate, CI, release workflow),
sherpas-infrastructure#905 (ECR `ecluse`, role `ecluse-image-push`, `gke-ecr-pull` reads it).

## 0. Checks (done)

- An approval by a GitHub App turns `reviewDecision` to `APPROVED` under a 1-approval ruleset, and a push dismisses it
  (mq-spike#84, 2026-12-18; tested with `github-actions[bot]`, an App installation like `les-sherpas-overlord`).
- `GET /repos/{r}/rules/branches/{b}` needs Metadata:read (GitHub's permissions table): `les-sherpas-ecluse` has it.
- Still to do by hand: turn off the empty `les-sherpas-ecluse` check suite on every queued repo:
  `gh api -X PATCH repos/Les-Sherpas/overlord/check-suites/preferences --input - <<< '{"auto_trigger_checks":[{"app_id":6249984,"setting":false}]}'`
  (repo admin). Rollback: same call with `true`.

Decided after the design: no GitHub approval anywhere. écluse admits on the `queue` label and green checks (v1.0.1,
ecluse#3); overlord's main keeps 0 required approvals (sherpas-infrastructure#906 closed). Overlord labels a slot once
it is ready.

Done on 2026-12-18: steps 1 (écluse v1.0.0 then v1.0.1 live, sherpas-gitops#267, #269; timeout 45, #268), 3 (the
Overlord client, overlord#322, in release 13.8.0) and the check-suite preference of step 0.

## 1. Release écluse and deploy it behind the switch

1. Loup's go: tag `v1.0.0` on Les-Sherpas/ecluse main (`Cargo.toml` version = tag). `release.yml` pushes
   `226016658082.dkr.ecr.eu-west-3.amazonaws.com/ecluse:v1.0.0` and prints its digest.
2. PR on sherpas-gitops `gke/apps/ecluse/kustomization.yaml`: `images:` name `.../ecluse` (was `.../overlord-ecluse`),
   `digest:` the printed one; `statefulset.yaml` image `.../ecluse`. Same App, same PVC, same ConfigMap: the legacy
   `[[queue]]` for overlord keeps its behaviour (no approval required, POST still accepted). Add `discover_seconds`
   and `max_depth` only if the defaults (300, 5) are not wanted.
3. Merge the gitops PR; Argo CD syncs (the usual path, never by hand). Check `https://ecluse.sherpas.com/healthz`.

Rollback: repin gitops to the previous `overlord-ecluse` digest (`sha256:2901b999…`, v13.1.0).

## 2. Per-repo switch: enable the label lane on a repository (overlord first)

Prerequisites: step 1 live; an Overlord release containing the client change (below) deployed on the servers.

1. A PR on Les-Sherpas/overlord adding `.github/ecluse.toml` (the file is the switch):
   ```toml
   label = "queue"
   depth = 3
   check_timeout_minutes = 45
   queue_checks = ["changes", "rust", "web", "leaks"]
   admission_checks = ["changes", "rust", "web", "leaks"]
   squash = "conventional"
   ```
   It lands through the old path (the repo is still in `merge.ecluse-repos`). Within `discover_seconds` écluse serves the
   file's queue (it overrides the ConfigMap entry) and Overlord's label lane takes over: `merge_call` and the land refuse
   the repository, a ready slot gets the `queue` label.
   The label lane judges a head's checks on the file's `admission_checks` (every check but écluse's own when none are
   named), never on écluse's own `écluse` check run: an ejection or a queue-run outage leaves it red, and a slot marked
   ready again on that head with a `ci_override` naming `écluse` is labelled again without a new push. A `ci_override`
   covers only the checks it names.
2. Drop `merge.ecluse-repos` and `merge.ecluse-url` for overlord once a label-lane PR has merged (not required: the file
   wins).

Rollback: delete `.github/ecluse.toml` from main (écluse dequeues the queue's entries and says so; with the ConfigMap
queue still present the POST lane applies again).

## 3. Overlord release with the client side

Loup's go for the release (never before). The release only changes what Overlord does on repositories that have the
file; without the file nothing changes, so it can ship before step 2.

Rollback: revert the Overlord release; écluse still accepts `POST /v1/entries` until step 5.

## 4. More repositories (parole, then the product repos)

Per repository: install the App `les-sherpas-ecluse` (selected repositories), an `écluse: updates` ruleset
(sherpas-infrastructure `ecluse.tf` pattern), CI on `mq/**` pushes with no path filter, and the
file. Check CI fleet capacity first (README "Depth and the CI fleet"). Rollback per repository: delete the file, disable
the ruleset, uninstall the App.

## 5. Clean-up (done)

écluse dropped `POST`/`DELETE /v1/entries` and the ConfigMap `[[queue]]` list (Les-Sherpas/ecluse); sherpas-gitops#270
dropped the ConfigMap entry; Overlord dropped `merge.ecluse-repos`, the enqueue client, `crates/ecluse` and the
`overlord-ecluse` image; the ECR repository `overlord-ecluse` goes through sherpas-infrastructure terraform.
