# écluse

The Les-Sherpas merge queue for private repositories, where GitHub's own queue needs Enterprise Cloud. It builds each
queued pull request together with everything ahead of it, lets CI (Woodpecker or GitHub Actions) test that exact tree,
and merges through GitHub only what passed. Design: `designs/merge-queue-service.md`; algorithm choice:
`designs/merge-queue-algorithm-woodpecker.md`; phase 0 measurements: [docs/ecluse/phase-0.md](../../docs/ecluse/phase-0.md).

## How a pull request lands

1. **Queued**: by overlordd (`POST /v1/entries`, for a slot of a repository in `merge.ecluse-repos`) or by a person
   adding the queue's label (default `queue`). Admission: open, not a draft, on the queue's base, its
   `admission_checks` green on its head.
2. **Built**: up to `depth` entries build at once. Entry *i*'s candidate is its pull request squashed (rename-blind
   3-way merge, `git merge-resolve`) onto entry *i−1*'s candidate, or onto the window's root for the first: the base
   tip, or, while that tip is écluse's last landing, the candidate it landed (same tree), so the builds already behind
   it stay valid. The merge base is always GitHub's, from the base tip and the head, never from the candidate's own
   ancestry ([docs/ecluse/merge-base.md](../../docs/ecluse/merge-base.md)). It is pushed to `mq/<base>/<entry id>`, and
   CI runs on that push.
3. **Judged**: its `queue_checks` on the candidate (commit statuses and check runs, by name, `*` a wildcard). Red, or
   past `check_timeout_minutes`: the entry is ejected and every entry behind it is built again without it.
4. **Landed**: green entries at the front merge in order through `PUT /pulls/{n}/merge` (squash, pinned to the head
   the candidate was built from). Each landing's tree must equal the candidate's tree, and its parent the tip écluse
   built on; otherwise the queue **halts** (nothing more lands, nothing is reverted; `ecluse resume` after a look).
5. **Told**: an `écluse` check run on the pull request's head shows the position and state. An ejection is a red check
   run, a PR comment, and the label removed. overlord reads the red check run as any red check: the slot goes back to
   `preparing` and its session is told.

Leaving the queue: the head moves (`head_moved`), the PR closes or merges elsewhere (`closed`), becomes a draft or loses
its label (`dequeued`), does not merge onto the entries ahead (`conflict`, with paths), GitHub refuses the merge
(`not_mergeable`), red (`checks_failed`), too slow (`timeout`). A push to the base by anyone but écluse (an admin
bypass) rebuilds every candidate on the new tip. Three red builds in a row drop a queue to depth 1 (`ecluse depth`
raises it again).

## Configuration: `ecluse.toml` in the state dir

```toml
poll_seconds = 20               # one pass over every queue; GitHub polling, no webhook
listen = "127.0.0.1:8791"       # the API
max_builds = 2                  # queue builds in flight across all queues: the share of the CI fleet écluse may hold

[[queue]]
repo = "Les-Sherpas/overlord-plugins"
base = "main"
depth = 1                       # 1..=5; see "Depth" below
check_timeout_minutes = 30
queue_checks = ["ci/woodpecker/push/check", "ci/woodpecker/push/leaks"]
admission_checks = ["ci/woodpecker/pr/check", "ci/woodpecker/pr/leaks"]
```

Woodpecker names a push's statuses `ci/woodpecker/push/<workflow>`, which is what a candidate gets; a pull request's
head carries the `pr` ones. An Actions repository lists its job names (`CI verdict`). An empty `queue_checks` means
every check on the candidate.

A change to the file needs a restart; pause, resume, depth and dequeue act on the next pass (`ecluse` CLI).

## What a repository needs before it is queued

1. **CI on `mq/**` pushes, with no path filter.** Woodpecker: one more `when` entry on every gating workflow
   (`- event: push` / `branch: mq/**`). Actions: `on: push: branches: ['mq/**']`. Deploy and release workflows keep
   their `main`/`dev` filters. A path filter would see only the candidate's last commit and never report.
2. **The App `les-sherpas-ecluse` installed on it** (only selected repositories).
3. **A ruleset "écluse: updates"** on the default branch: rule *Restrict updates*, the App as its only bypass actor
   (`always`), so only écluse moves the base. The existing PR ruleset stays, with the App **not** on its bypass list:
   GitHub still enforces it on the App's merges. A ruleset that requires an approval therefore needs one on each PR
   before it can land (mimic's does: see phase-0.md).
4. **Squash merges allowed.**

Rulesets and installations are in sherpas-infrastructure (`environments/github`): a pull request Loup merges, never a
change by hand.

## Running it (the shared GKE cluster)

écluse is team infrastructure: it runs on the GKE Autopilot cluster `dagster-cluster` (project `sherpas-raw`), never
on a person's server. Its manifests are in sherpas-gitops (`gke/apps/ecluse`); its secrets, DNS name, Cloud Armor
policy and image repository are in sherpas-infrastructure (`environments/gcp/iam`, `environments/aws`).

- **Image** `overlord-ecluse` (target `ecluse` of `docker/server/Dockerfile`: the release's binary, git, CA roots,
  user 2600): built and pushed to private ECR by `release / servers` and KMS-signed by `release / server-index` with
  every release (linux/amd64; its digest is in the release's IMAGES asset).
- **Pod**: one StatefulSet replica (a queue has one writer), priority `sherpas-apps`. `ECLUSE_STATE_DIR` is the PVC
  (`ecluse.db`, the clones); `ECLUSE_CONFIG` the ConfigMap holding `ecluse.toml` (with `listen = "0.0.0.0:8791"`);
  `ECLUSE_APP_DIR` the read-only Secret holding `github-app.json` and `github-app.pem`.
- **Secrets** (Secret Manager, `gke-apps-ecluse-<name>`, through External Secrets, read only by the namespace's
  `secret-reader`): `app-key`, `app-id`, `api-token`. `ecluse.toml` names the token file in `api_token_files`, so
  overlordd's token is the one in Secret Manager; `ecluse token add` is for a local run only. No CI job reads any of
  them: CI only builds the `mq/**` branches the App pushes.
- **Reach**: `ecluse.sherpas.com` on the shared Gateway, a Cloud Armor allowlist of the Overlord server's address in
  front. Every API route but `/healthz` needs the bearer token. écluse calls GitHub; nothing calls écluse but overlordd.

To hand a repository to it, once the deployment answers `https://ecluse.sherpas.com/healthz`:

1. Install the App on the repository (only selected repositories) and merge its "écluse: updates" ruleset
   (sherpas-infrastructure).
2. Add the repository's queue to the ConfigMap's `ecluse.toml` (sherpas-gitops); Argo CD rolls the pod.
3. In overlord: `merge.ecluse-url` = `https://ecluse.sherpas.com`, the token in overlordd's state dir as
   `ecluse-token` (0600), and the repository in `merge.ecluse-repos`. From then on overlordd queues its callable slots
   there, `merge_call` refuses them and the land never merges them.

A local run (the phase 0 spike): `scripts/github-app/exchange.sh --app ecluse <code>` writes the App's files in the
state dir, `ecluse serve` with an `ecluse.toml` there; `ecluse token add <name>` makes an API token.

## CLI

`ecluse [--state-dir DIR] <verb>` (default `$ECLUSE_STATE_DIR`, else `~/.local/state/ecluse`):
`serve`, `status [--json]`, `pause <owner/name#base> [reason]`, `resume <owner/name#base>` (also lifts a halt),
`depth <owner/name#base> <1..5|config>`, `dequeue <entry id> [reason]`, `token add|revoke <name>`,
`metrics [<owner/name#base>] [--since <unix seconds>]`, `check`.

## API

Every route but `/healthz` takes `Authorization: Bearer <token>` (a token of `api_token_files`, or of `ecluse token add
<name>`; stored hashed): reads show the titles of private pull requests.
`GET /healthz` (503 while a queue had no successful pass in five poll intervals), `GET /v1/queues`,
`GET /v1/entries/{id}`, `POST /v1/entries` `{repo, base, pr, head_sha, title?, message?, requested_by?}` (201, 200 when
already queued at that head, 409 with the reason), `DELETE /v1/entries/{id}?reason=`.

## Depth and the CI fleet

Per queue (decided 2026-12-16): overlord 3 (up to 5 at peak), sherpas-api 2, sherpas-front-static 2, every other
repository 1. Each queue build is one full CI run of the repository, on top of the push CI its base still runs after
each landing. Woodpecker schedules in creation order with no priority, so queue builds wait behind, and delay,
everyone's: `max_builds` caps how many écluse holds at once across all queues.

What it costs the Linux fleet at peak, in workflow slots held by queue builds (8 slots today; 12 if agent r4, added by
sherpas-infrastructure#768, reports):

| Queue | Workflows per build | Depth | Slots held at peak | Share of 8 / 12 |
|---|---|---|---|---|
| overlord-plugins | 2 (`check`, `leaks`) | 1 | 2 | 25 % / 17 % |
| sherpas-bo | 1 (`pipeline`) | 1 | 1 | 13 % / 8 % |
| sherpas-front-static | 3 | 2 | 6 | 75 % / 50 % |
| sherpas-api | 11 | 2 | 22 | 275 % / 183 % |

The product repositories do not fit today's fleet at their decided depths while their base keeps its own push CI: the
replay in `designs/merge-queue-algorithm-woodpecker.md` §3.3 puts other workflows' median wait at 12.2 min instead of
3.0 on 8 slots (0.6 instead of 0.0 on 12). No agent is rented for this (about 163 EUR/month, Loup's call); retiring the
base's duplicate push CI once the tree check has held is the free lever (design §5.2, Phase 3).

## Rollback, per repository

1. In overlord: remove it from `merge.ecluse-repos`. Its slots go back to being called and landed by overlord (a slot
   queued in écluse but not yet landed: `DELETE /v1/entries/{id}` first).
2. In sherpas-infrastructure: disable or delete the ruleset "écluse: updates" (and uninstall the App) so people and
   overlord can merge again.
3. Remove the queue from the ConfigMap's `ecluse.toml` (sherpas-gitops).

The whole service: delete the Argo CD Application `ecluse` (its PVC is kept), or revert its gitops PR. Nothing else
depends on écluse: the `mq/**` CI trigger can stay. Its leftover `mq/*` branches can be deleted.

## Not in this version

Priorities and queue jumps, automatic retry of a red build, HEADGREEN, cancelling builds écluse threw away (they run
out), batching, webhooks, the per-repository config in the repository, any UI beyond the check run and `status`.
