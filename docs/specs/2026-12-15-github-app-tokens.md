# GitHub App tokens for agent sessions (CRED-2)

Status: sessions' source built (`crates/overlord/src/github_app/`) and wired into the broker (`github_broker::source_for_daemon`, `github.token-source = "app"`); the default stays `account` until Loup registers the App. Phase 2 (overlordd's own `gh` calls, ticket `github-app-overlordd`) is **not done**.

Closes CRED-2 of `designs/security-study.md` and the GitHub part of ARCH-1: no session holds a classic, no-expiry, 21-scope token (`admin:org`, `admin:enterprise`, `delete_repo`, `workflow`, …). A session's GitHub credential becomes an installation token of an App: one repository, at most one hour, no administration permission.

## 1. Inventory: what touches GitHub today

Every call site was read (`crates/overlord/src`, `crates/overlord-core/src`). All use the account token from `gh auth token -u <account>` (`merge::gh::gh_env`; account per owner from the `github.accounts` setting) or the active `gh` login.

| Who | What | GitHub permission |
|---|---|---|
| A session (via `gh`, `git`) | push its branch, open/read/comment PRs, read checks and CI logs, read other repos' PRs | contents:write, pull_requests:write, checks:read, statuses:read, actions:read |
| A session, rarely | push a change under `.github/workflows` | workflows:write |
| overlordd, merge slots (`merge/*`) | read PRs, checks, compare, trees, blobs, repo facts (`GET repos/R`) | contents:read, pull_requests:read, checks:read, statuses:read, metadata |
| overlordd, land (`merge/land.rs`) | `update-branch`, `merge` (squash), close PR, `revertPullRequest` | contents:write, pull_requests:write (+ ruleset bypass on protected bases) |
| overlordd, `ci_main/*` | read main's history and checks, **rerun failed jobs**, job logs | actions:write, actions:read |
| overlordd, waits, upgrade, doctor | `gh pr view`, releases, `gh release download`, commit/compare reads on overlord, homebrew-tap and pinned tool repos | contents:read |
| overlordd, plugin GraphQL route | arbitrary read query | any read |
| overlordd, `swarm/worktree.rs` | `git fetch`/`ls-remote` over HTTPS | contents:read |

Not called anywhere by overlordd or a session: rulesets, branch protection, environments, secrets, deployment approvals, org members, repository deletion or creation, hooks, audit log. overlordd runs no `git push`.

Stays a human action and is never minted: repository, org and ruleset settings; `release` environment approval; secrets; deleting anything; App registration and installation. The App has none of the permissions for them (`administration`, `environments`, `secrets`, `organization_*`, `members`), so a token cannot do them whoever asks.

## 2. Decision: two Apps

1. **`overlord-agents`** (this PR): sessions' tokens. Narrow, per repository, minted by overlordd on request.
2. **`overlord`** (phase 2, not done): overlordd's own reads, land and CI reruns (`actions:write`, `administration:read` for `allow_*_merge`, bypass on the protected base). Kept apart so a session token can never gain what the land needs, and so a leak of one key does not hand over the other's permissions.

Not reused: `les-sherpas-release` (6224905) is the release chain's, and `ecluse-spike` (6217700) is a throwaway to delete.

## 3. `overlord-agents`

Permissions (`docs/specs/github-app/manifest.json`): contents write, pull_requests write, checks read, statuses read, actions read, workflows write, metadata read. No webhook, no events, private to Les-Sherpas.

Workflows is on the App as a ceiling only. A token holds it only when asked (§5). A test pins that the manifest covers every permission the minter asks and contains no administration-class permission.

Installation: Les-Sherpas, **only selected repositories**: those sessions work on (overlord, mimic, vigie, sesame, oh-my-pi, overlord-ansible, sherpas-infrastructure, homebrew-tap). A repository not installed gets a refusal naming how to install it.

Personal repositories (Ephasme, spare-cycles) are outside an org App: those sessions keep Ephasme's `gho_` token, which stays in `hosts.yml` of overlordd's user only (§7).

## 4. Minting

`GithubAppMinter::token(repo, use)` (`github_app/mod.rs`):
1. Sign the App JWT (RS256, `iss` = App id, valid at most 9 minutes, backdated a minute) with `github-app.pem`.
2. `GET /repos/{o}/{r}/installation` → installation id (kept per repository).
3. `POST /app/installations/{id}/access_tokens` with `repositories: [r]` and the permissions of the use.
4. Check the answer grants exactly those permissions (minus the `metadata: read` GitHub adds) and exactly that one repository. Anything wider is refused and never cached.
5. Cache per (repository, use) while more than 10 minutes remain. Past that a new token is minted. A token lives 1 h on GitHub; a session never holds one with under 10 minutes left at hand-out.

Refresh: there is none to run. The session-side helper (`overlord git-credential`, the `gh` shim; sec-session-isolation) asks overlordd on each use, so a long session simply gets a new token when the old one is near its end.

Errors: not installed → refusal with the install path; 401/403 from GitHub → refusal naming the status and message; 5xx/timeout → unavailable/unanswered, never retried blind.

## 5. Gating `workflows`

The seam is `POST /api/github/token {repo, workflows?}` for session principals (sec-session-isolation, sec-api-trust). The App source maps `workflows: false` to `Use::Session` and `true` to `Use::SessionWithWorkflows`. It mints the second only for the **main session's principal**; any other session gets 403 `workflows token: main session only`. Rationale: a workflow change reaches CI secrets only after a reviewed PR and a `release` environment approval, main already owns the push ladder, and an approval card per workflow push would slow main's normal release fixes. A card through sec-api-trust's approvals can replace the main-only rule later without changing the minter.

## 6. Key custody

`github-app.pem` and `github-app.json` live in overlordd's state dir, 0600, in `SECRET_FILES` (the guard bars them, the file API never serves them). With sec-session-isolation sessions run as other Unix users, so the key is unreadable to them; its CI job proves it for the state dir. The key never appears in a log, an API answer or a `Debug` (the type prints `AppKey(..)`, a token prints without its value).

Registration puts the key on whoever runs the exchange (§8); the Mac does not hold it.

## 7. Effects and limits

- PRs opened with an App token are authored by `overlord-agents[bot]`. This closes self-approval: a human or reviewer account can approve it (MERGE-1's ruleset is still Loup's to set).
- `contents: write` lets a session push any unprotected branch of its repository. Protecting `main` is the ruleset's job (`github-main-rulesets`), not the token's.
- An installation token cannot call user-scoped endpoints (`gh auth status`, `viewer`): the session `gh` shim refuses `gh auth` anyway.
- Rate limit is per installation, shared by every token of it.
- A leaked token is limited to one repository for at most an hour.

## 8. Settings to apply (Loup) and cutover

Not done here and never done by a session: org settings, rulesets, secrets, revoking the classic token.

1. Registration: open `docs/specs/github-app/register.html` in a browser signed in as an org owner, click **Register overlord-agents on GitHub**, then **Create GitHub App for Les-Sherpas**. GitHub redirects to `https://github.com/Les-Sherpas/overlord?code=XXXX&state=overlord-agents`. Send `XXXX` to the main session within one hour (single use).
2. Exchange (overlordd's host, as its user): `scripts/github-app/exchange.sh XXXX` writes `github-app.json` and `github-app.pem`, 0600, and prints the App id and slug only.
3. Installation: `https://github.com/organizations/Les-Sherpas/settings/apps/overlord-agents/installations` → **Install** → **Only select repositories** → the list of §3.
4. Switch: set `github.token-source` to `app` in `overlordd.json` (or the environment) and restart overlordd. With no App registered, every token ask is refused naming `exchange.sh`. Check with a session: `overlord github token --repo Les-Sherpas/overlord` returns `source: app` and an `expires_at` within the hour.
5. Interim for overlordd's own calls (phase 2 pending): replace the classic token in `hosts.yml` by a fine-grained PAT on the Les-Sherpas repositories (contents, pull requests, actions write; metadata/checks/statuses read; no administration), 90 days at most. Loup action.
6. Then Loup can revoke the classic `ghp_` token and rescope Ephasme's `gho_` to the personal repositories only.

Phase 2 (follow-up, not in this PR): the App `overlord` for overlordd (`gh_env`, land, `ci_main`), so the PAT of step 5 also goes.
