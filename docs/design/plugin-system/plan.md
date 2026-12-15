# Plugin system: implementation plan

This plan builds [README.md](README.md) once the owner has approved it. Each ticket is its own pull request with its own
merge slot. A ticket depends only on the tickets in its **Depends** line, so tickets whose dependencies are met can run
in parallel. Tests are unit tests only (`AGENTS.md`). Every ticket keeps the coverage floors.

## Order

Dependencies only. An arrow means "needs":

```
P0 omp: versioned `plugin list --json`        optional, omp side, never blocks
T1  foundations
T2  permissions, consent, plugin-v1 API        ◀ T1
T3  Settings → Plugins                         ◀ T1 (its consent part ◀ T2)
T4  live topics, storage, plugin settings      ◀ T2
T5  Journal                                    ◀ T2
T6  Decisions                                  ◀ T4
T7  Chantiers                                 ◀ T4
T8  Messages, Actions                          ◀ T6, T7
T9  SDK, template, dev folders, plugin check   ◀ T1
T10 agent-made plugins                         ◀ T2, T9
```

Brief, Files, Artifacts, Notifications, Terminal and the item tabs are core and have no ticket (README section 10).

Plugins live in their own repository, Les-Sherpas/overlord-plugins (README section 8, Distribution): a plugin ticket's
`<name>/` folder goes there, one folder per plugin at its root, listed in its `.omp-plugin/marketplace.json`; the core
parts it needs (ops, permissions, contract fields) stay in this repository. That repository pins the Overlord release
whose SDK and `overlord plugin check` it builds against (`overlord.version`), so a plugin that needs a new core part
lands after the Overlord release carrying it.

Suggested sequence, for one implementer: T1, T2, T5, T4, T6, T7, T3, T8, T9. Several implementers can take
any ticket whose dependencies have merged.

## T1: Foundations (manifest, loader, registration, one reference plugin)

This ticket is the scope the owner asked for (manifest, loader, registration, one reference plugin). It adds no permissions,
no data API and no Settings UI. If it grows past one review, split it at the natural seam into two PRs:

- **T1a:** manifest, loader and `GET /api/plugins`.
- **T1b:** frame route, `SandboxFrame`, dock registration and the reference plugin. It depends on T1a.

**Files**

- `crates/overlord/src/plugins/{mod,manifest,loader,frame}.rs` (new).
- `crates/overlord/src/api/routes/plugins.rs` (new).
- `contract/plugin/v1/manifest.schema.json` (generated).
- `packages/api/src/plugins/query.ts`, `packages/core/src/plugins/{registry,bridge}.ts`.
- `packages/core/src/dock/state.ts`: the `ScreenTab`, registry input, and stored state `v: 2` with `screens` (a `v: 1`
  state reads as `v: 2` with no screens). Core tabs are untouched.
- `web/src/features/plugins/{PluginFrame,SandboxFrame}.tsx`. `SandboxFrame` is extracted from `ArtifactFrameView`;
  artifacts switch to it with no behaviour change.
- `web/src/features/dock/{Dock,DockTabs}.tsx`: render screen tabs.
- `contract/plugin/fixtures/reference/` (`plugin.json`, `web/index.html`, `web/main.js`), first `plugins/reference/`.
- `.omp-plugin/marketplace.json` at the repository root, since moved to Les-Sherpas/overlord-plugins.

**Interfaces**

- `PluginManifestV1` (serde + schemars, `deny_unknown_fields`). Its fields are `contract`, `screens[]` and `settings[]`,
  as in README section 2. `permissions[]` is parsed in T1 and must be empty until T2.
- `plugins::Loader::list(env, exec) -> Result<Vec<LoadedPlugin>, PluginListError>`. It runs
  `omp plugin list --json`, then reads each root's `plugin.json`.
- `LoadedPlugin { id, version, root, state: Ok(manifest) | Invalid(errors) | Unsupported(contract) }`.
- `GET /api/plugins` returns `PluginsView { plugins: PluginView[] }`.
- `POST /api/plugins/{id}/frame` returns `{url}`, a capability URL.
- `GET /plugins/v/{cap}/{*path}` serves the plugin's static files with the README section 3 CSP and the injected kit.
- Bridge v1 subset: `ready`, `init` (with `ThemeTokens`), `theme`, and the actions `setBadge` and `setSubtitle`.
  `openUrl` arrives in T2 with the `links` permission.

**Acceptance**

- With the reference plugin loaded (first from this repository's marketplace, now as a dev folder), a resident
  "Reference" tab appears after the core tabs. Its frame shows the workspace name, which is passed in `init`, in the
  current colour theme. A scheme switch recolours it live. Its badge comes from `setBadge`.
- Checked by hand in a browser on the reference frame, with the results in the ticket notes (decisions D22): `fetch`
  is refused, `document.cookie` is empty, `window.open` does nothing, and `parent.document` throws.
- An invalid manifest is listed by `GET /api/plugins` with JSON-pointer errors, and no tab appears.
- Rust unit tests cover the loader (scripted `Exec`), manifest validation, schema drift, frame-route containment and
  CSP, and cap expiry. Core tests cover registry order and bridge source/token checks. Web tests cover the
  `PluginFrame` loading and failed states.

## T2: Permissions, consent and `/api/plugin/v1`

**Depends:** T1.

**Files**

- `crates/overlord/src/plugins/{grants,api}.rs`.
- `crates/overlord/src/api/routes/plugin_v1.rs`.
- `packages/api` generation of the `plugin-v1` slice.
- `packages/core/src/plugins/grants.ts`.
- `web/src/features/plugins/ConsentDialog.tsx`.
- CI: the ignore-list rule in `.woodpecker/scripts/linux-oasdiff-breaking.sh` (an entry naming `/api/plugin/v1/`
  fails unless `contract/plugin/v2/` is added), and `scripts/contract-breaking.ts` for the manifest and bridge schemas
  (README section 8).

**Interfaces**

- `Permission`, a tagged enum, with the kinds of README section 4.
- `Grant { plugin_id, key_sha256, granted_ts }` in SQLite (`plugin_grants`, migration 73). The key covers the permission
  set and the plugin's omp components (README section 5). `GET /api/plugins` reports each plugin's `grant`
  (`granted` or `needs_review`) and `grant_key`; `POST /api/plugins/{id}/allow {grant_key}` stores it, and refuses a
  key that is no longer current. `init` carries `grants` (the kinds) and `permissions` (with their scopes).
- `x-overlord-permission` on every `plugin-v1` operation.
- The `call` and `action` bridge frames. The `openUrl` action comes with the `links` permission.
- The read operations: `workspace.get`, `sessions.list`, `tickets.list/get`, `pins.list`, `asks.list`, `todos.list`,
  `artifacts.list`.
- The write operations: `pins.done/undone`.

**Acceptance**

- An ungranted op is refused twice: by the host with `permission_denied` before any fetch, and by the server with 403
  and the same code.
- An upgrade that changes the permission set or the omp components puts the plugin in "needs review".
- The consent dialog lists every permission in the tier words, with its exact scopes, and the omp components by name.
- `openUrl` to an origin outside `links` is refused.
- A breaking change to a `plugin-v1` DTO or to either schema fails CI unless `contract/plugin/v2/` is added.

## T3: Settings → Plugins

**Depends:** T1. The consent part needs T2.

The ticket starts with the design rule's critique.

**Files**

- `web/src/features/settings/PluginsPane.tsx`, `packages/core/src/settings/sections.ts`.
- `crates/overlord/src/api/routes/plugins.rs`: install, uninstall, enable, disable, upgrade and marketplace actions,
  each run as `omp plugin … --json` through `Exec`.
- The settings `plugins.enabled` and `plugins.hidden`.

**Acceptance**

- From the pane, a user can add a marketplace, install, enable, disable, hide in a workspace, upgrade and remove a
  plugin.
- Each action's omp command and parsed result are covered by scripted-`Exec` tests.
- Removing a plugin drops its grants, settings and storage.
- The kill switch removes every plugin tab.

## T4: Live topics, storage and plugin settings

**Depends:** T2.

**Files**

- `crates/overlord/src/plugins/{storage,settings}.rs`.
- `api/topics.rs`: the new `artifacts`, `plugin:<id>` and `plugin-files:<id>` topics.
- `packages/core/src/plugins/topics.ts`.
- `PluginTopic` in the bridge schema.

**Interfaces**

- The bridge's `subscribe` and `changed` frames, with topics filtered by grants.
- The `storage.*` ops (1 MiB per plugin per workspace) and `settings.get`.
- Plugin `settings[]` rendered in the Plugins pane and stored in `settings` under `plugin.<id>.<key>`.
- `PluginTopic` is a closed enum without ids: `snapshot`, `sessions`, `session-status`, `todos`, `artifacts`, `plugin`
  (this plugin's storage and settings) and `plugin-files` (this plugin's declared files). The stream's `plugin:<id>` and
  `plugin-files:<id>` topics are relayed only to the plugin they name. `subscribe` carries an `id` and is answered by a
  `result`: `permission_denied`, with nothing subscribed, when a topic needs a permission the plugin lacks.
- The `/api/plugin/v1` operations are `storage.list` (`GET storage/keys`), `storage.get`, `storage.set`, `storage.delete`
  (`storage/value`, key in the query or the body) and `settings.get`; all five need no consent
  (`x-overlord-permission` `storage`, `settings`). The user reads and writes settings with `GET /api/plugins/{id}/settings`
  and `PUT /api/plugins/{id}/settings/{key}`; Settings → Plugins draws them (T3 adds the rest of that pane).

**Acceptance**

- A frame subscribed to an ungranted topic never receives it.
- Storage over quota gives `invalid_params` with the limit in the message.
- Changing a plugin setting fires `plugin:<id>`.

## T5: Journal as a plugin

**Depends:** T2. It is the first migrated screen.

**Files**

- `journal/` in Les-Sherpas/overlord-plugins (first `plugins/journal/` here): the port of #1217's `core/pilot/journal.ts`
  folding and `PilotJournal` view to the SDK.
- The host-side `session-event` relay in `packages/core/src/plugins/` and `transcript.read`.

**Acceptance**

- Journal is a resident tab that is live from the main session's events.
- The filters work.
- The plugin's folding tests run against `fakeHost`.
- No Journal code is in the core.

## T6: Decisions as a plugin

**Depends:** T4.

**Files**

- Core: `artifacts.list` gains `waiting_on_user`, the generic join of the artifact store and Overlord's lavish state
  (from #1211's `backlog.rs`).
- The `files.read` op with declared paths and the `plugin-files:<id>` fingerprint.
- `decisions/` in Les-Sherpas/overlord-plugins.

**Acceptance**

- Decisions lists the waiting pages and opens one in the Artifacts tab through `openArtifact`.
- `files.read` on an undeclared path is refused.

## T7: Chantiers as a plugin

**Depends:** T4.

**Files**

- `crates/overlord/src/plugins/github.rs`: the `github.graphql` op. It parses the document (`graphql-parser`) and
  refuses mutations, subscriptions and multi-operation documents. It picks the `github.accounts` account from the
  grant's owners, and applies the rate bucket, the timeout, the size cap and the typed `missing_scope` reason.
- `chantiers/` in Les-Sherpas/overlord-plugins: the port of #1202's progress and criticality rules to TypeScript, with
  tests, and the cache in `storage`.

**Acceptance**

- Chantiers renders the board from the `board` setting and refreshes every 15 minutes while mounted.
- A token without `read:project` shows the scope note.
- The rate bucket refuses the 61st call in a minute with `rate_limited`.
- A document holding a `mutation` is refused with `invalid_params`.

## T8: Messages and Actions as plugins

**Depends:** T6 and T7 (`artifacts.read`, `files.read`, `github.graphql`, `storage`).

**Files:** `messages/` and `actions/` in Les-Sherpas/overlord-plugins, as launcher dock screens.

**Acceptance**

- Behaviour matches #1206 and #1210 inside the dock.
- Snooze persists through `storage` rather than the browser.
- The rail-page form waits for a `pages[]` contract minor (decisions D12).

## T9: Author workflow

**Depends:** T1. The test harness grows with T2 and T4.

**Files**

- `plugin-sdk/`: client, generated types, `testing/fakeHost`, `template/`. It stays here, generated next to the
  contract; Les-Sherpas/overlord-plugins takes it from the tag of the release it pins (sparse clone of `plugin-sdk/`).
- The `overlord plugin check <dir>` verb, which that repository's gate runs from the pinned release's binary.
- `plugins.dev_dirs`: passed to omp sessions as `--plugin-dir`, served `no-store`, with `plugin:<id>` fired on `web/`
  mtime changes.

**Acceptance**

- Copying the template and adding its folder to `plugins.dev_dirs` shows its tab.
- Saving a file reloads the frame.
- `plugin check` reports a bad icon at `/extensions/com.les-sherpas.overlord/screens/0/icon`.

## P0: omp, versioned `plugin list --json` (optional)

This is proposed to the main session as an omp-side change. It is additive: a `schemaVersion` field and a documented
JSON Schema for `omp plugin list --json`. It never blocks T1, which reads the current shape into a typed struct.

## T10: Agent-made plugins

**Depends:** T2, T9.

**Files**

- `crates/overlord/src/plugins/personal.rs` and `crates/overlord/templates/personal-plugins/`: the personal workspace,
  seeded at overlordd's start, with its `AGENTS.md` and the `overlord-plugin` skill; its plugin folders added to
  `dev_dirs` (README section 13).
- `overlord plugin lint <dir>` and `overlord plugin screenshot <dir>`, and the tools `plugin_check`, `plugin_lint`,
  `plugin_screenshot`.
- The `card` tool: an action card in the chat, its buttons' answer back to the main session as a message.

**Acceptance**

- Seeding is idempotent, rewrites drifted template files, and keeps the user's plugin folders and git history.
- A personal plugin with permissions is `needs_review`, its frame refused until the web user allows its exact grant
  key, and no token caller can allow it.
- A worker's card has no buttons.
