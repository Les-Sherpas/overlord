# Overlord plugins: dock screens first

Status: **built**, except as noted. Plan tickets T1 to T4 and T9 are in Overlord; the first-party plugins `chantiers`,
`decisions` and `journal` (T5 to T7) live in Les-Sherpas/overlord-plugins; Messages and Actions (T8) are not ported.
Agent-made plugins are section 13 (plan T10). The text below is the design as approved; where the code differs, the code
holds.

Companion files: [plan.md](plan.md) (implementation tickets), [decisions.md](decisions.md) (every default taken, and how
to reverse it).

## Why

Every dock screen is core code today. Adding one touches six places by hand: the `Tab` union and `tabsOf` order in
`packages/core/src/dock/state.ts:51,153`, `LABEL` and `isClosable` in `web/src/features/dock/DockTabs.tsx:23,31`, the
`BodyOf` switch in `web/src/features/dock/Dock.tsx:102`, and stubs in four web tests. A screen that needs data also
adds a Rust module, an `ApiDeps` field, a route, a topic in `crates/overlord/src/api/topics.rs`, a `topicKeys` case in
`packages/api/src/shell/changes.ts` and an `openapi.json` regeneration. A contributor's five open PRs (#1202, #1206, #1210,
#1211, #1217) add about +6,900 lines of their own to the core that way (GitHub counts, minus the stacked commits each
carries), 3,300 of them in Rust.

The goal: a feature can live outside the core, and anyone can add a screen to the right dock without a change to
Overlord. A plugin is the unit for that.

## Rules this design is held to

1. **omp first.** omp already installs, lists, upgrades, removes, enables and distributes plugins, and loads their
   skills, MCP servers and extensions into sessions. Overlord delegates all of that and adds only what omp has no
   concept of: web screens, a permission model, and a typed data API over Overlord's own data.
2. **Typed at every boundary.** The manifest, the frame↔host bridge and the data API each have a JSON Schema generated
   from Rust types, and TypeScript types generated from those schemas. No message is parsed from free text. The
   contract carries a version, and a breaking change to it ships only in an Overlord major release.
3. **Forked tools are augmented.** No change to omp or lavish is needed. One optional omp-side improvement is proposed:
   a versioned schema for `omp plugin list --json` (see Packaging).

## Summary of the decisions

| Question | Decision | Main alternative rejected |
|---|---|---|
| What a plugin is | An **omp plugin** in the Agent Plugins 1.0.0 format. Overlord's part of it is one block under `plugin.json#extensions["com.les-sherpas.overlord"]` | A separate Overlord package format with its own installer |
| Install, list, upgrade, remove, enable | `omp plugin …`, driven by Overlord through `Exec`, with `--json` output read into typed structs | Overlord's own store and downloader |
| Distribution | omp marketplaces, which are git repositories. First-party plugins live in their own repository, Les-Sherpas/overlord-plugins, itself the marketplace `overlord` | npm (omp rejects npm marketplace sources), raw tarball URLs |
| How a screen runs | A **sandboxed iframe** with an opaque origin, served by overlordd from the plugin's `web/` folder behind a capability URL. It talks to the host only over a typed `postMessage` bridge | Same-origin ES modules sharing React (no isolation; the frame could read the cookie and the CSRF token) |
| Core panels | Brief, Files, Artifacts, Notifications, Terminal and the item tabs **stay core**, by the owner's call (2026-12-11). Plugins add screens next to them and never replace them | Migrating the four panels into built-in plugins (rejected: they are real Overlord features) |
| Data | A versioned, permissioned HTTP surface `/api/plugin/v1/*` in the same OpenAPI document. The host calls it on the frame's behalf after checking the grant, and the server checks the grant again | Exposing the whole internal `/api` to plugins; giving frames their own tokens |
| Plugin backends | **None in contract v1.** Host capabilities cover the five PRs: GitHub reads done by the host, declared file reads, per-plugin storage, and computation in the frame | A sidecar process per plugin; MCP servers called by overlordd |
| Live updates | The host relays `/api/stream` topic changes and per-session events, limited to what the plugin's grants cover | Plugins opening their own SSE (impossible with `connect-src 'none'`) |
| Network | **None by default** (`connect-src 'none'`). Each origin is a declared permission the user sees | Ambient network |
| Versioning | `contract: {major, minor}` in the manifest. The host serves major 1; a minor only adds things. Major 2 means an Overlord major release, and v1 is kept for one more major | Semver ranges on the Overlord version |
| Scope | Installs and grants are global (omp user scope). Visibility, settings and dock order are per workspace | Per-workspace installs (omp's npm/git plugins have no project scope) |

## 1. Packaging and lifecycle: an Overlord plugin is an omp plugin

### Evidence

- omp loads Agent Plugins 1.0.0 packages from its plugin registries (marketplace installs and `--plugin-dir`):
  `packages/coding-agent/src/discovery/agent-plugins.ts:13-15,57`.
- The format's `plugin.json` has a fixed set of top-level fields. omp warns about an unknown one and rejects a bad
  `$schema` or name. Its `extensions` field is "client-owned data keyed by reverse-domain namespace", and omp must
  ignore namespaces it does not implement, without validating them: `discovery/agent-plugin-format.ts:27-38,55-64,
  185-188,224-232`. An Overlord block there is therefore legal and invisible to omp, and omp needs no change.
- `omp plugin install|uninstall|list|enable|disable|upgrade|marketplace|discover` already exist, with `--json`
  (`src/commands/plugin.ts:14-61`). `list --json` prints `{npm: InstalledPlugin[], marketplace: InstalledPluginEntry[]}`
  with each plugin's `path` or `installPath` (`src/cli/plugin-cli.ts:670-677`; `extensibility/plugins/types.ts:102-119`;
  `marketplace/types.ts:173-185`).
- Marketplace plugin sources are `./relpath`, `github`, `url` and `git-subdir`; npm sources are rejected at install
  (`docs/marketplace.md:221`).
- `--plugin-dir <path>` loads a plugin from a local directory (`src/cli/help-extra.ts:107`).
- omp's plugin registry is **under omp's per-user root, not the agent dir**:
  - `getPluginsDir()` is `dirs.rootSubdir("plugins", "data")` (`packages/utils/src/dirs.ts:803-807`), so `~/.omp/plugins`
    or `$XDG_DATA_HOME/omp/plugins`.
  - The marketplace registry is `<pluginsDir>/installed_plugins.json` (`marketplace/registry.ts:33`).
  - Overlord's omp moves only its agent dir (`PI_CODING_AGENT_DIR`) and daemon dir, and shares that root with every omp
    of the user (`crates/overlord/src/omp.rs:1-9`).
  - So a plugin is installed once for both Overlord and the user's own terminal omp. Turning one off in Overlord turns
    it off there too. That is the intended delegation, and Settings → Plugins says so beside the On/Off switch.
- Overlord already runs `omp skill list --json` through `Exec` (`crates/overlord/src/skill_sources.rs:132,169`). It
  reads that output as an untyped `serde_json::Value`. Plugins do better: their listing is read into a typed struct.
- omp has **no** web UI surface a host could render. In RPC mode, extension widgets are string arrays only
  (`docs/extensions.md:1264-1282`; `modes/rpc/rpc-types.ts:837-922`). omp also has **no** permission or consent model:
  "Plugin code executes in-process… no sandboxing… trusted code once installed"
  (`docs/plugin-manager-installer-plumbing.md:243-245`). Those are the two layers Overlord adds.

### The package

```
chantiers/
  plugin.json          # Agent Plugins 1.0.0 manifest, carrying the Overlord block
  web/                 # the screens: static files only (index.html, JS, CSS, images)
  skills/ mcp.json …   # optional: anything omp already loads for sessions
```

A plugin can therefore ship a dock screen **and** the skill or MCP server its agents use, all in one install. omp loads
the latter and Overlord the former.

### Identity

A plugin's id is omp's id: `<name>@<marketplace>`, or `<name>@dev` for a `--plugin-dir` root. Overlord never mints a
second id.

### Lifecycle, delegated

| Action | Who does it | How |
|---|---|---|
| Add a source | omp | `omp plugin marketplace add <owner/repo | git URL | path>` |
| Browse | omp | `omp plugin discover --json` |
| Install | omp | `omp plugin install <name>@<marketplace>` (user scope) |
| List | omp, read by Overlord | `omp plugin list --json`, read into a typed serde struct (below); then Overlord reads each root's `plugin.json` |
| Enable or disable | omp | `omp plugin enable/disable`. One switch turns the plugin's screens, skills and MCP servers on or off together |
| Upgrade | omp | `omp plugin upgrade <id>` |
| Remove | omp | `omp plugin uninstall <id>`. Overlord then drops its grants, settings and storage for that id |
| Show in this workspace | Overlord | per-workspace setting `plugins.hidden` (a list of ids) |
| Permissions | Overlord | consent and grants (section 5) |

Adding a source is on **Settings → Marketplaces**, the rest on **Settings → Plugins** (section 7). Each one runs the omp
command through `Exec`, so unit tests use a scripted `Exec`.

**Proposed to omp (optional, small, additive):** `omp plugin list --json` gains a `schemaVersion` field and a
documented schema. Until then Overlord reads the current shape into `OmpPluginList { npm: Vec<OmpNpmPlugin>,
marketplace: Vec<OmpMarketplacePlugin> }`. The fields it uses (`name`, `version`, `path`/`installPath`, `enabled`) are
required, and unknown fields are tolerated so that additions on omp's side do not break it. A missing or retyped field
is a typed `PluginListError::Shape { field, expected }`, never a silent misread.

## 2. The manifest

The Overlord block lives at `plugin.json#extensions["com.les-sherpas.overlord"]`. It is validated against
`contract/plugin/v1/manifest.schema.json`, which is generated from the Rust type `PluginManifestV1` with `schemars`
(`additionalProperties: false` throughout). A drift test fails the gate when the committed schema differs from the
generated one.

```json
{
  "$schema": "https://agent-plugins.org/schemas/1.0.0/plugin.schema.json",
  "name": "chantiers",
  "version": "1.0.0",
  "description": "Board epics by criticality, with their progress.",
  "repository": "https://github.com/Les-Sherpas/overlord",
  "extensions": {
    "com.les-sherpas.overlord": {
      "contract": { "major": 1, "minor": 0 },
      "screens": [
        {
          "id": "board",
          "title": "Chantiers",
          "icon": "kanban",
          "entry": "web/index.html",
          "placement": "resident",
          "order": 10,
          "fill": false
        }
      ],
      "permissions": [
        { "kind": "github.read", "owners": "any" },
        { "kind": "network", "origins": ["https://avatars.githubusercontent.com"] },
        { "kind": "links", "origins": ["https://github.com"] }
      ],
      "settings": [
        { "key": "board", "type": "text", "title": "Board", "default": "", "pattern": "^$|^[^/]+/[0-9]+$" },
        { "key": "hidden", "type": "text", "title": "Hidden titles", "default": "" }
      ]
    }
  }
}
```

| Field | Type | Rule |
|---|---|---|
| `contract` | `{major: u32, minor: u32}` | The host loads the plugin only when it serves `major` and its own minor is ≥ `minor` |
| `screens[].id` | `[a-z][a-z0-9-]{0,31}` | Unique within the plugin. The tab key is `screen:<plugin id>/<screen id>` |
| `screens[].title` | string, 1–24 characters | The tab label |
| `screens[].icon` | enum | A name from a fixed list of lucide icons shipped in the contract (`IconName`). An unknown name fails validation. No SVG from the plugin: an icon renders in the host's strip, outside the sandbox |
| `screens[].entry` | relative path | Must resolve inside `web/` |
| `screens[].placement` | `"resident" \| "launcher"` | `resident`: always in the strip, cannot be closed. `launcher`: opened from the strip's **+** menu, closable |
| `screens[].order` | i32 | The default position among plugin screens, after the core tabs; ties sort by title. The user's own order overrides it |
| `screens[].fill` | bool | May take Full screen (core Files and Artifacts do today: `canFill`, `state.ts:148`) |
| `permissions[]` | tagged union on `kind` | Section 5 |
| `settings[]` | tagged union on `type`: `text` (`pattern?`, `max?`, `suggest?`), `number` (`min`, `max`, `step`), `switch`, `choice` (`options`) | No `secret` type in v1: a plugin never holds a secret. `suggest: "github-projects"` (contract 1.9, needs a `github.read`) makes Settings draw the text field as a combobox of the open GitHub projects (V2) the user's `gh` accounts read, as `owner/number`, among the owners `github.read` covers: typing narrows them to the closest matches by title, owner and number, picking one saves its `owner/number`, and a value typed by hand still saves when it fits `pattern`. overlordd lists them at `GET /api/plugins/{id}/settings/{key}/suggestions`, with a note for each account it could not read |

Chantiers' `board` with `suggest: "github-projects"` (synthetic data): closed, with the picked project's title under
it; open; narrowed by typing.

![The Board field closed](board-picker-closed.webp) ![The Board field open](board-picker-open.png)
![The Board field narrowed to one project](board-picker-narrowed.png)

A plugin whose block fails validation is listed on Settings → Plugins with the validation errors (JSON pointer plus
expected value), and its screens are not loaded. omp keeps loading its skills; that is omp's business.

## 3. Isolation: how a screen runs

### What exists, and what it shows

Lavish artifacts already run untrusted HTML safely:

- They use an iframe with `sandbox="allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox
  allow-downloads"` and no `allow-same-origin`, which gives an opaque origin, and `referrerPolicy="no-referrer"`
  (`web/src/features/artifacts/ArtifactFrameView.tsx:26-27,213`).
- They are served at `/lavish/v/{cap}/…` outside `/api`. The capability is 32 random bytes, per web session, kept in
  memory with a 12 h TTL (`crates/overlord/src/lavish/proxy.rs`, `lavish/capability.rs`).
- The response carries a `sandbox` CSP, `frame-ancestors 'self'`, `no-referrer`, `no-store` and `nosniff`
  (`lavish/adapter.rs:19,439-461`).
- The bridge is a zod-checked discriminated union. A message counts only if `event.source` is the frame and its load
  token matches (`packages/core/src/artifacts/lavishProtocol.ts`, `kit/messages.ts`, `kit/bridgeCore.ts`).
- The app shell's CSP has no `frame-src`, so frames fall back to `default-src 'self'` and must be same-origin routes
  (`crates/overlord/src/api/static_files.rs:78-90`).

### Reuse

Plugin screens take the same model, generalised:

- **Route:** `GET /plugins/v/{cap}/{*path}` on the root router, outside `/api`. The capability is minted by
  `POST /api/plugins/{id}/frame` for (web session, plugin id, plugin version), with the same store, TTL and cap as
  lavish capabilities. The route serves static files only, from the plugin's `web/` folder, with path containment
  (a symlink or `..` that leaves `web/` gets 404) and a fixed MIME map.
- **Frame element:** `<iframe sandbox="allow-scripts allow-forms" referrerpolicy="no-referrer">`. Unlike artifacts,
  plugin frames get no `allow-popups`, `allow-popups-to-escape-sandbox` or `allow-downloads`. Without popups,
  `window.open` and `target=_blank` do nothing, so every link leaves through the host's `openUrl` action, which checks
  it (section 4). The SDK turns a click on an `<a href>` into `openUrl`.
- **Response headers:** `Content-Security-Policy: sandbox allow-scripts allow-forms; default-src 'none'; script-src
  'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: <network origins>; font-src 'self'; connect-src
  'none' <network origins>; form-action 'none'; base-uri 'none'; frame-ancestors 'self'`, `Referrer-Policy:
  no-referrer`, `X-Content-Type-Options: nosniff`, `Access-Control-Allow-Origin: *` (the opaque origin fetches module
  scripts and fonts in CORS mode; the capability in the path is what gates the files).
  - `script-src 'self'` matches the response URL's origin even inside the opaque sandbox. Lavish frames already load
    the same-origin `_overlord/bridge.js` this way.
  - `Cache-Control` is `no-store` for dev roots and `private, max-age=31536000, immutable` otherwise (the capability
    changes with the version).
- **Injected kit:** the server injects `<link href="_overlord/plugin.css">` (fonts and the base reset) and
  `<script src="_overlord/plugin-bridge.js">` into the entry HTML, as `adapter::rewrite_index` does for lavish. The
  bridge script is `plugin-sdk`'s runtime build, served from `web_dist/plugin-kit/`.
- **Frame component:** `ArtifactFrameView`'s two-frame reload, ready timeout (`READY_MS`), load-token check and shortcut
  re-dispatch (Escape, ⌥⌘B) move into a shared `SandboxFrame` component that both artifacts and plugin screens use.
  - Its `sandbox` list is a prop, so artifacts keep theirs.
  - Artifacts keep their own protocol on top.
  - The host posts to the frame with `targetOrigin "*"`, because an opaque origin cannot be named
    (`bridgeCore.ts:173,182` does the same). Nothing secret is ever posted.
  - Inbound trust rests on `event.source` being that frame's window plus the load token.

### What a sandboxed screen can and cannot do

| Can | Cannot |
|---|---|
| Draw anything inside its tab body, at any width ≥ 320 px, in a column or a sheet | Draw outside its tab: no aside, drawer or overlay (the side-panel guard, `sidePanelGuard.test.ts`, holds by construction) |
| Call the host's typed methods its grants allow (section 4) | Read the cookie, the CSRF token, the api-token, `localStorage` of the app, or the app's DOM |
| Receive theme tokens, topic changes and session events it is granted | Call `/api` or any URL itself: `connect-src 'none'` unless a `network` origin was granted |
| Open links to its declared `links` origins in a new browser tab (through `openUrl`), and ask the host to open an artifact, a session or a file | Navigate the top window or open a window itself (no `allow-top-navigation`, no `allow-popups`) |
| Store up to 1 MiB of JSON per workspace | Run when its tab is not mounted: there is no background execution in v1 |
| Set its tab's badge and the tab's sub-title | Read another plugin's storage, settings or grants |

## 4. Data access: the plugin API

### Shape

There are two typed channels, both versioned with the contract:

1. **`/api/plugin/v1/*`:** a stable HTTP surface in the existing OpenAPI document under the tag `plugin-v1`, with DTOs
   of its own. Internal types such as `PanelRead` and the snapshot stay free to change. These DTOs are a contract, and
   a breaking change to them means contract major 2. Each operation carries `x-overlord-permission: <kind>`. CI
   already fails on a breaking OpenAPI diff (`oasdiff breaking … --fail-on ERR`,
   `.woodpecker/scripts/linux-oasdiff-breaking.sh`), apart from entries listed in `.github/oasdiff-err-ignore.txt`.
   T2 adds one rule to that script: an ignore entry naming `/api/plugin/v1/` fails the check unless the same change
   adds `contract/plugin/v2/`.
2. **The bridge:** `postMessage` frames whose schema, `contract/plugin/v1/bridge.schema.json`, is generated from Rust
   (`schemars`). Each frame is one of these:

```ts
type ToHost =
  | { v: 1; kind: "call"; id: number; op: OperationName; params: unknown }   // an /api/plugin/v1 operation
  | { v: 1; kind: "action"; id: number; action: HostAction }                 // a UI action, below
  | { v: 1; kind: "subscribe"; topics: PluginTopic[] }
  | { v: 1; kind: "follow"; id: number; session: string; after: string }     // contract 1.2: follow a session live
  | { v: 1; kind: "ready" };
type ToFrame =
  | { v: 1; kind: "init"; host: HostInfo; plugin: PluginContext; theme: ThemeTokens; grants: string[]; permissions: Permission[] }
  | { v: 1; kind: "result"; id: number; ok: true; value: unknown }
  | { v: 1; kind: "result"; id: number; ok: false; error: { code: ErrorCode; message: string } }
  | { v: 1; kind: "changed"; topics: PluginTopic[] }
  | { v: 1; kind: "session-event"; session: string; event: PluginSessionEvent }  // contract 1.2, below
  | { v: 1; kind: "theme"; theme: ThemeTokens };
type ErrorCode = "permission_denied" | "invalid_params" | "not_found" | "unavailable" | "upstream" | "rate_limited"
               | "unsupported";
```

`params` and `value` are typed per `op` by the generated SDK: hey-api generates them from the `plugin-v1` slice of
`openapi.json`, the way `packages/api` is generated today. The host checks `params` with the generated zod schema
before it calls the server, and checks `value` before it posts it back.

### Flow of a call

```
frame ──call{op,params}──▶ host (web app, same origin as overlordd)
                             1. message from this frame? (event.source + load token)
                             2. op's permission in the plugin's grants? else permission_denied
                             3. params match the zod schema? else invalid_params
                             4. fetch /api/plugin/v1/<op> with the user's session, header x-overlord-plugin: <id>
overlordd                    5. gate (cookie + CSRF), then check the grant again for <id>; rate bucket per plugin
host ◀── typed JSON ───────  6. value matches the schema? post result{ok,value}
```

The boundary in v1 is the sandbox plus the bridge host, and nothing else:

- The server's second check (step 5) gives no extra isolation, because the request carries the user's own cookie and a
  header the trusted web app sets, and the user's session can already call all of `/api`.
- What the second check does give is one place that audits per plugin, applies the rate bucket and refuses ops the
  plugin was never granted. It also has the shape a later plugin backend with its own token would need, and with that
  token the check becomes real enforcement.
- The frame never holds a credential.

### Operations in v1 (derived from the five PRs and the reference plugin)

| Permission `kind` | Operations | Topics it opens | Needed by |
|---|---|---|---|
| `workspace.read` (implicit, no consent) | `workspace.get` (name, key, main session name) | none | all |
| `sessions.read` | `sessions.list` (name, role, status, ticket) | `sessions`, `status:*` | Journal, Actions |
| `transcript.read` `{sessions: "main" \| "any"}` | `sessions.transcript`, plus the `session-event` relay | per-session events | Journal |
| `tickets.read` | `tickets.list`, `tickets.get` | `snapshot` | none of the five; the reference plugin |
| `pins.read` | `pins.list`: deprecated, always `[]` (the Brief has no pins; removed in contract 2) | none | none |
| `pins.write` | `pins.done`, `pins.undone`: deprecated, always 404 (removed in contract 2) | none | none |
| `asks.read` | `asks.list` (questions sessions wait on) | `snapshot` | Actions |
| `todos.read` | `todos.list` (`band`, `source[]`, `sort`, `limit`) | `todos` | Messages |
| `artifacts.read` | `artifacts.list`, with `waiting_on_user: bool` and `waiting_since_ts` computed by the core from Overlord's lavish state (contract 1.4) | `artifacts` (new workspace topic; it also moves with Overlord's lavish state file) | Decisions, Actions |
| `github.read` `{owners: string[] \| "any"}` | `github.graphql` (a query document and its variables). `owners` chooses which `github.accounts` account the host uses (the account configured for that owner), and `"any"` lets it use each account; searches with `@me` run once per account | none | Chantiers, Actions |
| `files.read` `{paths: string[]}` | `files.read {path}` → `{path, text, bytes, modified_ts}` (contract 1.4): absolute or `~/` paths, either spelling of a declared file; globs are allowed in the declaration only. An undeclared path is refused with `permission_denied` by the host and by the server, a missing file is `not_found`, a file over 5 MiB `unavailable` | `plugin-files:<id>` (mtime fingerprint) | Actions (`a-toi.md`), Decisions (`~/.lavish-axi/state.json`) |
| `network` `{origins: string[]}` | none: it adds the origins to the frame's `img-src` and `connect-src` | none | Chantiers (avatars) |
| `links` `{origins: string[]}` | the `openUrl` action, to these origins only: https ones, or the host's own loopback over http with a port (`http://localhost:4387`, contract 1.4) | none | Chantiers, Actions (`https://github.com`), Decisions (`http://localhost:4387`, the user's lavish-axi) |
| `chat.cite` | the `cite` action | none | none of the five; for a future Brief or Files |
| `ecluse.read` | `ecluse.queues` (contract 1.7): `{configured, error, queues}`, each queue écluse's token sees with its health, its `mode` (`stack`, `batch`, or `unknown` for a mode this overlordd does not know), its `batch_size` and, in batch mode, its `batch` (`passed`, `building`, `carries`, `suspects`, `queued`, as pull request numbers; null in stack mode), its entries in order (each with its queue checks on its candidate; `state` in contract 1.0's five values, a batch-mode `batched` or `red` entry reading `building`, and `ecluse_state` in écluse's own words, `unknown` for a state this overlordd does not know; `mode` and `ecluse_state` are `x-extensible-enum`: a screen shows a value it does not know as is) and its last landings and ejections. overlordd reads écluse at `merge.ecluse-url` with the host's `ecluse-token`, which never reaches the frame; écluse unreachable is `error`, not a failure | none: the screen polls | écluse (in Les-Sherpas/overlord-plugins) |
| `storage` (implicit, no consent) | `storage.get`, `storage.set`, `storage.delete`, `storage.list` (≤ 1 MiB per plugin per workspace) | `plugin:<id>` | Chantiers (cache), Actions (snooze) |
| `settings` (implicit, read only) | `settings.get` | `plugin:<id>` | Chantiers |
| `net.fetch` (implicit, contract 1.10) | `net.fetch {url, method?, headers?, body?, secret?}` → `{status, headers, body}`: one HTTPS request to any public host through overlordd's egress proxy (`overlordPlugin.fetch(url, init)`), logged per plugin, 60 calls a minute, answers up to 2 MiB. A secret is named by reference (`op://…`, `bw://…`, `secret:perso/NAME`) with its `header` or `query` placement and injected by overlordd; the first use of a secret for a host asks the user once on an approval card | `plugin:<id>` | none yet |

`github.graphql`'s result shape is not fixed by the contract: `value` is `unknown` JSON, which the frame checks with its
own schema (decisions D10). The host fixes everything it controls:

- **Read only.** The host parses the document with a GraphQL parser (the `graphql-parser` crate). It refuses with
  `invalid_params` any document that holds a `mutation` or a `subscription`, or more than one operation.
- **Which token.** The account is chosen as described in the table. The token never reaches the frame.
- **Limits.** A per-plugin rate bucket (60 calls a minute by default), a 10 s timeout and a 5 MiB cap.
- **The account's GraphQL hour is shared.** The same query with the same variables from one plugin answers from its
  last reply for 60 s, without reaching GitHub or counting in the bucket: a screen that reads again on every snapshot
  is cheap. The host notes GitHub's `x-ratelimit-*` headers of every reply; once fewer than 1000 points remain in the
  account's hour, or none, a call is `rate_limited` until GitHub's reset, named in its message, without reaching GitHub:
  the last points are overlord's and the sessions'.
- **Which token (contract 1.11).** The plugin's own token when the user gave it one (Settings → Plugins → GitHub
  token, section 7), else Overlord's GitHub App's read-only installation token on the owner, else the `gh` account
  `github.accounts` names for it. The answer says whose token read: `token` is `{kind: "plugin"}`, `{kind: "app",
  name}` (the App's slug) or `{kind: "account", name}` (null: the active `gh` account).
- **Typed failures.** A missing token scope comes back as `upstream` with the typed `reason: {kind: "missing_scope",
  granted}` of contract 1.3, which keeps that one kind (a new `reason` kind would break every client of contract 1).
  Every GitHub detail goes in the optional `github` beside `code`, `message` and `reason` (contract 1.11), tagged by
  `kind`: `missing_scope {granted, needed, token}` (the token's scopes, GitHub's `X-OAuth-Scopes`; the scopes GitHub's
  error names, each once, empty when its prose names none; and whose token it was, so Chantiers can show its
  `read:project` note without parsing text), `bad_credentials {token}` (GitHub refused the token: revoked or expired),
  `no_token` (no App installation, no signed-in `gh` account, no token of the plugin's), `rate_limit {reset_ts}` (the
  token's quota is spent, or kept for overlord and the sessions, until that epoch second) and `app_permissions {app,
  owner, missing}` (the App is installed on `owner` without the `missing` permissions, as `issues: read`,
  `organization_projects: read`: an owner grants them in the App's settings, or the user gives the plugin a token of its
  own). GitHub repeats one error per field it refused; the message says each thing once.
- **Shape (contract 1.3).** `POST /api/plugin/v1/github/graphql` with `{owner, query, variables?}`: `owner` is the
  GitHub owner whose account reads (the grant's `owners` must cover it; an owner `github.accounts` does not list reads as
  the active `gh` account), and the answer is `{data}`. The bridge's error gains the optional `reason` beside `code`.
- **Honest reach.** `owners` picks the account, but it does not fence the data: that account's token can read
  anything it can read. The consent words say exactly that.

### Host actions (no data returned)

```ts
type HostAction =
  | { a: "openUrl"; url: string }                     // needs links; https (or http on the loopback) to a granted origin only; new tab, noopener
  | { a: "openArtifact"; id: string }                 // needs artifacts.read; opens the Artifacts tab (contract 1.4)
  | { a: "openSettings" }                            // no permission; opens Settings → Plugins at the sending plugin's own settings (contract 1.11)
  | { a: "openSession"; name: string }                // needs sessions.read
  | { a: "openFile"; path: string; line?: number }    // opens the core Files tab; the frame gets nothing back
  | { a: "setBadge"; count: number | null; label: string }  // label: the screen-reader words, e.g. "pages wait on you"
  | { a: "setSubtitle"; text: string | null }
  | { a: "toast"; kind: "info" | "error"; title: string }
  | { a: "cite"; ref: string; title: string; facts: string[] };  // needs chat.cite (contract 1.6); puts `%<plugin>/<screen>#<ref>` in the main session's composer, never sends; the kit's `citeButton(row)` draws the button
```

### Plugin backends: none in v1

Three of the five PRs compute on the server: Chantiers walks GitHub, Actions reads GitHub and a home file, Decisions
joins lavish state. Under v1 that work moves as follows:

- **GitHub reads** go through `github.graphql`, which the host runs. Tree walks, progress and criticality ranking run
  in the frame's JavaScript.
- **Caching** uses `storage`: the frame keeps `{read_ts, data}` and refreshes on a timer while it is mounted.
- **Home files** come through `files.read` on declared paths.
- **Lavish state:** "waiting on the user" becomes a core field on `artifacts.list`, because the core already owns
  lavish integration.

Rejected for v1:

- **A sidecar process per plugin** (stdio JSON-RPC): a new process manager, a new trust boundary (native code running
  as the user), and nothing the five need.
- **The plugin's MCP server called by overlordd:** omp owns MCP connections and logins, so overlordd would need its own
  MCP client, which is a second code path. omp would also load the server into every session.

Both stay possible as contract minors later, because the server already checks grants per plugin id (decisions D9).

## 5. Security

**Permission tiers**, shown before enabling:

| Tier | Kinds | Words shown |
|---|---|---|
| Workspace, read | `sessions.read`, `tickets.read`, `pins.read`, `asks.read`, `todos.read`, `artifacts.read`, `ecluse.read` | "Read your sessions, tickets, Brief and messages in this workspace" (one line per kind) |
| Conversations | `transcript.read` | "Read what the main session (or any session) says and does, live" |
| Act | `pins.write`, `chat.cite` | "Mark Brief items done", "Put citations in your message box" |
| Outside Overlord | `github.read`, `files.read`, `network`, `links` | "Read anything GitHub account `<account>` can read" (one line per account the owners select), "Read these files on this Mac: `<paths>`", "Send requests to and load content from `<origins>`: data this plugin reads can be sent there", "Open pages on `<origins>`: data this plugin reads can be put in the address" |

**Consent:** a modal dialog appears when a plugin is enabled, either a new install or an upgrade whose grant key
changed. It holds:

- the name, the version, and the marketplace with its repository and commit;
- the screens;
- every permission in the words above, with its exact accounts, paths and origins;
- **what it gives your sessions:** the names of its skills, the name and command of each MCP server, and its omp
  extension files, all taken from the package. These run in omp, unsandboxed (see "Out of scope" below).

The modal is a confirmation dialog, not a side panel, so it is allowed under the dock rule.

**Allow** stores a grant keyed by `(plugin id, sha256 of the canonical permission set plus the sorted list of those omp
components)`. An upgrade that changes either part leaves the plugin loaded, but its screens show "Needs your review"
until it is allowed again. An upgrade that changes only frame code needs no new consent, because the sandbox holds new
code to the same grants. That review gates only the screens: omp loads an upgrade's skills, MCP servers and extensions
as soon as omp installs it, and Overlord does not gate omp.

**Never exposed to a plugin:** cookies, the CSRF token, the api-token, user or session tokens, GitHub tokens (the host
makes the call), settings of type `secret`, other plugins' data, and the app's DOM or storage.

**No ambient network:** `connect-src 'none'` and `img-src` limited to `'self'`, `data:` and `blob:`, unless `network`
origins were granted. A plugin reaches an HTTPS API through `net.fetch` instead, which needs no `network` permission: overlordd makes the request and injects any secret server-side. `network` remains for loading content (images) and direct connect-src. Only https origins can be declared for `network`; a `links` origin may also be the host's own
loopback over http with a port (`http://localhost:<port>`, `http://127.0.0.1:<port>`), where a tool of the user's serves
its pages. A frame cannot open a window itself (no `allow-popups`). Links go through `openUrl`, which accepts only URLs
on granted `links` origins and opens them with `noopener`.
The consent words warn that both `network` and `links` origins are channels data can leave through.

**Kill switch:** the global setting `plugins.enabled` (default on). Off, no plugin screen loads; omp plugins stay as
omp left them.

**Audit:** each `/api/plugin/v1` call is traced with the plugin id, the op and the outcome.

**Out of scope, said plainly:** a plugin's skills, MCP servers and omp extensions run inside omp sessions with omp's
trust model: in-process and unsandboxed. The consent dialog lists them by name (above), so the user is not misled about
the sandbox's reach.

## 6. Dock integration

### Registry

`packages/core/src/dock/state.ts` gains a screen tab, `ScreenTab = `screen:${string}``, next to the core, item and
terminal tabs, and a pure `ScreenRegistry` that is built from `GET /api/plugins`. A screen entry is
`{key, pluginId, screenId, title, icon, placement, order, fill}`.

- **Order:** `tabsOf` keeps the core resident tabs first, in their current order. After them come resident plugin
  screens, sorted by the user's order for this workspace, then by `order`, then by title. Then launcher screens in open
  order, then items, then terminals. Items and terminals keep their rules.
- **Persistence:** the dock's stored state moves to `v: 2` in T1, the first ticket that persists a screen tab. It adds
  `screens: {open: string[], order: string[]}`, and a `v: 1` state is read as `v: 2` with empty `screens`.
  - Core tab literals (`brief`, `files`, `artifacts`, `notifications`, terminal, items) and their stored state are
    unchanged.
  - A stored key whose plugin is gone is dropped.
  - An `active` key that is gone falls back to the first resident screen, as a missing tab already falls back to
    `brief` today (`state.ts:166,389`).
- **Strip:** the label is `title`, the icon comes from `IconName`, and the badge is the last `setBadge` (kept in memory
  across an unmount, with the screen-reader sentence built from `label`). Resident screens have no ×. A **+** button at
  the end of the strip lists launcher screens.
- **Body:** `BodyOf` renders core tabs as today and plugin screens through `PluginFrame` (a `SandboxFrame` plus the
  bridge host). The plugin path adds one branch for `screen:` keys and renames no core tab.

### Host-drawn states

The frame draws its own empty state. The host draws only:

- **Loading:** the existing skeleton while the frame's `ready` has not come.
- **Failed:** the frame gave no `ready` within 8 s, its document 404'd, or the bridge saw a malformed frame. The tab
  shows "<title> didn't start", with **Reload** and **Details** (the typed error).
- **Needs your review:** the permission set changed.
- **Unsupported contract:** "Needs a newer Overlord (contract 1.3)".

### Live updates

The host already holds one `/api/stream` subscription per workspace (`packages/api/src/shell/changes.ts`). A frame
sends `subscribe` with topics, and the host keeps only the topics its grants open (table in section 4), then forwards
matching `changed` frames. Topics are signals only; the frame re-reads through `call`. For `transcript.read`, the host
opens the per-session event stream (`/api/sessions/{id}/events`) after the cursor of the screen's `sessions.transcript`
read (`follow {session, after}`, refused unless a `transcript.read` covers the session) and relays the conversation
as `session-event` frames (contract 1.2). A frame is one of `entry` (a `TranscriptEntryV1`: `at`, `role`, `text`, `tool`,
`error`, `from`), `live` (whether the stream is joined) or `reset` (the follow ended: read again and follow from the new
cursor). The host folds the stream's frames with the chat's own fold, so a message the agent is still writing is
posted once it ends and never twice.

The topic set is a closed enum in the contract (`PluginTopic`), not free strings. New core topics:

- `artifacts`: the workspace's artifact list and their waiting states. It is distinct from the existing per-artifact
  `artifact:<id>` topic (`topics.rs:41-44`), which only fires for a framed, open artifact's own content.
- `plugin:<id>`: the plugin's storage or settings changed.
- `plugin-files:<id>`: the mtime and size fingerprint of its declared files.

### Theming

The colour theme lives in the parent as 52 CSS variables on `<html>` (`web/src/features/theme/colourTheme.ts`,
`packages/core/src/theme/themeTokens.ts`). An opaque frame cannot read them, and today artifacts get only a light/dark
flag (`docs/colour-themes.md`). Plugins get the real tokens: `init` and `theme` frames carry `ThemeTokens` (the 52
resolved values for the current scheme, the scheme, and the font stacks). The SDK writes them as the same
`--<token>` variables in the frame, so a plugin styled with `var(--primary)` follows any imported theme and every
scheme switch.

**Live switches.** The dock (`PluginFrame`) posts the shown frame a `theme` frame each time `<html>` changes what it
draws (its class: the scheme; its inline style: a colour theme; its data attributes: the Reading settings), read off a
`MutationObserver`, never off React state: next-themes switches the class in its provider's effect, after the frame's
own, so a React dependency on the scheme would read the colours of the theme being left. The kit writes the tokens,
`data-overlord-scheme` and `color-scheme` (the browser's own controls and scrollbars) on the frame's root, then calls
`onTheme` listeners. `PluginFrame.test.tsx` fails when a frame misses a live switch; `overlord plugin screenshot
--live` renders one.

**The design system is strict (contract 1.8).** `_overlord/plugin.css` also carries the kit, `web/src/kit/kit.css`
(classes `ov-*`, values from tokens only), and the tokens beyond colour: `--font-sans`, `--font-mono`, the text scale
`--text-2xs` ... `--text-9xl` with `--text-<step>--line-height`, `--spacing` (0.25rem; a length is
`calc(var(--spacing) * N)`), `--radius` and `--radius-sm|md|lg|xl|2xl|3xl|4xl`, `--motion-fast|duration|slow`,
`--ease-out`, `--ease-move`. The frame's root font size is the browser's 16px and the page face is `--font-mono`, as in
the app. The theme's `text_scale` is the user's interface text size: the kit sets it as `--ui-text-scale`, which
`--type-scale` (and so every `--text-<step>`) reads. A plugin screen draws with the kit's classes (`ov-card-body`,
`ov-section`, `ov-heading`, `ov-label`, `ov-stat`, `ov-bar`, `ov-legend`, `ov-list`, `ov-row`, `ov-badge`, `ov-tag`,
`ov-link`, `ov-media`, `overlord-cite`) and never restates a value:

```html
<main class="ov-card-body">
  <section class="ov-section">
    <h2 class="ov-label">Pull requests <span class="ov-label-count">12</span></h2>
    <p class="ov-stat"><span class="ov-stat-count">7</span> open, <span class="ov-stat-value">3</span> waiting</p>
    <div class="ov-bar">
      <span class="ov-bar-part" data-tone="ok" style="flex-grow: 7"></span>
      <span class="ov-bar-part" data-tone="warn" style="flex-grow: 3"></span>
    </div>
    <div class="ov-legend">
      <span class="ov-legend-item"><span class="ov-swatch" data-tone="ok"></span><span class="ov-legend-count">7</span> merged</span>
      <span class="ov-legend-item"><span class="ov-swatch" data-tone="warn"></span><span class="ov-legend-count">3</span> waiting</span>
    </div>
  </section>
  <ul class="ov-list">
    <li class="ov-row">
      <span class="ov-badge ov-tag" data-tone="ok">running</span>
      <span class="ov-row-title">Fix the login redirect</span>
      <span class="ov-row-meta">2h</span>
    </li>
  </ul>
  <a class="ov-link" href="#">Open the board</a>
  <p class="ov-stat">Nothing queued.</p>
</main>
```

`overlord plugin lint` flags a departure as a warning (advice that never fails the lint: design system first, deviate
where nothing fits), in `.css` files, `<style>` blocks and `style=""` attributes (and, for `raw-colour`, a literal a
script writes into a style: `.style.color = "#fff"`, `.style.setProperty(...)`, `.style.cssText`), naming the token to use: `raw-colour` (hex, `rgb()`, `hsl()`, `oklch()`, `color()`..., a CSS named colour; `transparent`,
`currentcolor` and `color-mix(in oklab, var(--x) 50%, transparent)` are fine), `font-family` (only `var(--font-mono)`,
`var(--font-sans)` or `inherit`), `font-size` (only `var(--text-<step>)` or `inherit`), `raw-length` (any px, rem, em...
length: spacing is `calc(var(--spacing) * N)`, a radius `var(--radius-<step>)`; `0`, and `1px` or `2px` in a border,
outline or column rule, are allowed) and `custom-property` (a plugin declares no `--*` property). A missing viewport
meta or `lang` stays a warning.

### Layout constraints

- The body is the tab's full height and the dock's width: at least 320 px (`MIN_WIDTH_PX`), 384 px by default.
- Below 960 px (`DOCK_FITS_PX`) or on a phone, the screen is inside a sheet at full width.
- Full screen only when `fill: true`.
- The frame scrolls itself, and the host never sizes it to its content.
- Escape and ⌥⌘B are re-dispatched by the kit, as for artifacts.

## 7. Settings → Plugins and Settings → Marketplaces

Two sections of the "MCP, skills & plugins" tab, `Section::Plugins` and `Section::Marketplaces` in
`crates/overlord/src/config/row.rs`. Neither holds a row: the page draws them from `/api/plugins` and
`/api/plugins/marketplaces` (`web/src/features/settings/PluginsPane.tsx` and `MarketplacesPane.tsx`, their rules in
`packages/core/src/settings/plugins.ts` and `marketplaces.ts`).

### Settings → Plugins

- **List:** every plugin omp's marketplaces offer, then each installed plugin with an Overlord block no marketplace
  lists (a dev folder, an npm package, or one whose marketplace omp no longer knows), filtered by words and by source.
  Each row shows its name, version, source, state (`on`, `off`, `invalid manifest`, `unsupported contract`,
  `needs review`), screens and permission summary.
- **Row actions:** one On/Off switch (on installs a plugin omp lacks, `omp plugin install`, or turns on one it keeps
  off; off is `omp plugin disable`, which keeps it installed with its consent and settings), Show here, Review
  permissions, Upgrade (an installed plugin omp manages, but an npm package), Remove (confirmed).
- **Marketplaces:** none listed here. Above the list, "From N marketplaces · Manage marketplaces" links to Settings →
  Marketplaces; Settings → Skills carries the same link.
- **Show here and the kill switch:** `plugins.hidden` (the ids hidden in a workspace) and `plugins.enabled` are workspace
  settings. A hidden plugin or an off switch removes the tabs, and a frame or a `/api/plugin/v1` call for the workspace is
  refused.
- **Plugin settings:** each plugin's `settings[]`, drawn with the existing controls (text, number, switch, choice) and
  stored per workspace in the `settings` table (`store/stored.rs`) under `plugin.<id>.<key>`.
- **GitHub token (contract 1.11):** a plugin whose permissions hold a `github.read` gets a GitHub token row after its
  declared settings. Unset, its reads use Overlord's GitHub App and `gh` accounts; set, its `github.graphql` calls and
  its setting suggestions send it instead. The token is one of Overlord's secrets, sealed in `perso` as
  `PLUGIN_<ID>_<digest of the id>_GITHUB_TOKEN`, one per plugin id (Settings → Security lists, rotates and deletes it); its value never comes back.
  `GET/PUT/DELETE /api/plugins/{id}/github-token` (PUT `{token}`, from the user's web session only) answer `{set,
  secret, hint, login, scopes, classic, missing, problem}`: who it reads as and the scopes GitHub lists, read back from
  GitHub at each look; `classic` false for a fine-grained token, which lists none; `missing` the scopes a board read
  needs that it lacks (`read:project`); `problem` why GitHub could not say who it is. The row shows `Reads as @login`,
  the scopes and the last four characters, a callout when `missing` is not empty with a link that creates a token with
  `repo`, `read:org` and `read:project`, and Set token, Replace and Remove (confirmed); the dialog's field is a password
  field. Each plugin's settings carry the anchor `plugin-settings-<id>` (`openSettings` lands there) and the row
  `plugin-github-token-<id>`.
- **Suggestion problems (contract 1.11):** beside its `notes`, a setting's suggestions answer `problems[]`, one per
  source that could not be read: `{source, token, code, github, message}`. Settings shows each distinct one once
  (`packages/core/src/plugins/githubProblem.ts`): the title names whose token failed (`Can't list projects for
  octocat`), the cause is the `github` failure in words, and the fix is an action: for a `gh` account's missing scope the
  `gh auth refresh -h github.com -s read:project` command to copy (behind `gh auth switch -u <name> &&` for a named
  account), for `app_permissions` the App's installation page, and Use another token, which opens the plugin's GitHub
  token dialog. GitHub's own words stay under Details.
- **Dock order:** drag resident screens to reorder them; the order is stored per workspace.
- **Dev folders:** the `plugins.dev_dirs` setting (section 8).
- **Kill switch:** `plugins.enabled`.

### Settings → Marketplaces

- **List:** each marketplace omp knows, with what it provides: its plugins and how many are installed, the skills omp
  loads from it (a skill whose `source` is the marketplace's name), and the MCP servers its installed plugins bring, by
  name. Servers that only plugins turned off bring are said apart, as off: no session starts them.
- **Row actions:** its token (which secret of Settings → Security git sends when omp clones a private marketplace;
  `plugins/marketplace_token.rs`) and Refresh (`omp plugin marketplace update`, with that token), after which new plugins
  and versions show on Settings → Plugins.
- **Add:** **Add this marketplace** for the one the host-wide setting `plugins.marketplace` names (by default
  Les-Sherpas/overlord-plugins), shown while omp has no marketplace from that source, and **Add marketplace**
  (owner/repo, git URL or local path, with an optional token).

### What omp answers

omp answers the marketplace commands and the marketplace-path `install`, `uninstall` and `upgrade` in its typed
`plugin-marketplace.schema.json` v1; an npm, git or linked plugin keeps omp's older `--json` answers, and `enable` and
`disable` answer `{"enabled": id}` and `{"disabled": id}`. Overlord reads each into a struct that refuses any other
shape (`plugins/manage.rs`). Before any of those commands changes omp's plugins, `omp plugin marketplace list --json`
must answer v1: an omp without it (upstream omp, which prints words there) is refused on both pages, naming the
Les-Sherpas omp that has it (`plugins=` of omp's row in `packaging/pins.lock`).

## 8. Versioning, compatibility, authoring

**Contract versions:**

- The host serves contract major 1, minor N. Minor N+1 adds operations, permissions, actions, topics, optional
  manifest fields and optional DTO fields, never a removal or a rename.
- A plugin declares the minimum minor it uses. The host advertises `HostInfo {overlord_version, contract: {major,
  minor}}` in `init`.
- Contract major 2 is a breaking change and ships only in an Overlord major release (a `feat!` commit with a
  `BREAKING CHANGE:` line). The host keeps serving major 1 for one more Overlord major.

**Contract 1.11** (a GitHub token of the plugin's own):

- `github.graphql`'s answer gains `token`, whose token read (section 4); its failures gain the optional
  `github` (`missing_scope`, `bad_credentials`, `no_token`, `rate_limit`, `app_permissions`), on the HTTP error body and
  on the bridge's error; `reason` stays contract 1.3's `missing_scope {granted}`. The kit's and the SDK's
  `PluginRequestError` gain `github`.
- The kit gains `openSettings()` (the action `{a: "openSettings"}`, open to every screen): Settings → Integrations
  opens, scrolled to the plugin's own settings, where a screen whose read failed sends the user to set its token.
- Settings → Plugins gains the GitHub token row and the typed suggestion problems (section 7).

**Gate checks:**

- The manifest and bridge JSON Schemas are generated from Rust. Their committed copies under `contract/plugin/v1/` are
  held to the generated ones, as `openapi.json` is today by `tests::api_openapi::committed_openapi_is_the_generated_document`
  (`just openapi` blesses it, `justfile:74-75`).
- **Breaking-change check for the two schemas** (added in T2): a bun script, `scripts/contract-breaking.ts`, run in CI
  next to oasdiff, compares `.base/contract/plugin/v1/*.schema.json` with the PR's copies. It walks both schemas and
  fails on a removed property, a newly required property, a removed enum value or `oneOf` variant, a changed `type`, or
  a narrowed bound. The same change can pass only by adding `contract/plugin/v2/`.
- The `plugin-v1` operations are covered by the existing oasdiff check, with the ignore-list rule in section 4.

**SDK (`plugin-sdk/`, top-level like `extension/`):**

- `@overlord/plugin-sdk`: the generated types, plus a promise client
  (`const host = await connect(); await host.call("pins.list", {})`) covering the whole kit of the contract it names
  (`CONTRACT`): `call`, `subscribe`/`onChanged`, `openUrl`, `openArtifact`, `openSettings`, `follow`/`onSessionEvent`, badge, subtitle
  and theme. The kit (`web/src/features/plugins/kit/bridgeCore.ts`) builds `window.overlordPlugin` as the SDK's
  `OverlordPlugin`, so the two cannot drift.
- `@overlord/plugin-sdk/grants`: what a grant allows (each operation's and topic's permission, `files.read` paths,
  `transcript.read` sessions, `links` origins). The host (`PluginFrame`) refuses with these rules.
- `@overlord/plugin-sdk/testing`: `fakeHost({grants, main, ops})`, an in-process host for the plugin author's unit
  tests (jsdom or bun). It answers calls from `ops`, relays the topics and session events the test emits to what the
  screen subscribed to or follows, and refuses ungranted requests with `permission_denied` through the same rules as
  the real host. Its `kit` is the same fake as `window.overlordPlugin`, for a script that reads the kit itself.
- `plugin-sdk/template/`: a minimal plugin (manifest, `web/index.html`, one screen with Vite, one unit test) that is
  copied to start a new plugin.
- `overlord plugin check <dir>`: a verb that validates a plugin folder (`plugin.json` against the published Agent
  Plugins 1.0.0 schema, vendored at `contract/plugin/agent-plugins-1.0.0.plugin.schema.json`, the Overlord block against
  the manifest schema, every `entry` a file inside `web/`) and prints a JSON report whose errors are JSON pointers into
  `plugin.json`; exit 1 unless the plugin is ok. `omp plugin doctor` checks omp's own registry and `omp plugin link`
  needs an npm `package.json`, so neither checks or links an Agent Plugins folder: dev folders go through
  `--plugin-dir` instead.

**Hot reload:**

- `plugins.dev_dirs` is a host-wide list of local plugin roots (`overlordd.json`, else `$OVERLORD_PLUGIN_DEV_DIRS`),
  comma separated, each absolute or under `~/`.
- Overlord passes each one to the omp sessions it starts as `--plugin-dir`, so their skills and MCP servers load too.
  That is delegation.
- Overlord serves their `web/` with `no-store` and publishes a `plugin-dev:<id>` change on any mtime change under `web/`,
  and the frame reloads (the two-frame swap keeps the scroll).
- A dev plugin's id is `<name>@dev`.

**Distribution:**

- An omp marketplace is a git repository with `.omp-plugin/marketplace.json`. `github`, `url` and `git-subdir` sources
  give both "a git URL" and "a marketplace" with one mechanism, pinned by `ref` and `sha`.
- First-party plugins live in their own private repository, Les-Sherpas/overlord-plugins, one folder per plugin at its
  root, listed by its `.omp-plugin/marketplace.json` as `./<name>`. The marketplace keeps the name `overlord`, so ids
  stay `<name>@overlord`. That repository pins an Overlord release (`overlord.version`); its gate fetches that tag's
  `plugin-sdk/` (a types-only `@overlord/plugin-sdk`, mapped by a tsconfig path) and the release's `overlord` binary
  for `overlord plugin check`, so the SDK stays next to the contract it is generated from, versioned with Overlord's
  releases, and nothing is published. Woodpecker gives its token-minting key to no pull request: a pull request runs
  the tests, the catalog and the version bump; the typecheck and `overlord plugin check` run on its main.
- Settings → Marketplaces offers **Add this marketplace** for `plugins.marketplace` (`overlordd.json`, else
  `$OVERLORD_PLUGIN_MARKETPLACE`; by default `Les-Sherpas/overlord-plugins`). An omp that added the marketplace from
  this repository, where it first lived, is moved at overlordd's start: `omp plugin marketplace list --json` names it,
  `marketplace remove` drops it (installed plugins stay) and `marketplace add` adds the setting's source, from which they
  upgrade. A start whose add fails leaves `@overlord` plugins with no `overlord` marketplace, which the next start
  reads as the add still owed and retries.
- This repository keeps two plugins as contract fixtures, `contract/plugin/fixtures/reference` (the sandbox's limits)
  and `contract/plugin/fixtures/probe` (a permission granted and one refused): they exercise the host, not a user's
  need, so they are no marketplace's; load them as dev folders (`plugins.dev_dirs`).

## 9. The five dock PRs as plugins

Each PR was read on its own branch. All five branch-to-PR mappings were checked with `gh pr view`:

| PR | Branch |
|---|---|
| #1202 | `feat/panel-chantiers-pilote-lavish` |
| #1206 | `feat/panel-messages-actions` |
| #1210 | `feat/panel-actions-due` |
| #1211 | `feat/panel-lavish-backlog` |
| #1217 | `feat/panel-pilot-log` |

The PRs are stacked. #1211 carries #1202, #1217 carries #1211, and #1210 carries #1206. The line counts below are each
PR's own commits. Nothing was posted to the PRs. What happens to them is the owner's decision.

| PR | Screen | As a plugin | Permissions | Contract needs beyond v1 foundations | Core code it would not add |
|---|---|---|---|---|---|
| #1202 Chantiers | Resident tab: epics by criticality, with stacked progress | `chantiers`, frame. GraphQL search, sub-issue walk and Status column through `github.graphql`. Progress and criticality ranking in the frame (port of `progress.rs`, `criticality.rs`). A cache of `{read_ts, plan, data}` in `storage`, refreshed every 15 min while mounted. Settings `board` and `hidden` | `github.read {owners: any}` (the board's owner comes from a setting), `network` (avatars), `links` (`https://github.com`) | `github.graphql` with the typed `missing_scope` reason; `storage`; plugin settings | about +1,940 Rust lines, +255 openapi, the `chantiers` topic, 2 stored settings |
| #1206 Messages | A page (`/messages`), not a dock tab | `messages`, frame, a launcher dock screen in v1. `todos.list` with the message sources, and answered/ignored derived in the frame | `todos.read` | none. A rail page needs a later `pages[]` contribution (decisions D12) | about +1,000 web/core lines, the route, the rail entry |
| #1210 Actions | A page (`/actions`): everything waiting on the user | `actions`, frame, a launcher dock screen in v1. `pins.list`, `asks.list`, `artifacts.list` (waiting), `github.graphql` for review-requested and assigned PRs across accounts, `files.read` for `~/.local/share/suivi-projets/a-toi.md`. Snooze kept in `storage` (today it is browser-only). Done through `pins.done`. Opens through `openArtifact`, `openSession` and `openUrl` | `pins.read`, `pins.write`, `asks.read`, `artifacts.read`, `sessions.read`, `github.read {owners: any}`, `files.read {paths: ["~/.local/share/suivi-projets/a-toi.md"]}`, `links` (`https://github.com`) | `pages[]` for the rail (D12) | about +1,000 Rust lines, +242 openapi, the `actions-due` topic |
| #1211 Decisions | Resident tab: Lavish pages waiting on the user | `decisions`, frame. `artifacts.list` with `waiting_on_user`, computed by the core: the join of the artifact store with Overlord's lavish state that `backlog.rs` does moves to the core artifact API, where lavish integration already lives. The user's own `~/.lavish-axi/state.json` through `files.read`. Opens through `openArtifact` or `openUrl` | `artifacts.read`, `files.read {paths: ["~/.lavish-axi/state.json"]}` | the `artifacts` topic and the `waiting_on_user` field (a small core change, once, which any client can use) | the `lavish-backlog` route, its topic and +114 openapi. The `waiting` logic stays core but generic |
| #1217 Journal | Resident tab: the pilot's live activity | `journal`, frame. `sessions.transcript` for the main session, plus the `session-event` relay. Folding in the frame (port of `core/pilot/journal.ts`) | `transcript.read {sessions: "main"}`, `workspace.read` | the session-event relay | about +400 web/core lines |

**Patterns the five confirm:**

- Two need no server code at all (Messages, Journal).
- Two need only GitHub through the host (Chantiers, Actions).
- One needs a small generic core field (Decisions).
- None needs a plugin backend, which is why v1 has none.
- All five are read-mostly. The one write is `pins.done`.

## 10. Core panels stay core

The owner's decision, 2026-12-11: Brief, Files, Artifacts and Notifications are real Overlord features and are **not**
migrated to plugins, built-in or sandboxed. Terminal and the item tabs (todo, ticket via `ItemSlot`) are core too.
These six stay core. The plugin system adds screens next to them and never replaces them.

| Panel | Status |
|---|---|
| **Brief** (`features/brief`) | Core, resident |
| **Files** (`features/files`) | Core |
| **Artifacts** (`features/artifacts`) | Core |
| **Notifications** (`features/notify` Centre and toast layer) | Core |
| **Terminal** | Core. A shell is not a plugin capability |
| **Item tabs** (todo, ticket via `ItemSlot`) | Core mechanism, unchanged |

**What stays in the core:**

- The six panels above, with their `Tab` literals and stored dock state. This design changes none of them.
- The dock shell: frame, strip, resize, sheet, persistence and the screen registry.
- The plugin manager: loader, consent, Settings → Plugins, and the bridge host.
- The `/api/plugin/v1` surface.
- The chat composer and auth.

The contract is sized for third-party screens like the five in section 9. It is not extended to cover what the core
panels do (answering asks, sending to the main session, minting artifact capabilities, reading any path), so those
capabilities are not added to `/api/plugin/v1`.

### Order of the plugin tickets

The hard constraints are the **Depends** lines in [plan.md](plan.md). After the foundations:

1. **Journal**, risk low: read-only, no backend, a new tab. It proves the session-event relay.
2. **Decisions**, risk low: it proves `artifacts.read`, `files.read` and the new `artifacts` topic.
3. **Chantiers**, risk medium: it proves `github.graphql`, `storage` and settings, and is the biggest core deletion.
   Its risk is GitHub rate limits, bounded by the per-plugin bucket.
4. **Messages and Actions**, risk medium: first as launcher dock screens, then rail pages once `pages[]` exists.

## 11. Architecture at a glance

```
                ┌─────────────── omp (unchanged) ───────────────┐
 marketplaces ─▶│ install/list/upgrade/remove/enable, ~/.omp     │──▶ skills, MCP, extensions in sessions
                └──────────────┬────────────────────────────────┘
                   omp plugin list --json (typed)  + <root>/plugin.json#extensions[com.les-sherpas.overlord]
                               ▼
 overlordd:  plugins::Loader ─▶ PluginManifestV1 (schemars) ─▶ GET /api/plugins (registry, grants, states)
             /plugins/v/{cap}/… (static web/, sandbox CSP)      /api/plugin/v1/* (DTOs, grant check, rate bucket)
                               ▼
 web host:   ScreenRegistry ─▶ DockTabs / BodyOf ─▶ PluginFrame = SandboxFrame + BridgeHost (zod, grants)
                               ▲   postMessage (bridge.schema.json)
 plugin:     web/index.html + @overlord/plugin-sdk (connect, call, subscribe, theme)
```

**Layering** follows `AGENTS.md`:

- `packages/api/src/plugins/`: the generated plugin-v1 client, the `/api/plugins` queries and the stream relay.
- `packages/core/src/plugins/`: the bridge protocol state machine, grant checks, the registry and the theme-token
  serialiser. All of it is pure.
- `web/src/features/plugins/`: `PluginFrame`, the Settings pane, the consent dialog.
- `web/src/features/dock/`: the core panels stay here; the registry adds plugin screens next to them.
- `crates/overlord/src/plugins/`: the loader, manifest types, grants, storage, the frame route, the plugin-v1 routes.

## 12. Testing

Unit tests only, per `AGENTS.md`:

- **Rust:** manifest validation (valid, unknown key, bad icon, entry outside `web/`);
  the loader with a scripted `Exec` returning `omp plugin list --json` fixtures (an unexpected shape gives a typed
  error); grant hashing and re-review on upgrade; the frame route through `InProcessServer` (containment, CSP, cap
  expiry); every plugin-v1 op with and without its grant; the GitHub op with a routed fake origin (`http_routes()`);
  storage quota; schema drift.
- **packages/core:** the bridge state machine (spoofed source, bad token, malformed frame, ungranted op, topic
  filtering); the registry order and the v1→v2 migration of stored state.
- **web:** `PluginFrame` states (loading, failed, needs review, unsupported) against `fakeOverlordd`; the strip with
  plugin screens; Settings → Plugins with a scripted API.
- **plugin-sdk:** the client against `fakeHost`. Each first-party plugin unit-tests its own logic (ranking, folding)
  against `fakeHost`.

The browser enforces the sandbox, the CSP and the frame's opaque origin, and a unit test cannot exercise them. The
repository allows only unit tests for now (`AGENTS.md`). T1 therefore proves those properties by hand in a browser on
the reference plugin, and records the result in its notes:

- `fetch` to any origin is refused;
- `document.cookie` is empty;
- `window.open` does nothing;
- `parent.document` throws.

A browser test for this is decisions D22.

## 13. Agent-made plugins

The main session can write, check, screenshot and revise a plugin from the chat, and show it to the user in a card.
Nothing about consent changes: a plugin an agent built waits for the user's review like any other.

**The personal workspace.** `<state dir>/plugins/personal/` is a git repository overlordd seeds at every start
(`crates/overlord/src/plugins/personal.rs`): `git init --shared=group` and a first commit by `Overlord
<overlord@localhost>` when it is none, then the files of `crates/overlord/templates/personal-plugins/` exactly as
shipped, a drifted one rewritten. It never touches another folder nor any commit after the first. A seed that fails
(a parent it cannot write) is logged and overlordd goes on. The template is:

- `AGENTS.md`: the workspace's rules (one folder per plugin, no build step, no network, the check loop, commit each
  revision);
- `.overlord-authoring/`: an omp plugin with no Overlord block carrying the `overlord-plugin` skill. A dot folder, so
  the dock never lists it; overlordd passes it to every omp session it starts as `--plugin-dir`. A file in it the
  template does not ship is removed at the next start, since omp loads it unreviewed.

Each other immediate folder of the workspace holding a `plugin.json` is a dev folder (section 8, Hot reload) with no
setting written: `dev_dirs` returns the configured `plugins.dev_dirs`, then these, sorted, each once. So it is listed as
`<name>@dev`, served `no-store`, and reloads its tab on a save. Overlordd and its sessions run as the same user, so the
workspace needs no owner or mode change (decisions D25).

**The skill.** `overlord-plugin` tells the agent the manifest, the kit, the sandbox's limits, the check loop, the
consent rule and how to show the result. It names the workspace by its absolute path, filled in at seeding.

**The check loop.** `overlord plugin check <dir>` (section 8), `overlord plugin lint <dir>` (the page against the
sandbox and the design system) and `overlord plugin screenshot <dir>` (each screen rendered as the dock draws it, to PNG), also
the tools `plugin_check`, `plugin_lint` and `plugin_screenshot`. Typed, the three verbs run where they are typed and need
no overlordd (a plugin repository's CI has none; `screenshot` needs a Chrome there); the tools run on overlordd
(`Access::LocalOrTool`, `cli/access.rs`).

**Cards.** The `card` tool shows the user a title, an HTML body drawn in a sandboxed frame (`allow-scripts` only, CSP
`default-src 'none'`, no direct network: `overlord.fetch` calls external APIs through overlordd's egress proxy, `crate::egress`) and, from the main session only, 2 or 3 buttons the host draws outside the frame.
The body is drawn on the app's theme: a base sheet of the current scheme's resolved tokens and font stacks, every rule
under `:where()`, comes before the card's HTML, so unstyled HTML looks native and the card's own `<style>` wins; a theme
change is posted to the frame without reloading it, and the frame is as tall as its content (capped, then it scrolls).
The click reaches the main session as a message, `[ask <call>] Card "<title>": the user chose "<label>" (<id>).`. A
worker's cards are display-only: no buttons, no answer (decisions D27).

**Consent.** A personal plugin with permissions, skills or MCP servers says **Needs your review** and its frame is
refused (`409`) until the web user allows its exact `grant_key` (`POST /api/plugins/{id}/allow`, user only: a session's
token cannot). Until then omp's sessions do not get it as `--plugin-dir` either, so an agent's skill or MCP server
never runs unreviewed; a plugin named in `plugins.dev_dirs` is its author's and is passed as before (decisions D26).
