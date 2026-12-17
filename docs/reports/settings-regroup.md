# Settings regrouped: Proposal A

Settings now follows the inventory's Proposal A (lavish artifact `art-bdeauktf`, "Overlord settings: full inventory and
proposed grouping"). That means 14 groups in task order, each with a one-line purpose. Timers and limits sit under an
Advanced fold. The CLI (`overlord config get`) and the API group rows the same way as the page. No setting id, default or
behaviour changed.

| # | Group | Where its rows came from |
|---|---|---|
| 1 | Models and providers | Models |
| 2 | Roles: what each session starts with | Roles, Task prompts, Voice, workspace and user name |
| 3 | Session pool and lifecycle | Sessions (pool, watchers), ticket worktree |
| 4 | Supervision: stalls and nudges | Capacity's stall and nudge clocks, the merge call nudges |
| 5 | Merging and GitHub | Merge |
| 6 | Security, sign-in and secrets | Secrets, a node's exec rule, the sign-in host settings |
| 7 | Nodes and hosts | Capacity's node rows |
| 8 | Memory | Sessions' memory rows |
| 9 | Automation, upgrades, backup and telemetry | Schedules, Upgrade, Backup, Telemetry |
| 10 | Integrations and plugins | Vigie, Scouts, MCP servers, MCP logins, Skills, Plugins, Marketplaces, server browser |
| 11 | Panel and workspace display | Panel, Experimental |
| 12 | Vocabulary | Vocabulary |
| 13 | Personal: this browser | Appearance, Reading, Install app (the browser's own) |
| 14 | Host runtime and deployment | Capacity's processing queue and CLI rows, host-only settings |

Old `?section=` and `?tab=` links land on the new group. A section name Vigie still sends (`Scout`, `Prompts`,
`Schedules`…) reads as the group it moved to.

## Before and after

Merge, before and after:

![Merge before](settings-regroup/before-merge.png)
![Merging and GitHub after](settings-regroup/after-merge.png)

Roles, before and after:

![Roles before](settings-regroup/before-roles.png)
![Roles after](settings-regroup/after-roles.png)

Security and Integrations, after:

![Security after](settings-regroup/after-security.png)
![Integrations after](settings-regroup/after-integrations.png)

## Cleanups applied

- **Six hidden host settings are now listed:** `worktree.command`, `worktree.root`, `browser.socket`, `browser.port`,
  `plugins.chrome` and `plugins.marketplace`. `config set` already wrote them; now `config get` and the page show them.
- **Eight host settings show read-only:** `OVERLORD_AUTH_ALLOW`, `OVERLORD_WEB_ORIGINS`, `OVERLORD_GOOGLE_CLIENT_TYPE`,
  `OVERLORD_GOOGLE_CLIENT_SECRET`, `OVERLORD_ADMIN_CONTACT`, `OVERLORD_API_HOST`, `OVERLORD_PROCESSES_CAPACITY` and
  `OVERLORD_WEB_DIST`. Overlordd reads them from overlordd.json (else its environment), but no `config set` reaches them.
  Each one shows in its group, and its note says where to change it. The client secret shows only "set" or "not set".
- **Dead sections removed:** `Janitor` (no row since the nightly sweep went), `Scouts` (now a heading inside
  Integrations) and the nine tabs.
- **`OVERLORD_DB` dropped:** nothing reads it (grep: only two doc comments, a refusal message and a biome comment). Those
  four now name `OVERLORD_STATE_DIR`.

## Flagged, left as is

- **The `upgrade.*` and `doctor.step-timeout-seconds` rows** are already gone on main. Only a stale stored value may
  remain in `state.db`, and deleting data needs a migration and Loup's call.
- **`merge.default-off`, `merge.enabled.*`, `merge.repo.*` and `reviewers.model`** are migration-only legacy ids, already
  folded. Nothing more to remove.
- **No duplicates were merged:** none is exact.
  - `secret.key` is the key's status and add-secret action; `backup.identity` is the editor of the same path.
  - `merge.admin.window-minutes` and `guard.push.window-minutes` are two separate values.
  - `github.accounts` and `github.user` mean different things.
  - `OVERLORD_GOOGLE_CLIENT_SECRET` is the fallback of the `GOOGLE_CLIENT_SECRET` secret.
  - `chat.navigator` remembers the last pick; `overlord-reading.navigator` is the setting.

  Merging any of them changes behaviour.
- **Renames are out of scope:** the inconsistent separators and units (`_` vs `-`, minutes, seconds, ms) stay, and ids
  are unchanged.
- **Moves that are not regrouping are out of scope:**
  - the vocabulary as one editor;
  - secrets on a page of their own;
  - implementation constants taken off the page (they sit under Advanced instead);
  - `OVERLORD_ADMIN_CONTACT` added to `DAEMON_SETTINGS`, which would make it writable.
- **Not on the page:** pure environment variables (install layout, container and deployment variables, node-side
  variables). The inventory says to document them under deployment only.
