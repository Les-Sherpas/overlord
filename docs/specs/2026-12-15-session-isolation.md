# Sessions run as their own Unix users

Closes ARCH-1 (file part), CRED-1 (at-rest part), CRED-4, MIMIC-1 (session part) and HOST-2 part 2 of
`designs/security-study.md`. Linux central only; a node (a Mac) keeps running sessions as its user.

## The boundary

overlordd keeps every secret under the `overlord` user: its state dir (`state.db`, `api-token`, `mimic-key`,
`woodpecker.token`, `vigie-*`), `~/.config/gh/hosts.yml`, `~/.ssh`, `~/.config/sops/age/keys.txt`, the omp
`credential.key`, the agent dir. A session's `omp` and everything it runs execute as another uid, so reading any of
them is `EACCES`, whatever the guard misses. The guard stays as the early, explained refusal; the kernel is the
boundary.

| Who | Unix user | Reaches |
| --- | --- | --- |
| overlordd | `overlord` | everything above; no capability once booted |
| the spawner | `overlord` + `CAP_SETUID CAP_SETGID CAP_KILL` | nothing; starts and signals session processes |
| a main session | `overlord-main` | the shared agent dir (MCP logins), its own area, the code tree |
| any other session | one of the pool `overlord-s01…sNN`, leased for the session's life | its own area, the code tree |
| git that overlordd runs in the code tree | `overlord-code` | the code tree only |

Users and groups are the host's (overlord-ansible): every session user is in `overlord-agents`, which owns the code tree
(`~/code`, `~/.herdr/worktrees`: setgid, group-writable, `core.sharedRepository=group`); `overlord` is in each session
user's private group so it reads their transcripts and cleans their areas. `~overlord` is `0711`: sessions reach the
code tree and the toolchains by path and list nothing; every other entry of it is `0700`.

## Switching users: the spawner

`overlord.service.d/50-session-isolation.conf` gives the unit `AmbientCapabilities` and `CapabilityBoundingSet` of
exactly `CAP_SETUID CAP_SETGID CAP_KILL`, `UMask=0007` (the state dir is `0711`: a file overlordd makes there without an
explicit mode stays out of every session's reach), names the pool (`OVERLORD_SESSION_USERS`), and keeps
`NoNewPrivileges=true`. At `overlord daemon`'s first instruction, before any thread (capability sets are per thread),
overlordd starts `overlord __spawner` and then drops every capability of its own. The spawner listens on
`<state>/spawner.sock` (`0600`; a peer whose uid is not its own is dropped) and serves one request per connection:
spawn (user, argv, env, cwd, the three stdio fds by `SCM_RIGHTS`; it answers the pid, then the exit), signal, and reap
(SIGKILL every process of a pool user). It accepts only a user of the pool, `overlord-main` or `overlord-code` (never
uid 0 nor overlordd's), signals only pids it spawned, and executes nothing but util-linux `setpriv --reuid --regid
--groups --inh-caps=-all --ambient-caps=-all --no-new-privs -- <argv>` (`unsafe_code` is forbidden, so no `pre_exec`):
the capabilities reach `setpriv` through the ambient set and never the session. When overlordd's end of its stdin
closes, the spawner terminates its children and exits. No sudo, no setuid or file-capability binary. Without the
drop-in nothing changes; with the pool named but no spawner, no session starts (fail closed) and overlordd says why.

## A session's area

`/var/lib/overlord-sessions/<session>/` is made by overlordd, owner `overlord`, group the session user's, mode `3770`
(setgid, sticky): `home/` is `HOME` (`.gitconfig`: a copy of overlordd's plus the credential helper; `.local/bin/gh`,
the shim, first on `PATH`; links to the shared toolchains and omp's plugins), `agent/` is `PI_CODING_AGENT_DIR` (its
transcripts, `agent.db`, `models.yml`, `mcp.json`; a main session keeps the shared agent dir), `tmp/` is `TMPDIR`,
and `omp/` (`2750`, read-only to the session) holds copies of what omp is handed: the `--config` overlays, the `-e`
extensions with their `lib/`, the `--append-system-prompt` files. When the session ends, overlordd sets the area to
`0700 overlord:overlord` and kills every process of the pool user: the slot's next tenant cannot reach the previous
one's transcripts. No `GIT_CONFIG_*` variable is set (the guard refuses a push under one).

A session that starts in overlordd's own directory under its state dir (`sessions/<name>`, `workspaces/<key>`) gets it
`2770`, group `overlord-agents`, never the session user's: a workspace's directory is where its main session and its
special roles all start, each as its own user, and a session's own directory outlives its lease (resumed, it may run as
another pool user). The host's setup shares what overlordd or an earlier user left inside (`share-tree.sh group
overlord-agents rw setgid`), as root. Before any session starts, overlordd makes the agent mesh's token
(`<daemon dir>/token`) its own, `0640 overlord:overlord-agents`: omp makes it `0600` of its maker, which no other
session user could read.

omp's own hardening would reset an agent dir to owner-only `0700` and `agent.db` to `0600` on every open. That reaches
the shared agent dir (owner `overlord`, group `overlord-main`): an omp overlordd runs there — the MCP login child of
Settings, as the owner — would lock every main session out until the host setup re-ran. Under isolation every contained
omp therefore gets `OMP_AGENT_DIR_SHARED_GROUP=1` (`crate::omp::contained`), keeping the dir setgid `2770` and the
databases `0660`.

## Credentials reach a session only through overlordd

- **Models (MIMIC-1).** A session's `models.yml` reads the hub *gateway* key (models only) from
  `/var/lib/overlord-sessions/.shared/mimic-gateway-key` (`0640 overlord:overlord-agents`). overlordd's own hub key
  (access `issuer`, sec-mimic-keys) stays `0600` in its state dir.
- **GitHub.** `POST /api/github/token {repo, workflows?}`, for a session principal only, a repo whose owner has a
  `github accounts` entry in the session's workspace, audited. The session's `git` asks through `overlord
  git-credential`; a `gh` shim first on its PATH runs the real `gh` with `GH_TOKEN` in the child only and refuses `gh
  auth`. The source is a trait (`github_broker::GithubTokenSource`). **While the source is the account token, the
  broker hands any session that classic token**: no worse than today's readable `hosts.yml`, but ARCH-1's GitHub part
  closes only with the App source (ticket `scoped-github-credential`). A push touching `.github/workflows` goes
  through the main session until the App mints `workflows:write`.
- **Everything else** (`with_credentials`, vault grants) already passes through overlordd.

## What overlordd runs in the code tree

Sessions write the shared `.git` (config, hooks), so overlordd never runs `git` there as `overlord`: its `git` calls
under the code roots go through the spawner as `overlord-code`.

## Verification

`pr / isolation` (Linux, `sudo` creates the users) starts a real `overlord __spawner` with the three capabilities and
runs, as a pool user: reads of `state.db`, `api-token`, `mimic-key`, `~/.config/gh/hosts.yml`, the age key and another
session's transcript, each `EACCES`; `overlord guard check` on a git push passing; and the spawner refusing uid 0.

## Known limits

- The agent mesh's daemon dir is shared (`2770 overlord-agents`): a session can see mesh traffic, as today, and could
  replace the mesh's token, which overlordd takes back at the next session start.
- overlordd's session and workspace directories (`<state>/sessions/*`, `<state>/workspaces/*`) are the agents' group:
  a session reaches another's working directory (never its area, its transcripts or its agent dir), as it reaches the
  code tree.
- MCP servers whose secrets sit in `mcp.json` reach every session given that server (per-role sets: sec-api-trust).
- A non-main session has no MCP OAuth login (those live in the shared `agent.db`).
- `/proc` `hidepid=2` (gid exception for `overlord`) and `ptrace_scope=2` remain host hardening on top.
