# Lavish viewer (PR 3, `feat/lavish-viewer`) Implementation Plan

> **For the implementing agent:** Execute one task at a time. Tick each checkbox
> (`- [ ]` → `- [x]`) as you finish a step, and stop to ask if any step is unclear —
> never guess.

**Goal:** the user opens an artifact an agent published in the right dock's Artifacts tab, on any page, in Overlord's look, reloading by itself when the file changes, reached from the Brief pin and from the ticket panel.

**Architecture:** The panel is the body of the right dock's Artifacts tab (`docs/specs/2026-12-06-right-dock.md`, "The Artifacts contract"): the dock renders `<ArtifactPanel artifactId={id} project={project} />` and owns the tab strip, fold and close, width, full screen, Escape and the `?artifact=<id>` search param of `/_authed`; the panel draws the dock's `DockRow` (title and state chip, End review) and its sandboxed frame, no head of its own. It frames the artifact through PR 2's `POST /api/artifacts/{id}/frame` and shows it in a sandboxed `<iframe>` served by PR 2's proxy. Every lavish message type the browser knows is named in `web/src/features/artifacts/lavishProtocol.ts`. An Overlord kit (`theme.css`, `bridge.js`, Geist fonts) is built by a Vite plugin into `web/dist/artifact-kit/`, which PR 2's proxy serves under `_overlord/`. Reload rides the existing change stream: a per-artifact topic `artifact:<id>` whose fingerprint is the file's mtime, taken only for artifacts a viewer framed in the last two minutes. The Brief pin and the ticket's "Artifacts" row call the dock's `openArtifact(id)`.

**Tech Stack:** Rust (axum, the change-stream tick in `crates/overlord/src/api/stream.rs`), React 19 + TanStack Query/Router, zod 4, Vite 8 (rolldown), vitest + Testing Library (jsdom), Playwright (the fake stack), Bun (the fake stack's runtime).

**Spec:** `docs/specs/2026-12-06-lavish-native.md` (§2 "Reload" and "Where they are listed", §3's service-worker line, §4 without citing and without its placement, §5 "The injected theme" and "The bridge"); where the panel sits is `docs/specs/2026-12-06-right-dock.md` (spare-cycles/overlord#970: "The dock", "State and URL", "Components" with "The Artifacts contract", "Pull requests"), see Spec correction 11. PR 2's plan (`docs/plans/2026-12-06-lavish-runtime.md`) defines the API this plan consumes.

## Global Constraints

- Depends on PR 2 (`feat/lavish-runtime`) merged: the `artifacts` table (db migration 39, columns exactly spec §2's), `crate::lavish` (declared `pub mod lavish;` in `crates/overlord/src/lib.rs`), `lavish::store::get(&Db, &str, &str) -> Result<Option<Artifact>, Error>` with `Artifact { workspace, id, session, slug: Option<String>, file: PathBuf, title, lavish_key, state: ArtifactState, created_ts, updated_ts, ended_ts: Option<f64> }`, `ApiDeps.lavish: Arc<Lavish>`, and the routes below. Confirmed with PR 2's author on 2026-12-06; if a name differs when PR 2 lands, change it at the use site and say so in the PR description.
- PR 2's routes (tag `artifacts`, `Project` query like every route): `GET /api/artifacts?project=&session=&slug=` → `ArtifactView[]` newest first, `session` and `slug` optional filters; `POST /api/artifacts/{id}/frame?project=` body `{scheme: "light" | "dark"}` → `ArtifactFrame {src, revision, title, state}`; `POST /api/artifacts/{id}/end?project=`. `ArtifactView` is `{id, session, slug: string | null, title, state: "open" | "ended" | "archived", file, createdTs, updatedTs, endedTs: number | null}`. Generated client names (from `openapi.json`, `just web-gen`): `getApiArtifacts`, `getApiArtifactsQueryKey`, `postApiArtifactsByIdFrame`, `postApiArtifactsByIdEnd`, types `ArtifactView`, `ArtifactFrame`. `web/src/client` is generated and git-ignored: run `just web-gen` after pulling PR 2.
- Depends on the right dock (`docs/specs/2026-12-06-right-dock.md`, PR spare-cycles/overlord#970) merged through its PR 1 (shell, store, `DockRow`) and PR 4 (the Artifacts tab, `?artifact=`, `openArtifact`, `useCiteSink`, the stub body); its four PRs land in order, so PR 2 (Files: `WithFilePanel` deleted, the chat's `file` props gone) and PR 3 (Ticket) are in as well. The spec names, and this plan uses: `web/src/features/dock/store.ts` (`DockProvider project`, `useDock(selector)` over `{ active, artifact: string | null, full, … }`, actions `openArtifact(id)` and `closeArtifacts()`; `openArtifact` replaces the open artifact, activates the Artifacts tab and unfolds the dock), `web/src/features/dock/DockRow.tsx` (`<DockRow facts={…} actions={…} />`, the tab's second row: 36px, 16px inset, 12px muted text), `web/src/features/dock/tabs/ArtifactsTab.tsx` (dock PR 4's stub body, replaced here). The dock owns the tab strip, the tab's × (named "Close Artifacts"), fold and sheet, width, Full screen, Escape, focus into the revealed tab, `?artifact=` in both directions, persistence, and it keeps the tab's body mounted while another tab is active, so the iframe survives a tab switch. If `WithFilePanel` still wraps the chat when this lands, stop and ask: the dock's PR 2 is not in.
- **If the dock's names differ when it lands** (a file, an export, a prop, a selector, a button's name): adapt at the use site (`ArtifactPanel.tsx`, `ArtifactsTab.tsx`, the Brief pin row, the ticket row, the tests' provider and the e2e locators) and say so in the PR description; nothing else in this plan changes. A unit test that renders a component calling `useDock` wraps it in `DockProvider project={…}` and in the router wrapper the dock's own tests use.
- The iframe is exactly `<iframe sandbox="allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads" referrerpolicy="no-referrer" src={frame.src}>`. Never `allow-same-origin`.
- A message from the frame is accepted only when `event.source` is the frame's window and its `artifact_load_token` equals the current frame's (`artifact_load_token` in the frame's `src` query).
- Every string that names a lavish message type lives in `web/src/features/artifacts/lavishProtocol.ts`; Overlord's own bridge message types live in `web/src/features/artifacts/kit/messages.ts`.
- Theme mapping (spec §5): `base-100` ← `card`, `base-200` ← `background`, `base-300` ← `surface-3`, `base-content` ← `foreground`, `primary` ← `primary`, `accent` ← `accent-foreground`, `neutral` ← `muted-foreground`, `info`/`success`/`warning`/`error` ← `info`/`ok-core`/`warn-core`/`danger-core`; `secondary` ← `purple` (see "Spec corrections"). One block per scheme, `[data-overlord-scheme="dark"]` the dark one; light is the default.
- The panel adds no layer, ruler or control of its own: its second row is the dock's `DockRow`, its frame fills the tab's body (`min-h-0 flex-1`), and it draws no close, no full-screen toggle and handles no Escape (the dock's); a button in the row is the size and variant the Files tab's row actions use (`size="sm"`, `variant="ghost"`).
- lavish's server is never reached from the browser; nothing here talks to lavish directly. No `npx`. Nothing sent upstream.
- Verification: `just check`, `RS_TEST_BUDGET=180 just test`, `just web-gate`; a task's own tests with `cargo nextest run --locked -p overlord <filter>` or `bun run test <file>` (from `web/`). Run `bun run format` (from `web/`) before each web commit.
- One commit per task, conventional-commit subject.

---

## File map

| File | Change | Responsibility |
|---|---|---|
| `crates/overlord/src/lavish/watch.rs` | create | which artifacts a viewer framed in the last 2 minutes |
| `crates/overlord/src/lavish/mod.rs` | modify | `pub mod watch;` |
| `crates/overlord/src/api/mod.rs` | modify | `ApiDeps.artifact_watch` |
| `crates/overlord/src/api/topics.rs` | modify | the `artifact:<id>` topic |
| `crates/overlord/src/api/stream.rs` | modify | forget an unwatched artifact's print |
| `crates/overlord/src/api/routes/artifacts.rs` (PR 2's) | modify | the frame handler touches the watch |
| `crates/overlord/src/api/routes/stream.rs`, `crates/overlord/src/api/schema.rs`, `openapi.json`, `README.md` | modify | name the new topic |
| `crates/overlord/tests/it/api_stream.rs` | modify | watch and topic tests |
| `web/src/sw/worker.js`, `web/src/sw/worker.test.ts` | modify | `/lavish/` goes to the network |
| `web/vite.config.ts` | modify | dev proxy for `/lavish`, kit plugin, `scripts/` tests |
| `web/scripts/artifact-theme.ts` (+ `.test.ts`) | create | `index.css` tokens → daisyUI variables |
| `web/scripts/artifact-kit.ts` (+ `.test.ts`) | create | the kit's CSS (theme + fonts) and font files |
| `web/vite-plugin-artifact-kit.ts`, `web/tsconfig.node.json` | create / modify | build the kit into `dist/artifact-kit/` |
| `web/src/features/artifacts/kit/messages.ts` | create | bridge message types and the scheme type |
| `web/src/features/artifacts/kit/bridgeCore.ts` (+ `.test.ts`) | create | selector, scheme, selection and element reports |
| `web/src/features/artifacts/kit/bridge.ts` | create | the bridge's entry: `install(window)` |
| `web/src/features/artifacts/lavishProtocol.ts` (+ `.test.ts`) | create | lavish message types, parsing, posting |
| `web/src/features/artifacts/api.ts` | create | typed thin wrapper over the generated client |
| `web/src/features/artifacts/useArtifactFrame.ts` | create | the frame query and its keep-alive |
| `web/src/features/artifacts/useScheme.ts` | create | the app's resolved scheme |
| `web/src/features/artifacts/ArtifactFrameView.tsx` | create | the iframe and its message loop |
| `web/src/features/artifacts/ArtifactPanel.tsx` (+ `.test.tsx`, `.stories.tsx`) | create | `DockRow`, states, frame |
| `web/src/features/dock/tabs/ArtifactsTab.tsx` | modify | the dock's stub body becomes the panel (and the stub's story or test, if one pinned it) |
| `web/src/features/artifacts/pins.ts` (+ `.test.ts`) | create | the artifact a Brief pin stands for |
| `web/src/features/shell/changes.ts`, `changes.test.ts` | modify | `artifact:<id>` and `snapshot` invalidate artifact queries |
| `web/src/features/brief/Pinned.tsx`, `lists.ts`, `Brief.test.tsx`, `lists.test.ts` | modify | the artifact pin row |
| `web/src/features/inbox/Pins.tsx` | modify | artifact pins stay out of the Inbox |
| `web/src/features/sessions/TicketPanel.tsx`, `sessions.test.tsx` | modify | the "Artifacts" row |
| `web/e2e/fake/artifact-fixture.ts`, `web/e2e/fake/scenarios/artifact.ts`, `names.ts`, `scenarios/index.ts` | create / modify | `just web-fake artifact` |
| `web/e2e/scenarios.spec.ts` | modify | the artifact scenario's panel checks |
| `web/e2e/fake/artifact-shots.ts` | create | before/after screenshots |

---

### Task 1: The `artifact:<id>` change-stream topic

**Files:**
- Create: `crates/overlord/src/lavish/watch.rs`
- Modify: `crates/overlord/src/lavish/mod.rs` (add `pub mod watch;` beside PR 2's module declarations)
- Modify: `crates/overlord/src/api/mod.rs:104-156` (`ApiDeps` field and `ApiDeps::new`)
- Modify: `crates/overlord/src/api/topics.rs` (new topic), `crates/overlord/src/api/stream.rs:73-110` (`Fingerprints`), `:233-246` (`run`)
- Modify: `crates/overlord/src/api/routes/artifacts.rs` (PR 2's frame handler)
- Modify: `crates/overlord/src/api/routes/stream.rs:49`, `crates/overlord/src/api/schema.rs:2964`, `README.md:378-392`, `openapi.json` (regenerated)
- Test: `crates/overlord/tests/it/api_stream.rs`

**Interfaces:**
- Consumes: PR 2's `overlord::lavish::store::get(&Db, workspace: &str, id: &str) -> Result<Option<Artifact>, Error>`, `Artifact.file: PathBuf`, `Artifact.state: ArtifactState` with variant `ArtifactState::Open`; PR 2's frame handler in `crates/overlord/src/api/routes/artifacts.rs` (the fn under `#[utoipa::path(post, path = "/artifacts/{id}/frame", …)]`).
- Produces: `overlord::lavish::watch::{Watch, WATCH_FOR}`; `Watch::touch(&self, workspace: &str, id: &str, now: f64)`, `Watch::live(&self, workspace: &str, now: f64) -> Vec<String>`; `ApiDeps.artifact_watch: Arc<Watch>`; topic string `artifact:<id>` (web Task 6 maps it).

- [x] **Step 1: Write the failing tests** — in `crates/overlord/tests/it/api_stream.rs`, change line 10 to `use api_support::{As, Fixture, KEY, T0, TOKEN, app, get, running, send};`, add `use overlord::lavish::watch::{WATCH_FOR, Watch};` beside the other `overlord::` imports, and append:

```rust
#[test]
fn a_framed_artifact_stays_watched_for_two_minutes_then_drops() {
    let watch = Watch::default();
    watch.touch(KEY, "art-bbbbbbbb", 1000.0);
    watch.touch(KEY, "art-aaaaaaaa", 1000.0);
    watch.touch("/other", "art-cccccccc", 1000.0);
    assert_eq!(
        watch.live(KEY, 1000.0 + WATCH_FOR),
        ["art-aaaaaaaa", "art-bbbbbbbb"]
    );
    watch.touch(KEY, "art-aaaaaaaa", 1100.0);
    assert_eq!(watch.live(KEY, 1000.0 + WATCH_FOR + 1.0), ["art-aaaaaaaa"]);
    assert!(watch.live(KEY, 1100.0 + WATCH_FOR + 1.0).is_empty());
}

/// An open artifact of Ann's whose file lives in the world's state dir: its row, as PR 2's publish leaves it.
fn seed_artifact(f: &Fixture, id: &str, state: &str) -> std::path::PathBuf {
    let dir = f.world.state_dir().join("art").join(id);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("index.html");
    std::fs::write(&file, "<title>One</title>").unwrap();
    f.open_db()
        .conn()
        .execute(
            "INSERT INTO artifacts (workspace, id, session, slug, file, title, lavish_key, state, created_ts, \
             updated_ts, ended_ts) VALUES (?1, ?2, 'Ann', 't1', ?3, 'One', 'k1', ?4, ?5, ?5, NULL)",
            rusqlite::params![KEY, id, file.to_str().unwrap(), state, T0],
        )
        .unwrap();
    file
}

#[tokio::test]
async fn names_a_framed_artifact_once_its_file_changes() {
    let f = Fixture::new();
    let file = seed_artifact(&f, "art-aaaaaaaa", "open");
    let unframed = seed_artifact(&f, "art-bbbbbbbb", "open");
    let mut deps = f.deps();
    deps.seams.stream.tick = Some(Duration::from_millis(20));
    deps.artifact_watch.touch(KEY, "art-aaaaaaaa", deps.now());
    let api = app(deps);
    let mut wire = Wire::open(&api).await;
    assert_eq!(wire.changed(Duration::from_millis(300)).await, None);
    std::fs::write(&unframed, "<title>Two, longer</title>").unwrap();
    assert_eq!(
        wire.changed(Duration::from_millis(300)).await,
        None,
        "an artifact no viewer framed is not watched"
    );
    std::fs::write(&file, "<title>Two, longer</title>").unwrap();
    let topics = wire
        .changed(Duration::from_secs(5))
        .await
        .expect("the edit is named");
    assert_eq!(topics, ["artifact:art-aaaaaaaa"]);
}

#[tokio::test]
async fn an_ended_artifact_is_not_watched() {
    let f = Fixture::new();
    let file = seed_artifact(&f, "art-aaaaaaaa", "ended");
    let mut deps = f.deps();
    deps.seams.stream.tick = Some(Duration::from_millis(20));
    deps.artifact_watch.touch(KEY, "art-aaaaaaaa", deps.now());
    let api = app(deps);
    let mut wire = Wire::open(&api).await;
    assert_eq!(wire.changed(Duration::from_millis(300)).await, None);
    std::fs::write(&file, "<title>Two, longer</title>").unwrap();
    assert_eq!(wire.changed(Duration::from_millis(500)).await, None);
}
```

`rusqlite::params!` is what `api_mcp.rs:28` and `api_settings.rs:437` use.

- [x] **Step 2: Run them to see them fail**

Run: `cargo nextest run --locked -p overlord --test it api_stream`
Expected: FAIL to compile: `unresolved import overlord::lavish::watch`, `no field artifact_watch on type ApiDeps`.

- [x] **Step 3: Create `crates/overlord/src/lavish/watch.rs`**

```rust
//! Which artifacts a viewer holds a frame of now. The viewer frames an artifact when it opens it and again every minute
//! while it is visible (`web/src/features/artifacts/useArtifactFrame.ts`); only an artifact framed in the last
//! [`WATCH_FOR`] seconds has its file watched by the change stream's `artifact:<id>` topic (`api::topics`), so a closed
//! panel costs nothing.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

/// Seconds one frame keeps its artifact watched: two of the viewer's one-minute keep-alives.
pub const WATCH_FOR: f64 = 120.0;

/// The last frame of each artifact, by workspace and id, in epoch seconds.
#[derive(Debug, Default)]
pub struct Watch {
    framed: Mutex<HashMap<(String, String), f64>>,
}

impl Watch {
    /// Records a frame of `workspace`'s artifact `id` at `now`.
    pub fn touch(&self, workspace: &str, id: &str, now: f64) {
        self.framed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((workspace.to_owned(), id.to_owned()), now);
    }

    /// `workspace`'s artifacts framed within [`WATCH_FOR`] of `now`, sorted; every older frame is forgotten.
    pub fn live(&self, workspace: &str, now: f64) -> Vec<String> {
        let mut framed = self.framed.lock().unwrap_or_else(PoisonError::into_inner);
        framed.retain(|_, at| now - *at <= WATCH_FOR);
        let mut ids: Vec<String> = framed
            .keys()
            .filter(|(owner, _)| owner == workspace)
            .map(|(_, id)| id.clone())
            .collect();
        ids.sort();
        ids
    }
}
```

Add `pub mod watch;` to `crates/overlord/src/lavish/mod.rs` with PR 2's other `mod` lines.

- [x] **Step 4: Hold one `Watch` in `ApiDeps`** — in `crates/overlord/src/api/mod.rs`, add after PR 2's `lavish` field:

```rust
    /// The artifacts a viewer framed lately, whose files the change stream watches (`lavish::watch`).
    pub artifact_watch: Arc<crate::lavish::watch::Watch>,
```

and in `ApiDeps::new`'s literal, after PR 2's `lavish,` (before `seams:`):

```rust
            artifact_watch: Arc::default(),
```

- [x] **Step 5: The topic** — in `crates/overlord/src/api/topics.rs`:

Change the module doc's last sentence to: "`status:<session>` and `titles:<session>` exist for every session of a workspace, `artifact:<id>` for each open artifact a viewer framed lately."

Add imports:

```rust
use std::path::Path;
use std::time::UNIX_EPOCH;

use crate::lavish::store::{self, ArtifactState};
```

(`std::path::PathBuf` is already imported; merge into `use std::path::{Path, PathBuf};`.)

Add after the `TITLES_PREFIX` const:

```rust
/// The topic prefix of an artifact's file (`artifact:<id>`).
const ARTIFACT_PREFIX: &str = "artifact:";

/// Whether `topic` is an artifact's (`artifact:<id>`).
pub(crate) fn is_artifact_topic(topic: &str) -> bool {
    topic.starts_with(ARTIFACT_PREFIX)
}
```

Add before `host_prints`:

```rust
/// `file`'s modification time (nanoseconds) and size, an artifact topic's answer: null while it cannot be read.
fn file_print(file: &Path) -> Value {
    let Ok(meta) = std::fs::metadata(file) else {
        return Value::Null;
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos().to_string());
    json!([mtime, meta.len()])
}

/// One `artifact:<id>` print per open artifact of `project` a viewer framed within `WATCH_FOR` of `now`.
fn artifact_prints(deps: &Shared, project: &str, now: f64) -> Vec<(String, u64)> {
    let ids = deps.artifact_watch.live(project, now);
    if ids.is_empty() {
        return Vec::new();
    }
    let open: Vec<_> = {
        let db = deps.db();
        ids.iter()
            .filter_map(|id| store::get(&db, project, id).ok().flatten())
            .filter(|artifact| matches!(artifact.state, ArtifactState::Open))
            .collect()
    };
    open.iter()
        .map(|artifact| {
            (
                format!("{ARTIFACT_PREFIX}{}", artifact.id),
                fingerprint(&Ok(file_print(&artifact.file))),
            )
        })
        .collect()
}
```

In `workspace_prints`, right after `out.push((TODOS.to_owned(), …));` (before the `processes` read):

```rust
    out.extend(artifact_prints(deps, project, now));
```

- [x] **Step 6: Forget an artifact nobody watches** — in `crates/overlord/src/api/stream.rs`:

Change the import to `use super::topics::{host_prints, is_artifact_topic, is_session_topic, workspace_prints};` and add to `impl Fingerprints`, after `keep_sessions`:

```rust
    /// Forgets `project`'s artifact topics that `found`, a tick's prints of that workspace, lacks: an artifact no viewer
    /// frames now keeps no print, and one framed again starts from a new baseline, which its fresh frame already shows.
    fn keep_artifacts(&mut self, project: &str, found: &[(String, u64)]) {
        let produced: HashSet<&str> = found
            .iter()
            .map(|(topic, _)| topic.as_str())
            .filter(|topic| is_artifact_topic(topic))
            .collect();
        self.0.retain(|(owner, topic), _| {
            owner.as_deref() != Some(project)
                || !is_artifact_topic(topic)
                || produced.contains(topic.as_str())
        });
    }
```

In `run`, in `for (project, found) in workspaces {`, after `prints.keep_sessions(project, &found);`:

```rust
            prints.keep_artifacts(project, &found);
```

- [x] **Step 7: The frame handler touches the watch** — in PR 2's `crates/overlord/src/api/routes/artifacts.rs`, fn `frame`, right after `let framed = service::frame(&call.deps, &project, &id, scheme, session_id).await?;`:

```rust
    // The change stream watches this artifact's file while a viewer holds a frame (`lavish::watch`).
    call.deps.artifact_watch.touch(&project, &id, call.deps.now());
```

and in PR 2's `crates/overlord/tests/it/api_artifacts.rs`: add `use overlord::lavish::watch::Watch;`, a field `watch: Arc<Watch>` to `struct Rig`, in `rig()` take it before the app consumes the deps (`let watch = Arc::clone(&deps.artifact_watch);` just before `Rig { … }`, then `watch` in the literal), and in `only_loups_web_session_frames_an_artifact`, right after the `assert_eq!((framed["revision"]…` line:

```rust
    assert_eq!(rig.watch.live(KEY, T0), [id.clone()], "a frame puts the artifact on the change stream's watch");
```

and, after the `none` request (the 404 for an unknown id), `assert_eq!(rig.watch.live(KEY, T0), [id.clone()], "a refused or failed frame watches nothing");`.

- [x] **Step 8: Name the topic where the topics are listed**

`crates/overlord/src/api/routes/stream.rs:49` — in the description, replace `and per session \`status:<session>\` and \`titles:<session>\`)` with `per session \`status:<session>\` and \`titles:<session>\`, and per framed open artifact \`artifact:<id>\`)`.

`crates/overlord/src/api/schema.rs:2964` — append `; per framed open artifact \`artifact:<id>\`` to the doc line.

`README.md` — add a row after `titles:<session>` in the topics table:

```markdown
| `artifact:<id>` | the artifact's file (mtime and size), for each open artifact a viewer framed in the last 2 minutes | 1 s |
```

Run: `just openapi`
Expected: `openapi.json` rewritten with the new description.

- [x] **Step 9: Run the tests**

Run: `cargo nextest run --locked -p overlord --test it api_stream api_openapi`
Expected: PASS.

Run: `just check`
Expected: PASS.

- [x] **Step 10: Commit**

```bash
git add crates/overlord/src/lavish/watch.rs crates/overlord/src/lavish/mod.rs crates/overlord/src/api/mod.rs \
  crates/overlord/src/api/topics.rs crates/overlord/src/api/stream.rs crates/overlord/src/api/routes/artifacts.rs \
  crates/overlord/src/api/routes/stream.rs crates/overlord/src/api/schema.rs README.md openapi.json \
  crates/overlord/tests/it/api_stream.rs
git commit -m "feat(lavish): watch a framed artifact's file on the change stream (artifact:<id>)"
```

---

### Task 2: `/lavish/` past the service worker and the dev proxy

**Files:**
- Modify: `web/src/sw/worker.js:1-41`
- Modify: `web/vite.config.ts` (`server.proxy`), `README.md:372` and `justfile:176` (the dev proxy's description)
- Test: `web/src/sw/worker.test.ts:155-170`

**Interfaces:**
- Consumes: nothing.
- Produces: `/lavish/*` never answered by the worker (an iframe's load is a `navigate` request, which the worker otherwise answers with the shell); Vite's dev server forwards `/lavish` like `/api`.

- [x] **Step 1: Write the failing test** — in `web/src/sw/worker.test.ts`, add to the `it.each([...])` list of "leaves %s to the network, untouched and uncached":

```ts
    "/lavish/v/c4p/artifact/k3y/index.html?artifact_load_token=t&artifact_revision=2",
    "/lavish/v/c4p/artifact/k3y/img/chart.png",
    "/lavish/v/c4p/sdk.js?key=k3y",
    "/lavish/v/c4p/_overlord/theme.css",
```

- [x] **Step 2: Run it to see it fail**

Run: `bun run test src/sw/worker.test.ts` (from `web/`)
Expected: FAIL on the `navigate` assertion for each `/lavish/` path (the worker answers it with the shell).

- [x] **Step 3: Pass `/lavish/` through** — in `web/src/sw/worker.js`, in `policy`, extend the network condition:

```js
  if (
    pathname === "/api" ||
    pathname.startsWith("/api/") ||
    pathname.startsWith("/lavish/") ||
    pathname === "/healthz" ||
    pathname === "/sw.js"
  ) {
    return "network";
  }
```

and in the header comment change the first bullet to:

```js
 * - `/api/*`, `/lavish/*` (an artifact's frame, whose load is a navigation), `/healthz`, the worker itself and every
 *   path it does not know go to the network untouched: no read, no event stream, no auth answer is ever cached.
```

- [x] **Step 4: Dev proxy** — in `web/vite.config.ts`, replace the `proxy` line with:

```ts
    // `/lavish` is an artifact's frame (overlordd's proxy of the lavish server), loaded in the viewer's iframe.
    proxy: {
      "/api": `http://127.0.0.1:${process.env.OVERLORD_API_PORT ?? "7380"}`,
      "/lavish": `http://127.0.0.1:${process.env.OVERLORD_API_PORT ?? "7380"}`,
    },
```

and the comment above `proxy` stays as it is.

`README.md:372`: `proxying \`/api\` to the daemon` becomes `proxying \`/api\` and \`/lavish\` to the daemon`; the `web-dev` doc in `justfile:176` likewise (`proxying /api and /lavish to \`overlord daemon\` …`).

- [x] **Step 5: Run the tests**

Run: `bun run test src/sw/worker.test.ts`
Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add web/src/sw/worker.js web/src/sw/worker.test.ts web/vite.config.ts README.md justfile
git commit -m "feat(web): artifact frames under /lavish/ bypass the service worker and reach overlordd in dev"
```

---
### Task 3: The theme: `index.css` tokens as daisyUI variables, with Geist

**Files:**
- Create: `web/scripts/artifact-theme.ts`, `web/scripts/artifact-theme.test.ts`
- Create: `web/scripts/artifact-kit.ts`, `web/scripts/artifact-kit.test.ts`
- Modify: `web/vite.config.ts` (`test.projects[0].test.include`)

**Interfaces:**
- Consumes: `web/src/index.css`'s `:root {` and `.dark {` blocks (literal `rgb(r g b)` tokens, `--radius: 0.5rem`), `@fontsource-variable/geist` and `@fontsource-variable/geist-mono` (`index.css` and `files/*.woff2`).
- Produces: `renderTheme(indexCss: string): string`, `COLOURS`, `FILLED`, `contrast(a: Rgb, b: Rgb): number`, `type Rgb` (artifact-theme.ts); `kitCss(): string`, `fontFiles(): readonly KitFont[]`, `type KitFont = { readonly name: string; readonly path: string }`, `facesOf(css: string, family: string): string[]` (artifact-kit.ts). Task 5's plugin and Task 9's fake use `kitCss` and `fontFiles`.

- [x] **Step 1: Let vitest see `scripts/` tests** — in `web/vite.config.ts`, the unit project's `include` becomes:

```ts
          // The fake stack's guards (`e2e/fake/`) and the build scripts' (`scripts/`) beside the SPA's units.
          include: ["src/**/*.test.{ts,tsx}", "e2e/**/*.test.ts", "scripts/**/*.test.ts"],
```

(`tsconfig.node.json` already includes `scripts`, with node types and `.ts` import extensions.)

- [x] **Step 2: Write the failing theme test** — `web/scripts/artifact-theme.test.ts`:

```ts
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { COLOURS, contrast, FILLED, type Rgb, renderTheme } from "./artifact-theme.ts";

const INDEX = readFileSync(new URL("../src/index.css", import.meta.url), "utf8");
const LIGHT = ":root:root [data-theme]";
const DARK = ':root:root[data-overlord-scheme="dark"] [data-theme]';

/** The declarations of the rule whose selector list ends with `selector`. */
function declarations(css: string, selector: string): Map<string, string> {
  const start = css.indexOf(`${selector} {`);
  const body = css.slice(start, css.indexOf("\n}", start));
  return new Map(
    [...body.matchAll(/^ {2}([\w-]+): (.+);$/gmu)].map(([, name = "", value = ""]) => [name, value]),
  );
}

function rgbOf(value: string | undefined): Rgb {
  const [, r = "", g = "", b = ""] = /^rgb\((\d+) (\d+) (\d+)\)$/u.exec(value ?? "") ?? [];
  return [Number(r), Number(g), Number(b)];
}

describe("renderTheme", () => {
  const css = renderTheme(INDEX);

  it("sets every daisyUI colour from index.css, light by default and dark under the scheme attribute", () => {
    const light = declarations(css, LIGHT);
    const dark = declarations(css, DARK);
    for (const name of Object.keys(COLOURS)) {
      expect(light.get(`--color-${name}`)).toMatch(/^rgb\(\d+ \d+ \d+\)$/u);
      expect(dark.get(`--color-${name}`)).toMatch(/^rgb\(\d+ \d+ \d+\)$/u);
    }
    expect(light.get("--color-base-100")).toBe("rgb(255 255 255)");
    expect(dark.get("--color-base-100")).toBe("rgb(46 52 64)");
    expect(light.get("--color-base-200")).toBe("rgb(225 230 238)");
    expect(light.get("--color-primary-content")).toBe("rgb(255 255 255)");
    expect(light.get("--radius-box")).toBe("0.5rem");
    expect(light.get("--radius-field")).toBe("0.375rem");
    expect(light.get("color-scheme")).toBe("light");
    expect(dark.get("color-scheme")).toBe("dark");
    expect(light.get("font-family")).toBe("var(--font-sans)");
  });

  it("outranks any daisyUI theme the page picks: doubled :root, and the same under every [data-theme]", () => {
    expect(css).toContain(":root:root,\n:root:root [data-theme] {");
    expect(css).toContain(
      ':root:root[data-overlord-scheme="dark"],\n:root:root[data-overlord-scheme="dark"] [data-theme] {',
    );
  });

  it("draws every -content colour legibly on its fill, in both schemes", () => {
    for (const selector of [LIGHT, DARK]) {
      const rule = declarations(css, selector);
      for (const name of FILLED) {
        const fill = rgbOf(rule.get(`--color-${name}`));
        const content = rgbOf(rule.get(`--color-${name}-content`));
        expect(contrast(fill, content), `${selector} ${name}`).toBeGreaterThanOrEqual(3.5);
      }
    }
  });

  it.each([
    ...new Set([...Object.values(COLOURS), "primary-foreground", "card", "foreground"]),
  ])("fails the build when index.css loses --%s", (token) => {
    expect(() => renderTheme(INDEX.replaceAll(`--${token}:`, `--gone-${token}:`))).toThrow(
      `--${token} `,
    );
  });
});
```

- [x] **Step 3: Run it to see it fail**

Run: `bun run test scripts/artifact-theme.test.ts` (from `web/`)
Expected: FAIL: cannot resolve `./artifact-theme.ts`.

- [x] **Step 4: Write `web/scripts/artifact-theme.ts`**

```ts
/**
 * Overlord's palette for an artifact page (spec §5, "The injected theme"): daisyUI v5's variables set from
 * `web/src/index.css`'s tokens as literal colours, since a page in a sandboxed frame cannot read the app's variables.
 * Light is the default; `[data-overlord-scheme="dark"]`, which the bridge sets, is the dark block. Doubled `:root`, and
 * the same under every `[data-theme]`, outrank whatever daisyUI theme the page picked. A token the mapping names that
 * `index.css` lacks, or no longer spells `rgb(r g b)`, fails the build. Pure: the kit (`artifact-kit.ts`) and its test
 * share it.
 */

export type Rgb = readonly [number, number, number];

/** Each daisyUI colour and the `index.css` token it takes. */
export const COLOURS = {
  "base-100": "card",
  "base-200": "background",
  "base-300": "surface-3",
  "base-content": "foreground",
  primary: "primary",
  secondary: "purple",
  accent: "accent-foreground",
  neutral: "muted-foreground",
  info: "info",
  success: "ok-core",
  warning: "warn-core",
  error: "danger-core",
} as const;

/** The colours text is drawn on: each has a `-content` colour. */
export const FILLED = [
  "primary",
  "secondary",
  "accent",
  "neutral",
  "info",
  "success",
  "warning",
  "error",
] as const;

const FONT_SANS = '"Geist Variable", ui-sans-serif, system-ui, sans-serif';
const FONT_MONO = '"Geist Mono Variable", ui-monospace, "SF Mono", Menlo, monospace';
const DECLARATION = /^\s*--([\w-]+):\s*rgb\((\d+) (\d+) (\d+)\);/gmu;
const RADIUS = /--radius:\s*([\d.]+)rem;/u;

type Declaration = readonly [string, string];

/** The body of `index.css`'s top-level `opener {` block, up to its closing brace at the line's start. */
function block(css: string, opener: string): string {
  const start = css.indexOf(`\n${opener} {`);
  if (start === -1) {
    throw new Error(`web/src/index.css has no \`${opener} {\` block`);
  }
  return css.slice(start, css.indexOf("\n}", start + 1));
}

/** Every `--name: rgb(r g b);` of a block. */
function tokensOf(body: string): Map<string, Rgb> {
  return new Map(
    [...body.matchAll(DECLARATION)].map(([, name = "", r = "", g = "", b = ""]) => [
      name,
      [Number(r), Number(g), Number(b)] as const,
    ]),
  );
}

function channel(value: number): number {
  const c = value / 255;
  return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
}

function luminance([r, g, b]: Rgb): number {
  return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
}

/** WCAG 2's contrast ratio of two colours. */
export function contrast(a: Rgb, b: Rgb): number {
  const [hi, lo] = [luminance(a), luminance(b)].toSorted((x, y) => y - x);
  return ((hi ?? 0) + 0.05) / ((lo ?? 0) + 0.05);
}

function rgb([r, g, b]: Rgb): string {
  return `rgb(${r} ${g} ${b})`;
}

/** Token `name` of the `scheme` block; the build fails without it. */
function pick(tokens: ReadonlyMap<string, Rgb>, name: string, scheme: string): Rgb {
  const value = tokens.get(name);
  if (value === undefined) {
    throw new Error(`web/src/index.css: --${name} is not a literal rgb() in the ${scheme} block`);
  }
  return value;
}

/** The text colour for `fill`: `primary-foreground` on primary, else `card` or `foreground`, whichever reads better. */
function contentOf(
  name: (typeof FILLED)[number],
  tokens: ReadonlyMap<string, Rgb>,
  scheme: string,
): Rgb {
  if (name === "primary") {
    return pick(tokens, "primary-foreground", scheme);
  }
  const fill = pick(tokens, COLOURS[name], scheme);
  const card = pick(tokens, "card", scheme);
  const foreground = pick(tokens, "foreground", scheme);
  return contrast(fill, card) >= contrast(fill, foreground) ? card : foreground;
}

/** daisyUI's colour variables for one scheme's tokens. */
function paletteOf(tokens: ReadonlyMap<string, Rgb>, scheme: string): Declaration[] {
  return [
    ...Object.entries(COLOURS).map(
      ([name, token]): Declaration => [`--color-${name}`, rgb(pick(tokens, token, scheme))],
    ),
    ...FILLED.map(
      (name): Declaration => [`--color-${name}-content`, rgb(contentOf(name, tokens, scheme))],
    ),
  ];
}

/** Shape and type: the radii from `--radius` (as `index.css`'s `--radius-sm/md/lg` scale it), flat, Geist. */
function shapeOf(root: string): Declaration[] {
  const radius = Number(RADIUS.exec(root)?.[1] ?? Number.NaN);
  if (!Number.isFinite(radius)) {
    throw new Error("web/src/index.css: --radius is not a rem length in the :root block");
  }
  return [
    ["--radius-selector", `${radius * 0.5}rem`],
    ["--radius-field", `${radius * 0.75}rem`],
    ["--radius-box", `${radius}rem`],
    ["--size-selector", "0.25rem"],
    ["--size-field", "0.25rem"],
    ["--border", "1px"],
    ["--depth", "0"],
    ["--noise", "0"],
    ["--font-sans", FONT_SANS],
    ["--font-mono", FONT_MONO],
  ];
}

function rule(selector: string, declarations: readonly Declaration[]): string {
  return `${selector} {\n${declarations.map(([name, value]) => `  ${name}: ${value};`).join("\n")}\n}`;
}

/** The theme's CSS, without its `@font-face` rules (`artifact-kit.ts` adds them). */
export function renderTheme(indexCss: string): string {
  const root = block(indexCss, ":root");
  const light = tokensOf(root);
  const dark = tokensOf(block(indexCss, ".dark"));
  return `${[
    "/* Generated from web/src/index.css by web/scripts/artifact-theme.ts: change the tokens there. */",
    rule(":root:root,\n:root:root [data-theme]", [
      ["color-scheme", "light"],
      ...paletteOf(light, ":root"),
      ...shapeOf(root),
      ["font-family", "var(--font-sans)"],
    ]),
    rule(':root:root[data-overlord-scheme="dark"],\n:root:root[data-overlord-scheme="dark"] [data-theme]', [
      ["color-scheme", "dark"],
      ...paletteOf(dark, ".dark"),
    ]),
    rule("code,\nkbd,\nsamp,\npre", [["font-family", "var(--font-mono)"]]),
  ].join("\n\n")}\n`;
}
```

- [x] **Step 5: Run the theme test**

Run: `bun run test scripts/artifact-theme.test.ts`
Expected: PASS. (The weakest pair is `error` in dark, 3.55:1 against `foreground`; `danger-core` is no text colour in the app either.)

- [x] **Step 6: Write the failing kit test** — `web/scripts/artifact-kit.test.ts`:

```ts
import { existsSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { facesOf, fontFiles, kitCss } from "./artifact-kit.ts";

describe("the artifact kit's CSS", () => {
  it("names Geist's and Geist Mono's Latin faces beside theme.css, each a font file the kit ships", () => {
    const css = kitCss();
    const urls = [...css.matchAll(/url\(\.\/([\w.-]+)\)/gu)].map(([, name]) => name);
    expect(urls.toSorted()).toEqual(fontFiles().map((font) => font.name).toSorted());
    expect(urls).toHaveLength(4);
    expect(css).not.toContain("./files/");
    expect(css).toContain("font-family: 'Geist Variable';");
    expect(css).toContain("font-family: 'Geist Mono Variable';");
    expect(css).toContain("--color-base-100: rgb(255 255 255);");
  });

  it("ships font files that exist", () => {
    for (const font of fontFiles()) {
      expect(existsSync(font.path), font.path).toBe(true);
    }
  });

  it("keeps only the asked faces of a family's stylesheet", () => {
    const css =
      "/* geist-cyrillic-wght-normal */\n@font-face {\n  src: url(./files/geist-cyrillic-wght-normal.woff2);\n}\n" +
      "/* geist-latin-wght-normal */\n@font-face {\n  src: url(./files/geist-latin-wght-normal.woff2);\n}\n";
    expect(facesOf(css, "geist")).toEqual([
      "@font-face {\n  src: url(./geist-latin-wght-normal.woff2);\n}",
    ]);
  });
});
```

- [x] **Step 7: Run it to see it fail**

Run: `bun run test scripts/artifact-kit.test.ts`
Expected: FAIL: cannot resolve `./artifact-kit.ts`.

- [x] **Step 8: Write `web/scripts/artifact-kit.ts`**

```ts
/**
 * The Overlord kit an artifact page loads through overlordd's proxy (`/lavish/v/<cap>/_overlord/<file>`, spec §3, §5):
 * `theme.css` (the palette from `artifact-theme.ts`, then Geist's Latin faces) and the font files it names, beside it.
 * The Vite build writes them to `dist/artifact-kit/` (`vite-plugin-artifact-kit.ts`); the fake stack serves them as
 * overlordd would (`e2e/fake/artifact-fixture.ts`). `bridge.js` is built by each of them from `bridge.ts`.
 */
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { renderTheme } from "./artifact-theme.ts";

/** One font file of the kit: its name beside `theme.css`, and where the package keeps it. */
export type KitFont = { readonly name: string; readonly path: string };

const INDEX_CSS = fileURLToPath(new URL("../src/index.css", import.meta.url));
const FAMILIES = ["geist", "geist-mono"] as const;
/** The faces an artifact gets: Latin and Latin Extended, upright, on the variable weight axis. */
const FACES = ["latin", "latin-ext"] as const;
const requireHere = createRequire(import.meta.url);

/** The `@font-face` rules of a family's fontsource stylesheet whose face is one of `FACES`, pointing beside theme.css. */
export function facesOf(css: string, family: string): string[] {
  const wanted = new Set(FACES.map((face) => `${family}-${face}-wght-normal`));
  return [...css.matchAll(/\/\* ([\w-]+) \*\/\s*(@font-face \{[^}]*\})/gu)]
    .filter(([, face = ""]) => wanted.has(face))
    .map(([, , rule = ""]) => rule.replaceAll("url(./files/", "url(./"));
}

/** `@fontsource-variable/<family>`'s folder. */
function packageDir(family: string): string {
  return dirname(requireHere.resolve(`@fontsource-variable/${family}`));
}

/** `theme.css`: the palette, then the faces. */
export function kitCss(): string {
  const faces = FAMILIES.flatMap((family) =>
    facesOf(readFileSync(join(packageDir(family), "index.css"), "utf8"), family),
  );
  return `${renderTheme(readFileSync(INDEX_CSS, "utf8"))}\n${faces.join("\n\n")}\n`;
}

/** The font files `kitCss` names. */
export function fontFiles(): readonly KitFont[] {
  return FAMILIES.flatMap((family) =>
    FACES.map((face) => {
      const name = `${family}-${face}-wght-normal.woff2`;
      return { name, path: join(packageDir(family), "files", name) };
    }),
  );
}
```

- [x] **Step 9: Run both tests**

Run: `bun run test scripts/`
Expected: PASS.

- [x] **Step 10: Commit**

```bash
git add web/scripts/artifact-theme.ts web/scripts/artifact-theme.test.ts web/scripts/artifact-kit.ts \
  web/scripts/artifact-kit.test.ts web/vite.config.ts
git commit -m "feat(web): the artifact theme, daisyUI variables generated from index.css with Geist"
```

---

### Task 4: The bridge

**Files:**
- Create: `web/src/features/artifacts/kit/messages.ts`
- Create: `web/src/features/artifacts/kit/bridgeCore.ts`, `web/src/features/artifacts/kit/bridgeCore.test.ts`
- Create: `web/src/features/artifacts/kit/bridge.ts`

**Interfaces:**
- Consumes: the frame's URL query (`artifact_load_token`, `overlord_scheme`), as PR 2's frame `src` carries it.
- Produces: `messages.ts`: `type Scheme = "light" | "dark"`, `SCHEME = "overlord:scheme"`, `SELECTION = "overlord:selection"`, `ELEMENT = "overlord:element"`, `CITE_ELEMENT = "overlord:citeElement"`, `SCHEME_ATTRIBUTE = "data-overlord-scheme"`, `type FrameRect = { height; width; x; y }`, `type Picked = { rect: FrameRect; selector: string; tag: string; text: string }`. `bridgeCore.ts`: `selectorOf(el: Element): string`, `install(win: Window, parent?: Window): () => void`. The bridge posts `{type, selector, tag, text, rect, artifact_load_token}` to `parent` with target `"*"`; it reads `{type: "overlord:scheme", scheme}` and `{type: "overlord:citeElement", on}` from `parent`.

- [x] **Step 1: Write `web/src/features/artifacts/kit/messages.ts`** (no behaviour, the shared names):

```ts
/**
 * Overlord's own messages between the viewer and the bridge it injects into an artifact page (spec §4, §5): one list
 * for both sides. Lavish's message types are `../lavishProtocol.ts`'s alone.
 */

/** The app's colour scheme, as the frame is told it. */
export type Scheme = "light" | "dark";

/** Viewer → bridge: `{scheme}`, on load and at each theme change. */
export const SCHEME = "overlord:scheme";
/** Viewer → bridge: `{on}`, Cite element switched on or off. */
export const CITE_ELEMENT = "overlord:citeElement";
/** Bridge → viewer: a text selection, as `Picked`. */
export const SELECTION = "overlord:selection";
/** Bridge → viewer: an element clicked while Cite element is on, as `Picked`. */
export const ELEMENT = "overlord:element";

/** The page root's attribute the theme's dark block keys on. */
export const SCHEME_ATTRIBUTE = "data-overlord-scheme";

/** A box in the frame's viewport, in CSS pixels. */
export type FrameRect = {
  readonly height: number;
  readonly width: number;
  readonly x: number;
  readonly y: number;
};

/** What the bridge reports of a selection or an element: where it is, what it says, and its selector. */
export type Picked = {
  readonly rect: FrameRect;
  readonly selector: string;
  readonly tag: string;
  readonly text: string;
};
```

- [x] **Step 2: Write the failing test** — `web/src/features/artifacts/kit/bridgeCore.test.ts`:

```ts
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { install, selectorOf } from "./bridgeCore";

const RECT = { height: 8, width: 30, x: 10, y: 20 };
let parent: { postMessage: ReturnType<typeof vi.fn> };
let stop: () => void = () => undefined;

/** A message as the parent window posts it. */
function fromParent(data: unknown, source: unknown = parent): void {
  const event = new MessageEvent("message", { data });
  Object.defineProperty(event, "source", { value: source });
  window.dispatchEvent(event);
}

beforeEach(() => {
  vi.stubGlobal("CSS", { escape: (s: string) => s.replace(/[^\w-]/gu, (c) => `\\${c}`) });
  window.history.replaceState(
    null,
    "",
    "/lavish/v/c/artifact/k/index.html?artifact_load_token=tok-1&overlord_scheme=dark",
  );
  parent = { postMessage: vi.fn() };
  Object.defineProperty(Range.prototype, "getBoundingClientRect", {
    configurable: true,
    value: () => ({ ...RECT, bottom: 28, left: 10, right: 40, top: 20 }),
  });
});

afterEach(() => {
  stop();
  Reflect.deleteProperty(Range.prototype, "getBoundingClientRect");
  document.body.innerHTML = "";
});

describe("selectorOf", () => {
  beforeEach(() => {
    document.body.innerHTML =
      '<main><section id="plans"><div class="card">a</div><div class="card"><p>b</p></div></section>' +
      '<div id="twin">c</div><div id="twin">d</div></main>';
  });

  it("is an element's own id when it is unique", () => {
    expect(selectorOf(document.getElementById("plans") as Element)).toBe("#plans");
  });

  it("walks up to the nearest unique id, numbering a tag its siblings share", () => {
    expect(selectorOf(document.querySelector("p") as Element)).toBe(
      "#plans > div:nth-of-type(2) > p",
    );
  });

  it("ignores an id two elements share and walks to the root", () => {
    expect(selectorOf(document.querySelectorAll("#twin")[1] as Element)).toBe(
      "html > body > main > div:nth-of-type(2)",
    );
  });

  it("is html for the root, and at most 8 steps", () => {
    expect(selectorOf(document.documentElement)).toBe("html");
    document.body.innerHTML = "<div>".repeat(10) + "x" + "</div>".repeat(10);
    const deepest = [...document.querySelectorAll("div")].at(-1) as Element;
    expect(selectorOf(deepest).split(" > ")).toHaveLength(8);
  });
});

describe("install", () => {
  it("sets the scheme its URL names, then follows the parent's scheme messages only", () => {
    stop = install(window, parent as unknown as Window);
    const root = document.documentElement;
    expect(root.getAttribute("data-overlord-scheme")).toBe("dark");
    fromParent({ scheme: "light", type: "overlord:scheme" });
    expect(root.getAttribute("data-overlord-scheme")).toBe("light");
    fromParent({ scheme: "dark", type: "overlord:scheme" }, window);
    expect(root.getAttribute("data-overlord-scheme")).toBe("light");
  });

  it("reports a selection on mouseup with its text, selector, tag, box and load token", () => {
    document.body.innerHTML = '<p id="x">  Hello   world </p>';
    stop = install(window, parent as unknown as Window);
    const range = document.createRange();
    range.selectNodeContents(document.getElementById("x") as Element);
    document.getSelection()?.removeAllRanges();
    document.getSelection()?.addRange(range);
    document.dispatchEvent(new MouseEvent("mouseup", { bubbles: true }));
    expect(parent.postMessage).toHaveBeenCalledWith(
      {
        artifact_load_token: "tok-1",
        rect: RECT,
        selector: "#x",
        tag: "p",
        text: "Hello   world",
        type: "overlord:selection",
      },
      "*",
    );
  });

  it("reports nothing for an empty selection", () => {
    stop = install(window, parent as unknown as Window);
    document.getSelection()?.removeAllRanges();
    document.dispatchEvent(new MouseEvent("mouseup", { bubbles: true }));
    expect(parent.postMessage).not.toHaveBeenCalled();
  });

  it("with Cite element on, outlines the hovered element and reports a click instead of doing it", () => {
    document.body.innerHTML = '<section id="s"><button type="button">Pick</button></section>';
    stop = install(window, parent as unknown as Window);
    const button = document.querySelector("button") as HTMLButtonElement;
    const clicked = vi.fn();
    button.addEventListener("click", clicked);
    fromParent({ on: true, type: "overlord:citeElement" });
    button.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
    expect(button.style.outline).not.toBe("");
    const click = new MouseEvent("click", { bubbles: true, cancelable: true });
    button.dispatchEvent(click);
    expect(click.defaultPrevented).toBe(true);
    expect(clicked).not.toHaveBeenCalled();
    expect(parent.postMessage).toHaveBeenCalledWith(
      {
        artifact_load_token: "tok-1",
        rect: { height: 0, width: 0, x: 0, y: 0 },
        selector: "#s > button",
        tag: "button",
        text: "Pick",
        type: "overlord:element",
      },
      "*",
    );
    fromParent({ on: false, type: "overlord:citeElement" });
    expect(button.style.outline).toBe("");
    button.click();
    expect(clicked).toHaveBeenCalledOnce();
  });
});
```

- [x] **Step 3: Run it to see it fail**

Run: `bun run test src/features/artifacts/kit/bridgeCore.test.ts`
Expected: FAIL: cannot resolve `./bridgeCore`.

- [x] **Step 4: Write `web/src/features/artifacts/kit/bridgeCore.ts`**

```ts
/**
 * The bridge's behaviour, inside an artifact page (spec §5, "The bridge"): it sets `data-overlord-scheme` on the root
 * from its URL, then from the viewer's `overlord:scheme`; it reports a text selection on mouseup, and, while the viewer
 * has Cite element on (`overlord:citeElement`), outlines the hovered element and reports a click on it instead of
 * doing it. Every report carries the `artifact_load_token` of its URL, as lavish's SDK does, so the viewer tells frames
 * apart. No dependency: it runs in the artifact's own page.
 */
import {
  CITE_ELEMENT,
  ELEMENT,
  type FrameRect,
  type Picked,
  SCHEME,
  SCHEME_ATTRIBUTE,
  SELECTION,
} from "./messages";

/** The most steps a selector walks up from its element. */
const MAX_STEPS = 8;
/** The most characters a report quotes. */
const MAX_TEXT = 2000;
/** How the hovered element shows while Cite element is on. */
const OUTLINE = "2px solid var(--color-primary, currentColor)";

type Post = (type: string, picked: Picked) => void;

function unique(doc: Document, selector: string): boolean {
  try {
    return doc.querySelectorAll(selector).length === 1;
  } catch {
    return false;
  }
}

/** One step of a path: the tag, numbered when a sibling shares it. */
function stepOf(el: Element): string {
  const tag = el.localName;
  const same = [...(el.parentElement?.children ?? [])].filter((child) => child.localName === tag);
  return same.length > 1 ? `${tag}:nth-of-type(${same.indexOf(el) + 1})` : tag;
}

/**
 * `el`'s selector: its `#id` when no other element has it; else a path of `tag:nth-of-type` steps up to the nearest
 * ancestor with a unique id (or the root), at most `MAX_STEPS` steps. `html` for the root.
 */
export function selectorOf(el: Element): string {
  const doc = el.ownerDocument;
  if (el === doc.documentElement) {
    return "html";
  }
  const steps: string[] = [];
  for (let node: Element | null = el; node !== null && steps.length < MAX_STEPS; node = node.parentElement) {
    const id = node.id === "" ? null : `#${CSS.escape(node.id)}`;
    if (id !== null && unique(doc, id)) {
      return [id, ...steps].join(" > ");
    }
    steps.unshift(stepOf(node));
  }
  return steps.join(" > ");
}

function rectOf(box: DOMRect | FrameRect): FrameRect {
  return { height: box.height, width: box.width, x: box.x, y: box.y };
}

function textOf(el: Element): string {
  return (el.textContent ?? "").replace(/\s+/gu, " ").trim().slice(0, MAX_TEXT);
}

function setScheme(doc: Document, scheme: unknown): void {
  doc.documentElement.setAttribute(SCHEME_ATTRIBUTE, scheme === "dark" ? "dark" : "light");
}

/** Reports the document's selection, when there is one with words in it. */
function reportSelection(doc: Document, post: Post): void {
  const selection = doc.getSelection();
  if (selection === null || selection.isCollapsed || selection.rangeCount === 0) {
    return;
  }
  const text = selection.toString().trim().slice(0, MAX_TEXT);
  const range = selection.getRangeAt(0);
  const container = range.commonAncestorContainer;
  const el = container.nodeType === Node.ELEMENT_NODE ? (container as Element) : container.parentElement;
  if (text === "" || el === null) {
    return;
  }
  post(SELECTION, { rect: rectOf(range.getBoundingClientRect()), selector: selectorOf(el), tag: el.localName, text });
}

/** The parent's message, as `{type, scheme?, on?}`; null for anything else or from anyone else. */
function readParent(event: MessageEvent, parent: Window): Record<string, unknown> | null {
  const data: unknown = event.data;
  return event.source === parent && typeof data === "object" && data !== null
    ? (data as Record<string, unknown>)
    : null;
}

/** Cite element's hover outline: one element at a time, its own inline outline put back. */
function hoverOutline() {
  let hovered: { readonly el: HTMLElement; readonly outline: string } | null = null;
  const clear = (): void => {
    if (hovered !== null) {
      hovered.el.style.outline = hovered.outline;
      hovered = null;
    }
  };
  const show = (el: HTMLElement): void => {
    clear();
    hovered = { el, outline: el.style.outline };
    el.style.outline = OUTLINE;
  };
  return { clear, show };
}

/** Installs the bridge on `win`, reporting to `parent`; the returned function removes it (tests). */
export function install(win: Window, parent: Window = win.parent): () => void {
  const doc = win.document;
  const query = new URL(win.location.href).searchParams;
  const token = query.get("artifact_load_token") ?? "";
  const post: Post = (type, picked) =>
    parent.postMessage({ ...picked, artifact_load_token: token, type }, "*");
  const stop = new AbortController();
  const { signal } = stop;
  const outline = hoverOutline();
  let citing = false;
  setScheme(doc, query.get("overlord_scheme"));
  win.addEventListener(
    "message",
    (event) => {
      const message = readParent(event, parent);
      if (message?.["type"] === SCHEME) {
        setScheme(doc, message["scheme"]);
      } else if (message?.["type"] === CITE_ELEMENT) {
        citing = message["on"] === true;
        outline.clear();
      }
    },
    { signal },
  );
  doc.addEventListener(
    "mouseup",
    () => {
      if (!citing) {
        reportSelection(doc, post);
      }
    },
    { signal },
  );
  doc.addEventListener(
    "mouseover",
    (event) => {
      if (citing && event.target instanceof HTMLElement) {
        outline.show(event.target);
      }
    },
    { capture: true, signal },
  );
  doc.addEventListener(
    "click",
    (event) => {
      if (!citing || !(event.target instanceof Element)) {
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      const el = event.target;
      post(ELEMENT, {
        rect: rectOf(el.getBoundingClientRect()),
        selector: selectorOf(el),
        tag: el.localName,
        text: textOf(el),
      });
    },
    { capture: true, signal },
  );
  return () => {
    outline.clear();
    stop.abort();
  };
}
```

- [x] **Step 5: Write the entry `web/src/features/artifacts/kit/bridge.ts`**

```ts
/**
 * The Overlord bridge, injected by overlordd's proxy into an artifact page right after lavish's SDK (spec §3, §5);
 * built as one classic script to `dist/artifact-kit/bridge.js` (`vite-plugin-artifact-kit.ts`).
 */
import { install } from "./bridgeCore";

install(window);
```

- [x] **Step 6: Run the tests**

Run: `bun run test src/features/artifacts/kit/bridgeCore.test.ts`
Expected: PASS.

Run: `bun run typecheck && bun run lint` (from `web/`)
Expected: PASS (fix only what lint reports in the new files).

- [x] **Step 7: Commit**

```bash
git add web/src/features/artifacts/kit/
git commit -m "feat(web): the artifact bridge, reporting scheme, selections and cited elements to the viewer"
```

---

### Task 5: Build the kit into `dist/artifact-kit/`

**Files:**
- Create: `web/vite-plugin-artifact-kit.ts`
- Modify: `web/vite.config.ts` (`plugins`), `web/tsconfig.node.json` (`include`)

**Interfaces:**
- Consumes: `kitCss()`, `fontFiles()` (Task 3), `src/features/artifacts/kit/bridge.ts` (Task 4).
- Produces: after `vite build`, `web/dist/artifact-kit/{theme.css, bridge.js, geist-latin-wght-normal.woff2, geist-latin-ext-wght-normal.woff2, geist-mono-latin-wght-normal.woff2, geist-mono-latin-ext-wght-normal.woff2}`. PR 2's proxy serves `_overlord/<file>` from `<web_dist>/artifact-kit/<file>`.

- [x] **Step 1: Write `web/vite-plugin-artifact-kit.ts`**

```ts
/**
 * The Overlord kit an artifact page loads through overlordd's proxy (`/lavish/v/<cap>/_overlord/<file>`, spec §3,
 * §5), written to `dist/artifact-kit/` once the SPA is built: `theme.css` and its fonts (`scripts/artifact-kit.ts`),
 * and `bridge.js`, `src/features/artifacts/kit/bridge.ts` built as one classic script (an opaque-origin page loads it
 * without CORS). Outside the SPA's bundle, so the service worker never precaches it.
 */
import { copyFileSync, mkdirSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { build, type Plugin } from "vite";
import { fontFiles, kitCss } from "./scripts/artifact-kit.ts";

/** The kit's folder under the build's output, where overlordd's proxy reads `_overlord/<file>`. */
export const KIT_DIR = "artifact-kit";

const BRIDGE = fileURLToPath(new URL("src/features/artifacts/kit/bridge.ts", import.meta.url));

export function artifactKitPlugin(): Plugin {
  let outDir = "";
  return {
    apply: "build",
    async closeBundle() {
      const kit = join(outDir, KIT_DIR);
      mkdirSync(kit, { recursive: true });
      writeFileSync(join(kit, "theme.css"), kitCss());
      for (const font of fontFiles()) {
        copyFileSync(font.path, join(kit, font.name));
      }
      await build({
        build: {
          copyPublicDir: false,
          emptyOutDir: false,
          lib: { entry: BRIDGE, fileName: () => "bridge.js", formats: ["iife"], name: "overlordBridge" },
          outDir: kit,
        },
        configFile: false,
        logLevel: "warn",
      });
    },
    configResolved(config) {
      outDir = resolve(config.root, config.build.outDir);
    },
    name: "overlord-artifact-kit",
  };
}
```

- [x] **Step 2: Register it** — in `web/vite.config.ts`, add `import { artifactKitPlugin } from "./vite-plugin-artifact-kit.ts";` beside the pwa import, and append `artifactKitPlugin(),` after `pwaPlugin(),` in `plugins`. In `web/tsconfig.node.json`'s `include`, add `"vite-plugin-artifact-kit.ts"` after `"vite-plugin-pwa.ts"`.

- [x] **Step 3: Build and check the output**

Run: `bun run build` (from `web/`)
Expected: the build succeeds.

Run: `ls dist/artifact-kit && grep -c "overlord:selection" dist/artifact-kit/bridge.js && grep -c "artifact-kit" dist/sw.js`
Expected: the six files listed in Interfaces; `1` (or more) for the bridge; `0` for `sw.js` (the kit is not precached).

Run: `head -c 300 dist/artifact-kit/bridge.js`
Expected: starts with `(function` or `var overlordBridge=(function` — a classic script with no `import`/`export`.

- [x] **Step 4: Gate**

Run: `bun run typecheck && bun run lint`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add web/vite-plugin-artifact-kit.ts web/vite.config.ts web/tsconfig.node.json
git commit -m "build(web): write the artifact kit (theme, fonts, bridge) to dist/artifact-kit"
```

---
### Task 6: The browser's lavish protocol, the API wrapper and the frame

**Files:**
- Create: `web/src/features/artifacts/lavishProtocol.ts`, `web/src/features/artifacts/lavishProtocol.test.ts`
- Create: `web/src/features/artifacts/api.ts`
- Create: `web/src/features/artifacts/useArtifactFrame.ts`, `web/src/features/artifacts/useScheme.ts`
- Modify: `web/src/features/shell/changes.ts:34-71`, `web/src/features/shell/changes.test.ts`

**Interfaces:**
- Consumes: the generated client (Global Constraints), `SCHEME`, `type Scheme` (Task 4), `sdkQuery` (`web/src/api/query.ts:9`), `snapshotQuery` (`web/src/lib/snapshot.ts`), `useTheme` from `next-themes`.
- Produces:
  - `lavishProtocol.ts`: constants `DOCUMENT_META`, `ANNOTATION_MODE`, `SCROLL`, `SET_ANNOTATION_MODE`, `RESTORE_SCROLL`; `LAVISH_TYPES: readonly string[]`; `type FrameMessage` (`{type: "lavish:documentMeta", title?: string | null}` | `{type: "lavish:annotationMode", enabled: boolean}` | `{type: "lavish:scroll", x: number, y: number}`); `readFrameMessage(event: MessageEvent, frame: Window | null, token: string): FrameMessage | null`; `type ToFrame`; `postToFrame(frame: Window | null, message: ToFrame): void`; `frameToken(src: string): string`.
  - `api.ts`: `type ArtifactView`, `type ArtifactFrame`, `type ArtifactState`; `artifactsQuery(project: string, filter?: { session?: string; slug?: string })`; `artifactsKey(project: string)`; `frameKey(project: string, id: string)`; `frameArtifact(project, id, scheme): Promise<ArtifactFrame>`; `endArtifact(project, id): Promise<void>`; `invalidateArtifact(queryClient, project, id): Promise<void>`.
  - `useArtifactFrame(project: string, id: string, scheme: Scheme)`: `{ frame: ArtifactFrame | undefined; error: unknown; loading: boolean; retry: () => void }`.
  - `useScheme(): Scheme`.
  - Topic `artifact:<id>` invalidates `frameKey(project, id)`; `snapshot` also invalidates `artifactsKey(project)`.

- [x] **Step 1: Write the failing protocol test** — `web/src/features/artifacts/lavishProtocol.test.ts`:

```ts
import { afterEach, describe, expect, it, vi } from "vitest";
import { frameToken, postToFrame, readFrameMessage } from "./lavishProtocol";

const SRC = "/lavish/v/c4p/artifact/k3y/index.html?artifact_load_token=tok-2&artifact_revision=2&overlord_scheme=dark";

/** A frame in the page, and a message from `source` carrying `data`. */
function frame(): Window {
  const iframe = document.createElement("iframe");
  document.body.append(iframe);
  return iframe.contentWindow as Window;
}

function message(data: unknown, source: unknown): MessageEvent {
  const event = new MessageEvent("message", { data });
  Object.defineProperty(event, "source", { value: source });
  return event;
}

afterEach(() => {
  document.body.innerHTML = "";
});

describe("readFrameMessage", () => {
  it("reads the SDK's messages from the frame's window with the frame's load token", () => {
    const win = frame();
    expect(
      readFrameMessage(
        message({ artifact_load_token: "tok-2", title: "Billing", type: "lavish:documentMeta" }, win),
        win,
        "tok-2",
      ),
    ).toEqual({ artifact_load_token: "tok-2", title: "Billing", type: "lavish:documentMeta" });
    expect(
      readFrameMessage(message({ artifact_load_token: "tok-2", type: "lavish:scroll", x: 0, y: 340 }, win), win, "tok-2"),
    ).toMatchObject({ type: "lavish:scroll", y: 340 });
    expect(
      readFrameMessage(message({ artifact_load_token: "tok-2", enabled: true, type: "lavish:annotationMode" }, win), win, "tok-2"),
    ).toMatchObject({ enabled: true });
  });

  it("drops a message from another window, an older load, a malformed one and an unknown type", () => {
    const win = frame();
    const meta = { artifact_load_token: "tok-2", title: "x", type: "lavish:documentMeta" };
    expect(readFrameMessage(message(meta, window), win, "tok-2")).toBeNull();
    expect(readFrameMessage(message(meta, win), win, "tok-1")).toBeNull();
    expect(readFrameMessage(message(meta, win), null, "tok-2")).toBeNull();
    expect(readFrameMessage(message({ ...meta, artifact_load_token: undefined }, win), win, "tok-2")).toBeNull();
    expect(readFrameMessage(message({ artifact_load_token: "tok-2", type: "lavish:scroll", x: "0" }, win), win, "tok-2")).toBeNull();
    expect(readFrameMessage(message({ artifact_load_token: "tok-2", type: "lavish:endSession" }, win), win, "tok-2")).toBeNull();
    expect(readFrameMessage(message("lavish:documentMeta", win), win, "tok-2")).toBeNull();
  });
});

describe("postToFrame and frameToken", () => {
  it("posts to the frame's opaque origin with target *, and reads a src's load token", () => {
    const win = frame();
    const post = vi.spyOn(win, "postMessage");
    postToFrame(win, { enabled: false, type: "lavish:setAnnotationMode" });
    expect(post).toHaveBeenCalledWith({ enabled: false, type: "lavish:setAnnotationMode" }, "*");
    expect(frameToken(SRC)).toBe("tok-2");
    expect(frameToken("/lavish/v/c4p/artifact/k3y/index.html")).toBe("");
  });
});
```

- [x] **Step 2: Run it to see it fail**

Run: `bun run test src/features/artifacts/lavishProtocol.test.ts`
Expected: FAIL: cannot resolve `./lavishProtocol`.

- [x] **Step 3: Write `web/src/features/artifacts/lavishProtocol.ts`**

```ts
/**
 * The browser half of the lavish adapter (spec D10, §7): every lavish postMessage type the viewer reads or sends, and
 * how a message from an artifact frame is accepted. lavish-axi 0.1.100's SDK (`createArtifactSdk` in its `dist/cli.mjs`)
 * posts `{type, ...payload, artifact_load_token}` to its parent with target `*`; a message counts only when it comes
 * from the frame's own window and carries the load token of the frame's current `src`. No other module names a lavish
 * type; the bridge's own are `kit/messages.ts`'s.
 */
import { z } from "zod";
import type { SCHEME, Scheme } from "./kit/messages";

/** SDK → viewer: `{title?, icon?}`, what the page gave `window.lavish.setDocumentMeta`. */
export const DOCUMENT_META = "lavish:documentMeta";
/** SDK → viewer: `{enabled}`, posted once as the SDK starts. */
export const ANNOTATION_MODE = "lavish:annotationMode";
/** SDK → viewer: `{x, y}`, the page's scroll, at most once an animation frame. */
export const SCROLL = "lavish:scroll";
/** Viewer → SDK: `{enabled}`; false switches lavish's own annotation card and hover outline off. */
export const SET_ANNOTATION_MODE = "lavish:setAnnotationMode";
/** Viewer → SDK: `{x, y}`, scrolls the page there. */
export const RESTORE_SCROLL = "lavish:restoreScroll";

/** Every lavish type this module reads or sends. */
export const LAVISH_TYPES: readonly string[] = [
  ANNOTATION_MODE,
  DOCUMENT_META,
  RESTORE_SCROLL,
  SCROLL,
  SET_ANNOTATION_MODE,
];

const envelope = z.looseObject({ artifact_load_token: z.string(), type: z.string() });

const fromFrame = z.discriminatedUnion("type", [
  z.looseObject({ title: z.string().nullable().optional(), type: z.literal(DOCUMENT_META) }),
  z.looseObject({ enabled: z.boolean(), type: z.literal(ANNOTATION_MODE) }),
  z.looseObject({ type: z.literal(SCROLL), x: z.number(), y: z.number() }),
]);

/** A message of the frame's the viewer acts on. */
export type FrameMessage = z.infer<typeof fromFrame>;

/** `event` as a message of the frame `frame`, whose current load token is `token`; null for anything else. */
export function readFrameMessage(
  event: MessageEvent,
  frame: Window | null,
  token: string,
): FrameMessage | null {
  if (frame === null || event.source !== frame) {
    return null;
  }
  const head = envelope.safeParse(event.data);
  if (!head.success || head.data.artifact_load_token !== token) {
    return null;
  }
  const read = fromFrame.safeParse(event.data);
  return read.success ? read.data : null;
}

/** What the viewer posts to the frame: its scheme (to the bridge), and lavish's own controls. */
export type ToFrame =
  | { readonly scheme: Scheme; readonly type: typeof SCHEME }
  | { readonly enabled: boolean; readonly type: typeof SET_ANNOTATION_MODE }
  | { readonly type: typeof RESTORE_SCROLL; readonly x: number; readonly y: number };

/** Posts `message` to the frame's window: an opaque origin, so the target is `*`. */
export function postToFrame(frame: Window | null, message: ToFrame): void {
  frame?.postMessage(message, "*");
}

/** The load token a frame's `src` carries; empty when it carries none. */
export function frameToken(src: string): string {
  return new URL(src, "http://frame.invalid").searchParams.get("artifact_load_token") ?? "";
}
```

- [x] **Step 4: Run it**

Run: `bun run test src/features/artifacts/lavishProtocol.test.ts`
Expected: PASS.

- [x] **Step 5: Write `web/src/features/artifacts/api.ts`**

```ts
/**
 * overlordd's artifact routes (spec §2), over the generated client: the lists, a frame, the end. The names are
 * `openapi.json`'s, generated by `just web-gen`.
 */
import { type QueryClient, queryOptions } from "@tanstack/react-query";
import { sdkQuery } from "@/api/query";
import { getApiArtifactsQueryKey } from "@/client/@tanstack/react-query.gen";
import {
  getApiArtifacts,
  postApiArtifactsByIdEnd,
  postApiArtifactsByIdFrame,
} from "@/client/sdk.gen";
import type { ArtifactFrame, ArtifactView } from "@/client/types.gen";
import { snapshotQuery } from "@/lib/snapshot";
import type { Scheme } from "./kit/messages";

export type { ArtifactFrame, ArtifactView };
export type ArtifactState = ArtifactView["state"];

/** How long a list read stays fresh: `snapshot` (a publish, an end) and an end here make it stale sooner. */
const LIST_FRESH_MS = 30_000;

const readArtifacts = sdkQuery(getApiArtifacts, getApiArtifactsQueryKey);

/** `project`'s artifacts, newest first; one session's or one ticket's with `filter`. */
export function artifactsQuery(
  project: string,
  filter: { readonly session?: string; readonly slug?: string } = {},
) {
  return queryOptions({
    ...readArtifacts({ query: { project, ...filter } }),
    staleTime: LIST_FRESH_MS,
  });
}

/** Every artifact list of `project`, whatever its filter (a partial key). */
export function artifactsKey(project: string) {
  return getApiArtifactsQueryKey({ query: { project } });
}

/** The viewer's current frame of artifact `id`. */
export function frameKey(project: string, id: string) {
  return ["artifact-frame", project, id] as const;
}

/** A fresh frame of artifact `id`: its `src` (a new load token), revision, title and state. */
export async function frameArtifact(
  project: string,
  id: string,
  scheme: Scheme,
): Promise<ArtifactFrame> {
  const { data } = await postApiArtifactsByIdFrame({
    body: { scheme },
    path: { id },
    query: { project },
    throwOnError: true,
  });
  return data;
}

/** Ends the review of artifact `id`: lavish stops watching it and its Brief pin closes. */
export async function endArtifact(project: string, id: string): Promise<void> {
  await postApiArtifactsByIdEnd({ path: { id }, query: { project }, throwOnError: true });
}

/** What a change to artifact `id` makes stale: the lists, its frame, the Brief's pins. */
export async function invalidateArtifact(
  queryClient: QueryClient,
  project: string,
  id: string,
): Promise<void> {
  await Promise.all(
    [artifactsKey(project), frameKey(project, id), snapshotQuery(project).queryKey].map(
      (queryKey) => queryClient.invalidateQueries({ queryKey }),
    ),
  );
}
```

- [x] **Step 6: Write `web/src/features/artifacts/useScheme.ts`**

```ts
import { useTheme } from "next-themes";
import type { Scheme } from "./kit/messages";

/** The app's scheme as drawn now: next-themes' resolved theme, light until it is known. */
export function useScheme(): Scheme {
  return useTheme().resolvedTheme === "dark" ? "dark" : "light";
}
```

- [x] **Step 7: Write `web/src/features/artifacts/useArtifactFrame.ts`**

```ts
import { useQuery } from "@tanstack/react-query";
import { useEffect } from "react";
import { frameArtifact, frameKey } from "./api";
import type { Scheme } from "./kit/messages";

/**
 * How often a visible viewer frames an open artifact again: overlordd watches an artifact's file only while it was
 * framed in the last two minutes (`crates/overlord/src/lavish/watch.rs`).
 */
export const KEEP_ALIVE_MS = 60_000;

/**
 * Artifact `id`'s frame. The first frame shows; the change stream's `artifact:<id>` (the file changed) makes it stale
 * and the next one replaces it, a new `src`. While the artifact is open and the page visible, a frame is asked for every
 * `KEEP_ALIVE_MS` only to keep overlordd watching: its answer is not shown, since each frame is a new lavish load (a new
 * token and revision) whether or not the file changed. Closing the Artifacts tab drops the frame (`gcTime: 0`), so reopening
 * asks for a fresh one; a tab the dock merely hides stays mounted, and its frame stays kept alive.
 */
export function useArtifactFrame(project: string, id: string, scheme: Scheme) {
  const read = useQuery({
    gcTime: 0,
    queryFn: () => frameArtifact(project, id, scheme),
    queryKey: frameKey(project, id),
    retry: false,
    staleTime: Number.POSITIVE_INFINITY,
  });
  const open = read.data?.state === "open";
  useEffect(() => {
    if (!open) {
      return;
    }
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") {
        // A missed keep-alive costs nothing the next one does not make up.
        frameArtifact(project, id, scheme).catch(() => undefined);
      }
    }, KEEP_ALIVE_MS);
    return () => window.clearInterval(timer);
  }, [open, project, id, scheme]);
  return {
    error: read.error,
    frame: read.data,
    loading: read.isPending,
    retry: () => void read.refetch(),
  };
}
```

- [x] **Step 8: Write the failing topic test** — in `web/src/features/shell/changes.test.ts`, add `import { artifactsKey, frameKey } from "@/features/artifacts/api";`, change the first line of "maps a topic to its read's query…" to:

```ts
    expect(topicKeys(P, "snapshot")).toEqual([snapshotQuery(P).queryKey, artifactsKey(P)]);
```

and add before `coming-soon`:

```ts
    expect(topicKeys(P, "artifact:art-k3j9x2qd")).toEqual([frameKey(P, "art-k3j9x2qd")]);
```

- [x] **Step 9: Run it to see it fail**

Run: `bun run test src/features/shell/changes.test.ts`
Expected: FAIL: `snapshot` maps to one key, `artifact:` to none.

- [x] **Step 10: Map the topics** — in `web/src/features/shell/changes.ts`, add `import { artifactsKey, frameKey } from "@/features/artifacts/api";`, change the doc of `topicKeys` to "…A per-session topic is `status:<session>` or `titles:<session>`, an artifact's `artifact:<id>`: the name follows the first colon, and a session's may hold colons of its own.", and replace the colon branch and the `snapshot` case:

```ts
  if (colon !== -1) {
    const name = topic.slice(colon + 1);
    switch (topic.slice(0, colon)) {
      case "status":
        return [sessionStatusQuery(name, project).queryKey];
      case "titles":
        return [titlesKey(name, project)];
      case "artifact":
        return [frameKey(project, name)];
      default:
        return [];
    }
  }
  switch (topic) {
    case "snapshot":
      // A publish or an end moves the Brief's pins, the snapshot's: the artifact lists move with them.
      return [snapshotQuery(project).queryKey, artifactsKey(project)];
```

- [x] **Step 11: Run the tests and the gate**

Run: `bun run test src/features/shell/ src/features/artifacts/`
Expected: PASS.

Run: `bun run typecheck && bun run lint`
Expected: PASS.

- [x] **Step 12: Commit**

```bash
git add web/src/features/artifacts/lavishProtocol.ts web/src/features/artifacts/lavishProtocol.test.ts \
  web/src/features/artifacts/api.ts web/src/features/artifacts/useArtifactFrame.ts \
  web/src/features/artifacts/useScheme.ts web/src/features/shell/changes.ts web/src/features/shell/changes.test.ts
git commit -m "feat(web): the lavish protocol, the artifact API and frames that follow the change stream"
```

---
### Task 7: The panel in the dock's Artifacts tab

**Files:**
- Create: `web/src/features/artifacts/ArtifactFrameView.tsx`
- Create: `web/src/features/artifacts/ArtifactPanel.tsx`, `web/src/features/artifacts/ArtifactPanel.test.tsx`, `web/src/features/artifacts/ArtifactPanel.stories.tsx`
- Modify: `web/src/features/dock/tabs/ArtifactsTab.tsx` (dock PR 4's stub: its body becomes the panel)
- Modify: the dock's story or test for the stub's text, if dock PR 4 shipped one (point it at the panel, or delete it: it pinned the stub's contract)

**Interfaces:**
- Consumes: Task 6's `useArtifactFrame`, `artifactsQuery`, `endArtifact`, `invalidateArtifact`, `readFrameMessage`, `postToFrame`, `frameToken`, the lavish constants; Task 4's `SCHEME`; the dock's `DockRow` (Global Constraints).
- Produces:
  - `ArtifactFrameView({ frame, src, title, scheme, onMessage })`, `frame: RefObject<HTMLIFrameElement | null>`, `onMessage: (message: FrameMessage) => void` (stable). PR 4 extends its message handling and posts through the same `frame` ref.
  - `ArtifactPanel({ artifactId, project })`: the dock's contract. It renders `DockRow` first (facts: the title and a state chip; actions: End review while the review is open), a banner once the review ended, then the frame. PR 4 adds Cite element to the row's actions.

- [x] **Step 1: Write the failing panel test** — `web/src/features/artifacts/ArtifactPanel.test.tsx`:

```tsx
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ReactNode } from "react";
import { describe, expect, it, vi } from "vitest";
import { invalidateTopics } from "@/features/shell/changes";
import { type Call, serve } from "@/test/fakeOverlordd";
import { ArtifactPanel } from "./ArtifactPanel";

const PROJECT = "/test/workspace";
const ID = "art-k3j9x2qd";
const SANDBOX = "allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads";

function frameOf(n: number, state = "open") {
  return {
    revision: n,
    src: `/lavish/v/c4p/artifact/k3y/index.html?artifact_load_token=tok-${n}&artifact_revision=${n}&overlord_scheme=light`,
    state,
    title: "Billing options",
  };
}

function viewOf(state = "open") {
  return {
    createdTs: 1_800_000_000,
    endedTs: state === "open" ? null : 1_800_000_100,
    file: "/w/.lavish/billing/index.html",
    id: ID,
    session: "Ann",
    slug: "billing",
    state,
    title: "Billing options",
    updatedTs: 1_800_000_000,
  };
}

let calls: Call[] = [];
let frames = 0;

function routes(state = "open", failFirst = false) {
  frames = 0;
  calls = serve({
    "GET /api/artifacts": () => [viewOf(state)],
    "POST /api/artifacts/:id/end": () => viewOf("ended"),
    "POST /api/artifacts/:id/frame": () => {
      frames += 1;
      return failFirst && frames === 1
        ? Response.json({ error: "lavish is not answering" }, { status: 502 })
        : frameOf(frames, state);
    },
  });
}

/** The panel as the dock's tab body draws it; `around` stands in for the dock's own ancestors. */
function renderPanel(around: (panel: ReactNode) => ReactNode = (panel) => panel): QueryClient {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  render(
    <QueryClientProvider client={queryClient}>
      {around(<ArtifactPanel artifactId={ID} project={PROJECT} />)}
    </QueryClientProvider>,
  );
  return queryClient;
}

/** A message the frame's page posts, from its window. */
function fromFrame(frame: HTMLIFrameElement, data: unknown): void {
  const event = new MessageEvent("message", { data });
  Object.defineProperty(event, "source", { value: frame.contentWindow });
  window.dispatchEvent(event);
}

const frameEl = () => screen.findByTitle<HTMLIFrameElement>("Artifact: Billing options");

describe("ArtifactPanel", () => {
  it("frames the artifact in a sandbox that never shares the app's origin", async () => {
    routes();
    renderPanel();
    const frame = await frameEl();
    expect(frame.getAttribute("sandbox")).toBe(SANDBOX);
    expect(frame.getAttribute("sandbox")).not.toContain("allow-same-origin");
    expect(frame.getAttribute("referrerpolicy")).toBe("no-referrer");
    expect(frame.getAttribute("src")).toBe(frameOf(1).src);
    expect(calls.find((c) => c.path === `/api/artifacts/${ID}/frame`)?.body).toEqual({ scheme: "light" });
    expect(screen.getByText("Billing options")).toBeInTheDocument();
    expect(screen.getByText("open")).toBeInTheDocument();
  });

  it("tells the page its scheme and turns lavish's own card off once loaded", async () => {
    routes();
    renderPanel();
    const frame = await frameEl();
    const post = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fireEvent.load(frame);
    expect(post).toHaveBeenCalledWith({ scheme: "light", type: "overlord:scheme" }, "*");
    expect(post).toHaveBeenCalledWith({ enabled: false, type: "lavish:setAnnotationMode" }, "*");
    expect(post).not.toHaveBeenCalledWith(expect.objectContaining({ type: "lavish:restoreScroll" }), "*");
  });

  it("takes the title the page sets, from the current load only", async () => {
    routes();
    renderPanel();
    const frame = await frameEl();
    fromFrame(frame, { artifact_load_token: "tok-0", title: "Stale", type: "lavish:documentMeta" });
    fromFrame(frame, { artifact_load_token: "tok-1", title: "Billing, v2", type: "lavish:documentMeta" });
    expect(await screen.findByText("Billing, v2")).toBeInTheDocument();
    expect(screen.queryByText("Stale")).toBeNull();
  });

  it("swaps in a new frame when the file changes, and puts the page back where it was scrolled", async () => {
    routes();
    const queryClient = renderPanel();
    const frame = await frameEl();
    fireEvent.load(frame);
    fromFrame(frame, { artifact_load_token: "tok-1", type: "lavish:scroll", x: 0, y: 340 });
    await invalidateTopics(queryClient, PROJECT, [`artifact:${ID}`]);
    await waitFor(() => expect(frame.getAttribute("src")).toBe(frameOf(2).src));
    const post = vi.spyOn(frame.contentWindow as Window, "postMessage");
    fireEvent.load(frame);
    expect(post).toHaveBeenCalledWith({ type: "lavish:restoreScroll", x: 0, y: 340 }, "*");
  });

  it("says why a frame failed, and frames again on Try again", async () => {
    routes("open", true);
    renderPanel();
    expect(await screen.findByText("This artifact can't be shown: lavish is not answering")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await frameEl()).toBeInTheDocument();
  });

  it("shows an ended review read-only, without End review", async () => {
    routes("ended");
    renderPanel();
    expect(await screen.findByText(/This review has ended/u)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "End review" })).toBeNull();
  });

  it("ends an open review", async () => {
    routes();
    renderPanel();
    await frameEl();
    await userEvent.click(screen.getByRole("button", { name: "End review" }));
    await waitFor(() =>
      expect(calls.some((c) => c.method === "POST" && c.path === `/api/artifacts/${ID}/end`)).toBe(true),
    );
  });

  it("leaves Escape to the dock", async () => {
    routes();
    const dock = vi.fn();
    renderPanel((panel) => <div onKeyDown={dock}>{panel}</div>);
    fireEvent.keyDown(await frameEl(), { key: "Escape" });
    expect(dock).toHaveBeenCalledOnce();
  });
});
```

The fake answers' fields are camelCase as `ArtifactView`'s are (Global Constraints); the generated sdk validates every answer with zod, so a field PR 2 named differently fails here first. The dock's own tests cover the tab strip, close, full screen and the sheet; none is repeated here.

- [x] **Step 2: Run it to see it fail**

Run: `bun run test src/features/artifacts/ArtifactPanel.test.tsx`
Expected: FAIL: cannot resolve `./ArtifactPanel`.

- [x] **Step 3: Write `web/src/features/artifacts/ArtifactFrameView.tsx`**

```tsx
import { type RefObject, useEffect, useRef } from "react";
import { SCHEME, type Scheme } from "./kit/messages";
import {
  ANNOTATION_MODE,
  type FrameMessage,
  frameToken,
  postToFrame,
  RESTORE_SCROLL,
  readFrameMessage,
  SCROLL,
  SET_ANNOTATION_MODE,
} from "./lavishProtocol";

/** The frame's sandbox (spec D5): scripts, forms, popups and downloads; never `allow-same-origin`. */
const SANDBOX =
  "allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads";

/**
 * The artifact's page in a sandboxed frame: an opaque origin, so it reads nothing of the app. On each load it tells the
 * page the scheme and switches lavish's own annotation card off (again when the SDK announces itself), and after the
 * first load (a reload: the file changed) puts the page back where the user had scrolled it. A message of the page's
 * passes `readFrameMessage`'s checks before `onMessage` hears it.
 */
export function ArtifactFrameView({
  frame,
  src,
  title,
  scheme,
  onMessage,
}: {
  readonly frame: RefObject<HTMLIFrameElement | null>;
  readonly src: string;
  readonly title: string;
  readonly scheme: Scheme;
  /** Stable across renders (a `useCallback`): the listener is set again when it changes. */
  readonly onMessage: (message: FrameMessage) => void;
}) {
  const scroll = useRef({ x: 0, y: 0 });
  const loads = useRef(0);
  const token = frameToken(src);
  useEffect(() => {
    const listen = (event: MessageEvent): void => {
      const win = frame.current?.contentWindow ?? null;
      const message = readFrameMessage(event, win, token);
      if (message === null) {
        return;
      }
      if (message.type === SCROLL) {
        scroll.current = { x: message.x, y: message.y };
      } else if (message.type === ANNOTATION_MODE && message.enabled) {
        postToFrame(win, { enabled: false, type: SET_ANNOTATION_MODE });
      }
      onMessage(message);
    };
    window.addEventListener("message", listen);
    return () => window.removeEventListener("message", listen);
  }, [frame, token, onMessage]);
  useEffect(() => {
    postToFrame(frame.current?.contentWindow ?? null, { scheme, type: SCHEME });
  }, [frame, scheme]);
  const loaded = (): void => {
    const win = frame.current?.contentWindow ?? null;
    postToFrame(win, { scheme, type: SCHEME });
    postToFrame(win, { enabled: false, type: SET_ANNOTATION_MODE });
    if (loads.current > 0) {
      postToFrame(win, { ...scroll.current, type: RESTORE_SCROLL });
    }
    loads.current += 1;
  };
  return (
    <iframe
      className="min-h-0 w-full flex-1 border-0 bg-card"
      onLoad={loaded}
      ref={frame}
      referrerPolicy="no-referrer"
      sandbox={SANDBOX}
      src={src}
      title={title}
    />
  );
}
```

- [x] **Step 4: Write `web/src/features/artifacts/ArtifactPanel.tsx`**

```tsx
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { RotateCwIcon } from "lucide-react";
import { useCallback, useRef, useState } from "react";
import { messageOf } from "@/api/errors";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { DockRow } from "@/features/dock/DockRow";
import { toastError } from "@/lib/toast";
import { type ArtifactState, artifactsQuery, endArtifact, invalidateArtifact } from "./api";
import { ArtifactFrameView } from "./ArtifactFrameView";
import { DOCUMENT_META, type FrameMessage } from "./lavishProtocol";
import { useArtifactFrame } from "./useArtifactFrame";
import { useScheme } from "./useScheme";

const STATE_BADGE = {
  archived: "outline",
  ended: "secondary",
  open: "ok",
} as const satisfies Record<ArtifactState, "ok" | "secondary" | "outline">;

/** What a closed artifact's banner says: it still opens, read-only. */
const CLOSED_WORDS = {
  archived: "This artifact is archived: its page as it was when the ticket closed. It takes no more feedback.",
  ended: "This review has ended. The page stays readable; it takes no more feedback.",
} as const satisfies Record<Exclude<ArtifactState, "open">, string>;

/**
 * An artifact a session published (spec §4), as the body of the right dock's Artifacts tab: the dock's `DockRow` (the
 * title and state chip, End review while the review is open), a banner once it ended, then the page in its sandboxed
 * frame. Loading and a failed frame each say so. The dock draws everything around it: the tab, its close, full screen,
 * Escape and the focus.
 */
export function ArtifactPanel({
  artifactId,
  project,
}: {
  readonly artifactId: string;
  readonly project: string;
}) {
  const queryClient = useQueryClient();
  const scheme = useScheme();
  const view = useArtifactFrame(project, artifactId, scheme);
  const artifact = useQuery(artifactsQuery(project)).data?.find((a) => a.id === artifactId);
  const frame = useRef<HTMLIFrameElement | null>(null);
  /** The title the page gave `window.lavish.setDocumentMeta`; null for its own. */
  const [named, setNamed] = useState<string | null>(null);
  const onMessage = useCallback((message: FrameMessage) => {
    if (message.type === DOCUMENT_META) {
      setNamed(message.title ?? null);
    }
  }, []);
  const end = useMutation({
    mutationFn: () => endArtifact(project, artifactId),
    onError: (thrown) => toastError(`The review couldn't be ended: ${messageOf(thrown)}`),
    onSettled: () => invalidateArtifact(queryClient, project, artifactId),
  });
  const state = artifact?.state ?? view.frame?.state ?? null;
  const title = named ?? view.frame?.title ?? artifact?.title ?? artifactId;
  return (
    <div className="flex h-full min-w-0 flex-col bg-card text-card-foreground">
      <DockRow
        actions={
          state === "open" ? (
            <Button disabled={end.isPending} onClick={() => end.mutate()} size="sm" variant="ghost">
              End review
            </Button>
          ) : null
        }
        facts={
          <>
            <span className="min-w-0 truncate font-medium text-foreground" title={title}>
              {title}
            </span>
            {state === null ? null : <Badge variant={STATE_BADGE[state]}>{state}</Badge>}
          </>
        }
      />
      {state === "ended" || state === "archived" ? (
        <p className="shrink-0 border-border-faint border-b bg-muted px-4 py-1.5 text-muted-foreground text-xs" role="status">
          {CLOSED_WORDS[state]}
        </p>
      ) : null}
      {view.error !== null ? (
        <div className="flex flex-col items-start gap-2 p-4 text-sm">
          <p className="text-destructive">This artifact can't be shown: {messageOf(view.error)}</p>
          <Button onClick={view.retry} size="sm" variant="outline">
            <RotateCwIcon aria-hidden="true" />
            Try again
          </Button>
        </div>
      ) : null}
      {view.error === null && view.frame === undefined ? (
        <p className="p-4 text-muted-foreground text-sm" role="status">
          Opening the artifact…
        </p>
      ) : null}
      {view.frame === undefined ? null : (
        <ArtifactFrameView
          frame={frame}
          onMessage={onMessage}
          scheme={scheme}
          src={view.frame.src}
          title={`Artifact: ${title}`}
        />
      )}
    </div>
  );
}
```

Note the iframe's `title` follows `title`: the tests find it by `Artifact: Billing options`, the frame's title at first. `DockRow` is a plain component of the dock (Global Constraints); if it needs the dock's provider to render, wrap `renderPanel`'s tree in `DockProvider` (same for the story).

- [x] **Step 5: Run the panel test**

Run: `bun run test src/features/artifacts/ArtifactPanel.test.tsx`
Expected: PASS.

- [x] **Step 6: Mount it in the dock** — in `web/src/features/dock/tabs/ArtifactsTab.tsx` (dock PR 4's stub: a `DockRow` and a quiet line), replace the stub's body with the contract's element, keeping what the stub already reads the id and the project from (the store's `artifact`, the dock's project):

```tsx
import { ArtifactPanel } from "@/features/artifacts/ArtifactPanel";

// … the stub's own reads of `artifact` (an id, never null here) and `project` …
  return <ArtifactPanel artifactId={artifact} key={artifact} project={project} />;
```

`key={artifact}`: `openArtifact` replaces the open artifact, and a frame, a scroll and a typed comment belong to one artifact. Delete the stub's own row, line and imports. If dock PR 4 left a story or a test pinned to the stub's text, point it at the panel (the story needs the `parameters.api` of Step 7) or delete it.

- [x] **Step 7: A story** — `web/src/features/artifacts/ArtifactPanel.stories.tsx` (the stories-coverage test binds only `components/ui`; this keeps the feature's states browsable like the dock's own stories). Every story's overlordd is `parameters.api` (`.storybook/app.tsx`'s `withApp` points the generated client's fetch at it and gives the story its query cache); a stub of `globalThis.fetch` would never reach the generated client:

```tsx
import type { Decorator, Meta, StoryObj } from "@storybook/react-vite";
import { expect, within } from "storybook/test";
import { ArtifactPanel } from "./ArtifactPanel";

const ID = "art-k3j9x2qd";

/** What overlordd answers for the artifact: its list row and its frame (`about:blank`: Storybook runs no lavish). */
function served(state: "open" | "ended") {
  return {
    "GET /api/artifacts": [
      {
        createdTs: 1_800_000_000,
        endedTs: state === "open" ? null : 1_800_000_100,
        file: "/Users/dev/w/.lavish/demo/index.html",
        id: ID,
        session: "Ann",
        slug: "billing",
        state,
        title: "Billing options",
        updatedTs: 1_800_000_000,
      },
    ],
    [`POST /api/artifacts/${ID}/frame`]: {
      revision: 1,
      src: "about:blank",
      state,
      title: "Billing options",
    },
  };
}

/** A tab body's box: the dock's default column (384px) is the narrowest it is drawn in, a sheet on a tablet 30rem. */
const column: Decorator = (Story) => (
  <div className="h-[36rem] w-96 border">
    <Story />
  </div>
);

const meta = {
  args: { artifactId: ID, project: "/test/workspace" },
  component: ArtifactPanel,
  decorators: [column],
  parameters: { api: served("open"), docs: { story: { inline: false } }, layout: "fullscreen" },
  title: "Features/Artifacts/ArtifactPanel",
} satisfies Meta<typeof ArtifactPanel>;

export default meta;
type Story = StoryObj<typeof meta>;

export const Open: Story = {
  play: async ({ canvasElement }) => {
    const panel = within(canvasElement);
    await expect(await panel.findByRole("button", { name: "End review" })).toBeInTheDocument();
  },
};

export const Ended: Story = {
  parameters: { api: served("ended") },
  play: async ({ canvasElement }) => {
    await expect(await within(canvasElement).findByText(/This review has ended/u)).toBeInTheDocument();
  },
};

export const Failed: Story = {
  parameters: {
    api: {
      ...served("open"),
      [`POST /api/artifacts/${ID}/frame`]: {
        body: { error: "lavish is not answering" },
        status: 502,
      },
    },
  },
  play: async ({ canvasElement }) => {
    await expect(
      await within(canvasElement).findByText("This artifact can't be shown: lavish is not answering"),
    ).toBeInTheDocument();
  },
};
```

- [x] **Step 8: Run the tests and the gate**

Run: `bun run test src/features/artifacts/ src/features/dock/`
Expected: PASS.

Run: `bun run typecheck && bun run lint`
Expected: PASS.

- [x] **Step 9: Commit**

```bash
git add web/src/features/artifacts/ web/src/features/dock/tabs/ArtifactsTab.tsx
git commit -m "feat(web): the artifact viewer as the right dock's Artifacts tab"
```

---
### Task 8: The Brief pin and the ticket's "Artifacts" row

**Files:**
- Create: `web/src/features/artifacts/pins.ts`, `web/src/features/artifacts/pins.test.ts`
- Modify: `web/src/features/brief/lists.ts:22-32`, `web/src/features/brief/lists.test.ts:42-57`
- Modify: `web/src/features/brief/Pinned.tsx`, `web/src/features/brief/Brief.test.tsx`
- Modify: `web/src/features/inbox/Pins.tsx:14`
- Modify: `web/src/features/sessions/TicketPanel.tsx`, `web/src/features/sessions/sessions.test.tsx`

**Interfaces:**
- Consumes: `artifactsQuery`, `ArtifactView` (Task 6); `useDock`'s `openArtifact(id)` (Global Constraints); `usePanel` (`project`).
- Produces: `artifactOfPin(pin: { readonly source: string | null }): string | null` (pins.ts). A pin row and a ticket row open their artifact with `openArtifact(id)`: the Artifacts tab, on whatever page the dock sits on, in the same tab of the sheet on a narrow screen. PR 4's chips call the same `openArtifact`.

- [x] **Step 1: Write the failing tests** — `web/src/features/artifacts/pins.test.ts`:

```ts
import { describe, expect, it } from "vitest";
import { artifactOfPin } from "./pins";

describe("artifactOfPin", () => {
  it("reads the artifact a pin stands for from its source, and none for any other pin", () => {
    expect(artifactOfPin({ source: "artifact:art-k3j9x2qd" })).toBe("art-k3j9x2qd");
    expect(artifactOfPin({ source: "upgrade" })).toBeNull();
    expect(artifactOfPin({ source: null })).toBeNull();
  });
});
```

In `web/src/features/brief/lists.test.ts`, add to the "puts the most urgent level first…" case's `pins` an artifact pin and expect it kept:

```ts
      { ...pin("art", "NONE", "2027-01-15T09:45:00Z"), source: "artifact:art-k3j9x2qd" },
```

and change its expectation to `["high", "art", "doc", "new", "old", "odd"]`; rename the first case to "keeps the main session's notes and documents and the artifacts' pins, never another job's pin".

- [x] **Step 2: Run them to see them fail**

Run: `bun run test src/features/artifacts/pins.test.ts src/features/brief/lists.test.ts`
Expected: FAIL: cannot resolve `./pins`; `mainPins` drops the artifact pin.

- [x] **Step 3: Write `web/src/features/artifacts/pins.ts`**

```ts
/** The `source` a published artifact's Brief pin carries, `artifact:<id>` (spec §2). */
const PIN_SOURCE = "artifact:";

/** The artifact a pin stands for; null for any other pin. */
export function artifactOfPin(pin: { readonly source: string | null }): string | null {
  return pin.source?.startsWith(PIN_SOURCE) === true ? pin.source.slice(PIN_SOURCE.length) : null;
}
```

- [x] **Step 4: Keep artifact pins in the Brief, out of the Inbox** — in `web/src/features/brief/lists.ts`, add `import { artifactOfPin } from "@/features/artifacts/pins";`, and in `mainPins`:

```ts
/**
 * The main session's open pins, notes and documents in one list, with the pins of published artifacts: the most urgent
 * level first, then the newest. Another workspace job's pin stays in the Inbox.
 */
export function mainPins(pins: readonly Pin[]): Pin[] {
  return pins
    .filter((p) => p.source === null || artifactOfPin(p) !== null)
```

In `web/src/features/inbox/Pins.tsx` line 14 (with the same import):

```ts
  const pins = all.filter((pin) => pin.source !== null && artifactOfPin(pin) === null);
```

In `web/src/lib/snapshot.ts`, the doc of `pinSchema` (`:209-213`) says a `source` names the workspace job that wrote the pin; add "or `artifact:<id>`, the pin of a published artifact (`features/artifacts/pins.ts`), which the Brief lists".

- [x] **Step 5: The pin row** — in `web/src/features/brief/Pinned.tsx` (the Brief tab's body since dock PR 1; the file keeps its name and its `usePanel` context):

Add imports: `LayoutPanelTopIcon` to the lucide list; `import { useQuery } from "@tanstack/react-query";`, `import { artifactsQuery } from "@/features/artifacts/api";`, `import { artifactOfPin } from "@/features/artifacts/pins";`, `import { useDock } from "@/features/dock/store";`.

Add, after `DocRow`:

```tsx
/** A pin's place in the kind filter: an artifact's pin counts with the documents. */
function kindOf(pin: Pin): Pin["kind"] {
  return artifactOfPin(pin) === null ? pin.kind : "doc";
}

/**
 * A published artifact (spec §2): its title, its state and when it was pinned; the row opens it in the dock's Artifacts
 * tab, beside the Brief. Ending the artifact closes the pin; its check ends the pin alone.
 */
function ArtifactRow({ pin, now, id }: { readonly pin: Pin; readonly now: number; readonly id: string }) {
  const { project } = usePanel();
  const openArtifact = useDock((dock) => dock.openArtifact);
  const artifacts = useQuery(artifactsQuery(project)).data;
  const artifact = artifacts?.find((a) => a.id === id);
  return (
    <AnimatedItem as="li" className="flex items-start gap-2 py-2" itemKey={String(pin.id)}>
      <button
        className={`-m-1 flex min-w-0 flex-1 gap-2 p-1 text-left hover:bg-muted ${ROW_FOCUS}`}
        onClick={() => openArtifact(id)}
        type="button"
      >
        <LayoutPanelTopIcon aria-hidden="true" className="mt-0.5 size-4 shrink-0 text-subtle-foreground" />
        <span className="sr-only">Artifact: </span>
        <span className="flex min-w-0 flex-1 flex-col gap-1">
          <span className="text-sm font-medium break-words">{pin.text}</span>
          <span className={META}>
            <span aria-hidden="true">Artifact</span>
            {artifacts === undefined ? null : (
              <>
                <span aria-hidden="true">·</span>
                <span>{artifact === undefined ? "no longer available" : artifact.state}</span>
              </>
            )}
            <span aria-hidden="true">·</span>
            <span className="tabular-nums">pinned {ago(pin.created, now)}</span>
          </span>
        </span>
      </button>
      <MarkDone pin={pin} />
    </AnimatedItem>
  );
}
```

In `Pinned`, count and filter by `kindOf`:

```ts
  for (const pin of pins) {
    count[kindOf(pin)] += 1;
  }
```

```ts
  const rows = shown === "all" ? pins : pins.filter((p) => kindOf(p) === shown);
```

and the rows:

```tsx
        {rows.map((pin) => {
          const artifact = artifactOfPin(pin);
          if (artifact !== null) {
            return <ArtifactRow id={artifact} key={pin.id} now={now} pin={pin} />;
          }
          return pin.kind === "doc" ? (
            <DocRow key={pin.id} now={now} onFile={onFile} pin={pin} />
          ) : (
            <NoteRow key={pin.id} now={now} pin={pin} />
          );
        })}
```

Update `Pinned`'s doc: "…A note says how it ends; a document opens in the Files tab; a published artifact opens in the Artifacts tab."

- [x] **Step 6: The Brief test** — in `web/src/features/brief/Brief.test.tsx`, add to `beforeEach`'s `serve` table:

```ts
    "GET /api/artifacts": () => [
      {
        createdTs: 1_800_000_000,
        endedTs: null,
        file: "/w/.lavish/billing/index.html",
        id: "art-k3j9x2qd",
        session: "Ann",
        slug: "billing",
        state: "open",
        title: "Billing options",
        updatedTs: 1_800_000_000,
      },
    ],
```

`renderBrief` renders the Brief inside the dock's `DockProvider project={PROJECT}` (and the router wrapper the dock's tests use; dock PR 1's `Brief.test.tsx` may already have both: reuse them) with this probe beside it, which reads the store the way the dock does:

```tsx
function Opened() {
  const artifact = useDock((dock) => dock.artifact);
  const active = useDock((dock) => dock.active);
  return <output data-testid="opened">{artifact === null ? "nothing" : `${artifact} in ${active}`}</output>;
}
```

and a case in the Keep in mind `describe` (beside "lists many pins, every one"):

```tsx
  it("lists a published artifact's pin, opening it in the dock's Artifacts tab", async () => {
    snapshot = withPins([
      { ...NOTE, id: "A1", kind: "note", source: "artifact:art-k3j9x2qd", text: "Billing options" },
    ]);
    renderBrief();
    const found = await row("Billing options");
    expect(await within(found).findByText("open")).toBeTruthy();
    expect(screen.getByTestId("opened").textContent).toBe("nothing");
    await userEvent.click(within(found).getByRole("button", { name: /Billing options/u }));
    expect(screen.getByTestId("opened").textContent).toBe("art-k3j9x2qd in artifacts");
  });
```

(`withPins` appends the fixture's job pin, which stays out: the existing assertions keep holding.)

- [x] **Step 7: The ticket's row** — in `web/src/features/sessions/TicketPanel.tsx`, add imports `import { useQuery } from "@tanstack/react-query";`, `import { Badge } from "@/components/ui/badge";`, `import { artifactsQuery } from "@/features/artifacts/api";`, `import { useDock } from "@/features/dock/store";`, and before `TicketPanel`:

```tsx
/** The ticket's artifacts (spec §2), newest first, each with its state; each opens in the dock's Artifacts tab. */
function TicketArtifacts({ slug }: { readonly slug: string }) {
  const { project } = usePanel();
  const openArtifact = useDock((dock) => dock.openArtifact);
  const artifacts = useQuery(artifactsQuery(project, { slug })).data;
  if (artifacts === undefined || artifacts.length === 0) {
    return null;
  }
  return (
    <Fact label="Artifacts">
      <ul className="flex min-w-0 flex-col gap-1">
        {artifacts.map((artifact) => (
          <li className="flex min-w-0 items-center gap-2" key={artifact.id}>
            <button
              className="min-w-0 truncate rounded-sm text-left font-medium text-primary underline-offset-2 hover:underline focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none"
              onClick={() => openArtifact(artifact.id)}
              type="button"
            >
              {artifact.title}
            </button>
            <Badge variant={artifact.state === "open" ? "ok" : "secondary"}>{artifact.state}</Badge>
          </li>
        ))}
      </ul>
    </Fact>
  );
}
```

and render `<TicketArtifacts slug={s.slug} />` inside the `<dl>`, after the `Summary` fact. Add "its artifacts" to the module doc's list.

- [x] **Step 8: The ticket test** — in `web/src/features/sessions/sessions.test.tsx`, add a module-level `let artifacts: unknown[] = [];`, reset it to `[]` in `beforeEach`, add `"GET /api/artifacts": () => artifacts,` to the `serve` table, wrap `renderPanel`'s tree in the dock's `DockProvider project={PROJECT}` (with the router wrapper the dock's tests use) with the same `Opened` probe as Step 6 beside it, and add a case after "opens a ticket's panel on a row click…":

```tsx
  it("lists a ticket's artifacts on its panel, each opening in the dock's Artifacts tab", async () => {
    artifacts = [
      {
        createdTs: 1_800_000_000,
        endedTs: null,
        file: "/w/.lavish/billing/index.html",
        id: "art-k3j9x2qd",
        session: "Ann",
        slug: "fix-login",
        state: "open",
        title: "Login redirect options",
        updatedTs: 1_800_000_000,
      },
    ];
    renderPanel();
    await userEvent.click(within(table()).getByText("Fix the login redirect"));
    await userEvent.click(await screen.findByRole("button", { name: "Login redirect options" }));
    expect(screen.getByTestId("opened").textContent).toBe("art-k3j9x2qd in artifacts");
    expect(calls.find((c) => c.path === "/api/artifacts")?.query).toMatchObject({ slug: "fix-login" });
  });
```

The button is found from `screen`, not from a container: the ticket's content sits in `SidePanel` before dock PR 3 and in the dock's Ticket body after it; the test holds either way.

- [x] **Step 9: Run the suite** — the new read (`GET /api/artifacts`) is made only by an artifact pin's row and by an open ticket panel; a test that opens a ticket panel without routing it fails with "requests no fakeOverlordd route answered: GET /api/artifacts…". Besides `sessions.test.tsx` (routed in Step 8), `web/src/routes/-panel-pages.test.tsx` opens panels from `?task=`: add `"GET /api/artifacts": () => []` to its `beforeEach` table (it renders the shell, so `DockProvider` is already there). In `web/src/features/sessions/SessionsPage.stories.tsx`, the stories that open a panel (`TicketPanelOpen`, `ParkedTicketPanel`, `TicketPanelOpenOnAPhone`) get a 404 and draw no row; give `TicketPanelOpen` a `parameters.api` entry for `"GET /api/artifacts"` (one open artifact of Ann's on `fix-login`) so its "Artifacts" row is browsable, and the dock decorator the dock's own stories use if a story throws for a missing `DockProvider`.

Run: `bun run test`
Expected: PASS (after adding the route where the unmatched-request guard names it).

Run: `bun run typecheck && bun run lint`
Expected: PASS.

- [x] **Step 10: Commit**

```bash
git add web/src/features/artifacts/pins.ts web/src/features/artifacts/pins.test.ts \
  web/src/features/brief/ web/src/features/inbox/Pins.tsx \
  web/src/features/sessions/TicketPanel.tsx web/src/features/sessions/sessions.test.tsx \
  web/src/features/sessions/SessionsPage.stories.tsx web/src/lib/snapshot.ts web/src/routes/
git commit -m "feat(web): open an artifact from its Brief pin and from its ticket's panel"
```

---
### Task 9: `just web-fake artifact`, its Playwright checks and the PR's screenshots

**Files:**
- Create: `web/e2e/fake/artifact-fixture.ts`, `web/e2e/fake/scenarios/artifact.ts`, `web/e2e/fake/artifact-shots.ts`
- Modify: `web/e2e/fake/names.ts` (`SCENARIO_NAMES`), `web/e2e/fake/scenarios/index.ts` (`SCENARIOS`), `README.md:753` (the scenarios table)
- Modify: `web/e2e/scenarios.spec.ts` (the artifact scenario's checks)

**Interfaces:**
- Consumes: `kitCss`, `fontFiles` (Task 3), `bridge.ts` (Task 4), the `artifacts` table (PR 2), `Kit` (`web/e2e/fake/kit.ts`), `Seeded.intercept` (`web/e2e/fake/scenario.ts:9`).
- Produces: scenario `artifact`: Ann's artifact `art-demo0001` ("Billing options") on ticket `billing-options`, pinned in the Brief; `artifactIntercept(request, state)` answering its frame route and its `/lavish/v/fakecap/…` paths as PR 2's proxy would, with the kit injected. PR 4 extends the fixture's page and stand-in SDK.

The fake stack runs the real `overlord daemon` but no lavish server, so the scenario stands in for the frame route and the proxy through the harness's intercept (the harness's documented stand-in for a source the stack cannot reach). The reload path (Task 1's topic, Task 6's invalidation) is covered by unit tests, not here: the intercepted frame never reaches overlordd's watch.

- [x] **Step 1: Write `web/e2e/fake/artifact-fixture.ts`**

```ts
/**
 * What overlordd's lavish routes answer for one artifact, as the `artifact` scenario stands them in (a fake stack runs
 * no lavish server): `POST /api/artifacts/<id>/frame` gives a frame of the seeded artifact, and `/lavish/v/<cap>/…`
 * serves its page with the tags overlordd's proxy injects (lavish's SDK, then the Overlord kit), a stand-in for lavish's
 * SDK that posts its messages the way lavish-axi 0.1.100's does, and the kit itself (`scripts/artifact-kit.ts`, the
 * bridge built by Bun). The headers are the proxy's (spec §3).
 */
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { fontFiles, kitCss } from "../../scripts/artifact-kit.ts";

export const ARTIFACT = "art-demo0001";
export const TITLE = "Billing options";
const CAP = "fakecap";
const KEY = "fakekey";
const BASE = `/lavish/v/${CAP}`;
const CSP =
  "sandbox allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads; frame-ancestors 'self'";
const BRIDGE = join(import.meta.dir, "../../src/features/artifacts/kit/bridge.ts");

/** lavish's SDK as far as the viewer hears it: its token from its own URL, its messages, its controls. */
const SDK = `(() => {
  const token = new URL(document.currentScript.src).searchParams.get("artifact_load_token") || "";
  const post = (type, payload = {}) => parent.postMessage({ type, ...payload, artifact_load_token: token }, "*");
  window.lavish = {
    queuePrompt: (prompt, options = {}) => post("lavish:queuePrompt", { prompt: {
      prompt: String(prompt) + (options.data ? "\\n\\nContext data:\\n" + JSON.stringify(options.data, null, 2) : ""),
      selector: options.selector || "form", tag: options.tag || "form", text: options.text || "", uid: "" } }),
    sendQueuedPrompts: () => post("lavish:sendQueuedPrompts"),
    setDocumentMeta: (meta) => post("lavish:documentMeta", { title: meta.title }),
  };
  addEventListener("message", (event) => {
    if (event.source !== parent) return;
    const m = event.data || {};
    if (m.type === "lavish:restoreScroll") scrollTo(Number(m.x) || 0, Number(m.y) || 0);
    if (m.type === "lavish:revealElement") document.querySelector(m.selector)?.scrollIntoView({ block: "center" });
  });
  addEventListener("scroll", () => post("lavish:scroll", { x: scrollX, y: scrollY }), { passive: true });
  post("lavish:annotationMode", { enabled: true });
})();`;

/** The artifact's page, the proxy's tags at the end of its body. Its styles use only daisyUI's variables. */
function page(token: string): string {
  const sdk = `${BASE}/sdk.js?key=${KEY}&artifact_revision=1&artifact_load_token=${encodeURIComponent(token)}`;
  const card = (name: string, price: string, note: string) =>
    `<article class="card"><h2>${name}</h2><p class="price">${price}</p><p>${note}</p></article>`;
  return `<!doctype html><html lang="en" data-theme="overlord"><head><meta charset="utf-8">
<title>${TITLE}</title><meta name="viewport" content="width=device-width, initial-scale=1">
<style>
body{margin:0;background:var(--color-base-100);color:var(--color-base-content);line-height:1.5}
main{max-width:56rem;margin:0 auto;padding:1.5rem}
h1{font-size:1.5rem;margin:0 0 .25rem}.lede{color:var(--color-neutral);margin:0 0 1.5rem}
#plans{display:grid;grid-template-columns:repeat(auto-fit,minmax(14rem,1fr));gap:1rem}
.card{background:var(--color-base-200);border:var(--border) solid var(--color-base-300);border-radius:var(--radius-box);padding:1rem}
.card h2{font-size:1rem;margin:0}.price{color:var(--color-primary);font-weight:600;margin:.25rem 0}
form{margin-top:1.5rem;display:flex;gap:.75rem;align-items:center;flex-wrap:wrap}
button{background:var(--color-primary);color:var(--color-primary-content);border:0;border-radius:var(--radius-field);padding:.5rem 1rem}
</style></head><body><main>
<h1>${TITLE}</h1><p class="lede">Three ways to bill the Pro plan, from the research in the ticket.</p>
<section id="plans">${card("Monthly", "€12 / month", "Cancel any time; the default today.")}${card("Yearly", "€120 / year", "Two months free; paid up front.")}${card("Usage", "€0.02 / run", "Pay for what runs; capped at €30.")}</section>
<form data-lavish-question="plan"><label>Your pick <select name="plan"><option>Monthly</option><option>Yearly</option><option>Usage</option></select></label>
<button type="button" onclick="window.lavish.queuePrompt('Pick: ' + this.form.plan.value, { data: { plan: this.form.plan.value } })">Queue my pick</button></form>
</main>
<script src="${sdk}"></script><link rel="stylesheet" href="${BASE}/_overlord/theme.css"><script src="${BASE}/_overlord/bridge.js"></script>
</body></html>`;
}

let bridge: Promise<string> | null = null;

/** `bridge.ts` as one classic script, built once. */
function bridgeJs(): Promise<string> {
  bridge ??= Bun.build({ entrypoints: [BRIDGE], format: "iife", target: "browser" }).then(
    async (built) => {
      const [out] = built.outputs;
      if (!built.success || out === undefined) {
        throw new Error(`bridge.ts did not build: ${built.logs.join("\n")}`);
      }
      return await out.text();
    },
  );
  return bridge;
}

/** A proxied answer, with the proxy's headers; fonts load in CORS mode from the page's opaque origin. */
function proxied(body: BodyInit, type: string, cors = false): Response {
  return new Response(body, {
    headers: {
      "cache-control": "no-store",
      "content-security-policy": CSP,
      "content-type": type,
      "referrer-policy": "no-referrer",
      "x-content-type-options": "nosniff",
      ...(cors ? { "access-control-allow-origin": "*" } : {}),
    },
  });
}

let loads = 0;

/** `request` answered as overlordd's frame route and proxy would for the seeded artifact; null for anything else. */
export async function artifactIntercept(
  request: Request,
  state: () => string,
): Promise<Response | null> {
  const url = new URL(request.url);
  if (request.method === "POST" && url.pathname === `/api/artifacts/${ARTIFACT}/frame`) {
    loads += 1;
    const { scheme } = (await request.json()) as { scheme?: string };
    const query = new URLSearchParams({
      artifact_load_token: `tok-${loads}`,
      artifact_revision: String(loads),
      overlord_scheme: scheme === "dark" ? "dark" : "light",
    });
    return Response.json({
      revision: loads,
      src: `${BASE}/artifact/${KEY}/index.html?${query}`,
      state: state(),
      title: TITLE,
    });
  }
  if (!url.pathname.startsWith(`${BASE}/`)) {
    return null;
  }
  const rest = url.pathname.slice(BASE.length + 1);
  const font = fontFiles().find((f) => rest === `_overlord/${f.name}`);
  if (rest === `artifact/${KEY}/index.html`) {
    return proxied(page(url.searchParams.get("artifact_load_token") ?? ""), "text/html; charset=utf-8");
  }
  if (rest === "sdk.js") {
    return proxied(SDK, "application/javascript");
  }
  if (rest === "_overlord/theme.css") {
    return proxied(kitCss(), "text/css", true);
  }
  if (rest === "_overlord/bridge.js") {
    return proxied(await bridgeJs(), "application/javascript");
  }
  if (font !== undefined) {
    return proxied(readFileSync(font.path), "font/woff2", true);
  }
  return new Response(null, { status: 404 });
}
```

- [x] **Step 2: Write `web/e2e/fake/scenarios/artifact.ts`**

```ts
import { mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { ARTIFACT, artifactIntercept, TITLE } from "../artifact-fixture.ts";
import { assistant, type Kit, user } from "../kit.ts";
import type { Scenario } from "../scenario.ts";

/** Ann's artifact, as PR 2's publish leaves it: its file, its row, its Brief pin. */
function publish(kit: Kit): void {
  const file = join(kit.dir, "homes", "Ann", ".lavish", "billing", "index.html");
  mkdirSync(dirname(file), { recursive: true });
  writeFileSync(file, `<title>${TITLE}</title>`);
  const at = kit.now - 600;
  kit.db.run(
    `INSERT INTO artifacts (workspace, id, session, slug, file, title, lavish_key, state, created_ts, updated_ts, ended_ts)
     VALUES (?, ?, 'Ann', 'billing-options', ?, ?, 'fakekey', 'open', ?, ?, NULL)`,
    [kit.key, ARTIFACT, file, TITLE, at, at],
  );
  kit.db.run(
    `INSERT INTO pins (workspace, id, text, links, cmd, level, created_ts, updated_ts, source)
     VALUES (?, ?, ?, '[]', NULL, 'NONE', ?, ?, ?)`,
    [kit.key, kit.nextId(), TITLE, at, at, `artifact:${ARTIFACT}`],
  );
}

export const artifact: Scenario = {
  description: "A worker's published artifact: its Brief pin, its ticket's Artifacts row, the dock's Artifacts tab",
  seed: async (kit) => {
    await kit.session("Ann", {
      state: "idle",
      transcript: [
        user("Lay the billing options out as an artifact."),
        ...assistant(`Published ${ARTIFACT}: "${TITLE}". Your comments arrive here.`),
      ],
    });
    kit.ticket({ session: "Ann", slug: "billing-options", title: "Lay out the billing options" });
    publish(kit);
    const state = () =>
      kit.db
        .query<{ state: string }, [string, string]>(
          "SELECT state FROM artifacts WHERE workspace=? AND id=?",
        )
        .get(kit.key, ARTIFACT)?.state ?? "open";
    return { intercept: (request) => artifactIntercept(request, state) };
  },
};
```

Register it: add `"artifact",` first in `SCENARIO_NAMES` (`web/e2e/fake/names.ts`, kept alphabetical), and `artifact,` with `import { artifact } from "./artifact.ts";` in `web/e2e/fake/scenarios/index.ts`. In `README.md`'s "Run a fake overlord for the web app" table (after the `attention` row, `:751`), add: ``| `artifact` | a worker's published artifact: its Brief pin, its task's Artifacts row, the dock's Artifacts tab (the frame and the proxy stood in by `web/e2e/fake/artifact-fixture.ts`) |``.

- [x] **Step 3: Write the Playwright checks** — in `web/e2e/scenarios.spec.ts`, inside the per-scenario `describe`, before `test("every page loads without an error", …)`:

```ts
    if (name === "artifact") {
      test("the Brief's pin opens the artifact in the dock's Artifacts tab, sandboxed and in the app's look", async ({
        page,
      }) => {
        test.setTimeout(60_000);
        await page.setViewportSize({ height: 900, width: 1440 });
        await visit(page, "/");
        await page
          .getByRole("tabpanel", { name: "Brief" })
          .getByRole("button", { name: /Billing options/u })
          .click();
        await expect(page).toHaveURL(/artifact=art-demo0001/u);
        await expect(page).not.toHaveURL(/\/sessions\//u);
        await expect(page.getByRole("tab", { name: "Artifacts" })).toHaveAttribute("aria-selected", "true");
        const panel = page.getByRole("tabpanel", { name: "Artifacts" });
        await expect(panel.locator("iframe")).toHaveAttribute(
          "sandbox",
          "allow-scripts allow-forms allow-popups allow-popups-to-escape-sandbox allow-downloads",
        );
        await expect(panel.locator("iframe")).toHaveAttribute("referrerpolicy", "no-referrer");
        const inside = page.frameLocator('iframe[title="Artifact: Billing options"]');
        await expect(inside.getByRole("heading", { name: "Billing options" })).toBeVisible();
        await expect(inside.locator("html")).toHaveAttribute("data-overlord-scheme", "light");
        // The kit reached the page: daisyUI's base colour is the app's card, its type Geist.
        await expect(inside.locator("body")).toHaveCSS("background-color", "rgb(255, 255, 255)");
        await expect(inside.locator("body")).toHaveCSS("font-family", /Geist Variable/u);
        // Another tab shows: the frame stays mounted, hidden, and is back as it was.
        await page.getByRole("tab", { name: "Brief" }).click();
        await expect(panel.locator("iframe")).toBeAttached();
        await expect(panel.locator("iframe")).toBeHidden();
        await page.getByRole("tab", { name: "Artifacts" }).click();
        await expect(panel.locator("iframe")).toBeVisible();
        await page.getByRole("button", { name: "Close Artifacts" }).click();
        await expect(page.getByRole("tab", { name: "Artifacts" })).toHaveCount(0);
        await expect(page).not.toHaveURL(/artifact=/u);
      });

      test("?artifact= opens the tab on any page, and Full screen is the dock's", async ({ page }) => {
        test.setTimeout(60_000);
        await page.setViewportSize({ height: 900, width: 1440 });
        await page.goto(`/sessions/Ann?artifact=art-demo0001&project=${encodeURIComponent("/test/workspace")}`);
        await expect(page.getByRole("tab", { name: "Artifacts" })).toHaveAttribute("aria-selected", "true");
        await expect(page.getByRole("tabpanel", { name: "Artifacts" }).locator("iframe")).toBeVisible();
        await page.getByRole("button", { name: "Full screen" }).click();
        await expect(page.getByRole("log", { name: "Conversation" })).toBeHidden();
        await page.keyboard.press("Escape");
        await expect(page.getByRole("log", { name: "Conversation" })).toBeVisible();
      });

      test("the ticket's panel lists the artifact and opens it in the dock", async ({ page }) => {
        test.setTimeout(60_000);
        await visit(page, "/tasks");
        await page.getByRole("table").getByText("Lay out the billing options").click();
        await page
          .getByRole("tabpanel", { name: "Ticket" })
          .getByRole("button", { name: "Billing options" })
          .click();
        await expect(page.getByRole("tab", { name: "Artifacts" })).toHaveAttribute("aria-selected", "true");
        await expect(page.getByRole("tabpanel", { name: "Artifacts" }).locator("iframe")).toBeVisible();
      });
    }
```

- [x] **Step 4: Run them**

Run: `bun run e2e --project scenarios -g artifact` (from `web/`; it builds the SPA and the binaries first)
Expected: PASS, the artifact scenario's three checks and its "every page loads without an error".

- [x] **Step 5: Write the screenshot script** — `web/e2e/fake/artifact-shots.ts`:

```ts
/**
 * The viewer's screenshots for its pull request: start `just web-fake artifact`, then
 * `bun e2e/fake/artifact-shots.ts <out dir> <before|after>` from `web/`. Run it on the base branch for "before" (the
 * same scenario: there the pin shows nowhere and the Artifacts tab draws the dock's stub) and on this branch for "after".
 * Desktop 1440 × 900 in both themes (the dock as a column), the dock as a sheet at 900, and a phone at 390.
 */
import { mkdirSync } from "node:fs";
import { join } from "node:path";
import process from "node:process";
import { type Browser, chromium, type Page } from "playwright";

const out = process.argv[2] ?? "../docs/pr/lavish-viewer";
const label = process.argv[3] ?? "after";
const WEB = `http://localhost:${process.env.FAKE_WEB_PORT ?? "5174"}`;
const PROJECT = encodeURIComponent("/test/workspace");
mkdirSync(out, { recursive: true });

async function pageFor(browser: Browser, theme: string, phone: boolean): Promise<Page> {
  const context = await browser.newContext({
    deviceScaleFactor: 2,
    hasTouch: phone,
    isMobile: phone,
    viewport: phone ? { height: 844, width: 390 } : { height: 900, width: 1440 },
  });
  await context.addInitScript(
    `localStorage.setItem("overlord-theme", ${JSON.stringify(theme)});`,
  );
  return context.newPage();
}

async function shoot(page: Page, name: string): Promise<void> {
  await page.waitForTimeout(800);
  await page.screenshot({ path: join(out, `${label}-${name}.png`) });
}

const browser = await chromium.launch();
try {
  for (const theme of ["light", "dark"]) {
    const page = await pageFor(browser, theme, false);
    await page.goto(`${WEB}/?project=${PROJECT}&scenario=artifact`);
    await page.getByRole("main").waitFor();
    await shoot(page, `brief-${theme}`);
    await page
      .getByRole("tabpanel", { name: "Brief" })
      .getByRole("button", { name: /Billing options/u })
      .click();
    await page.getByRole("tabpanel", { name: "Artifacts" }).locator("iframe").waitFor();
    await shoot(page, `panel-dock-${theme}`);
    const full = page.getByRole("button", { name: "Full screen" });
    if ((await full.count()) > 0) {
      await full.click();
      await shoot(page, `panel-full-${theme}`);
    }
    await page.goto(`${WEB}/tasks?project=${PROJECT}`);
    await page.getByRole("table").getByText("Lay out the billing options").click();
    await shoot(page, `ticket-${theme}`);
    await page.context().close();
  }
  for (const [label, size] of [
    ["sheet", { height: 900, width: 900 }],
    ["phone", { height: 844, width: 390 }],
  ] as const) {
    const narrow = await pageFor(browser, "light", label === "phone");
    await narrow.setViewportSize(size);
    await narrow.goto(`${WEB}/?project=${PROJECT}&artifact=art-demo0001`);
    await narrow.getByRole("main").waitFor();
    // Below 960px the dock is a sheet, closed until the page head's button opens it.
    const show = narrow.getByRole("button", { name: /^Show panel/u });
    if (await show.isVisible()) {
      await show.click();
    }
    await shoot(narrow, `panel-${label}`);
    await narrow.context().close();
  }
} finally {
  await browser.close();
}
```

- [x] **Step 6: Take the screenshots** — on the base branch (the dock's PR 4 head, whose Artifacts tab draws the stub, and PR 2's `artifacts` table: no viewer yet) copy this task's three new `e2e/fake` files and the two registrations into a scratch checkout, run `just web-fake artifact`, then `bun e2e/fake/artifact-shots.ts ../docs/pr/lavish-viewer before`; back on this branch, `just web-fake artifact` and `bun e2e/fake/artifact-shots.ts ../docs/pr/lavish-viewer after`. Look at every "after" shot: the panel's `DockRow` sits on the dock's second-row rule under the tab strip, the strip's rule and the page head's share one y, the page is in Overlord's colours and Geist in both themes, and the sheet at 900 and 390 shows the Artifacts tab in the sheet.

- [x] **Step 7: Gate**

Run: `bun run typecheck && bun run lint && bun run test`
Expected: PASS.

- [x] **Step 8: Commit**

```bash
git add web/e2e/fake/artifact-fixture.ts web/e2e/fake/scenarios/artifact.ts web/e2e/fake/artifact-shots.ts \
  web/e2e/fake/names.ts web/e2e/fake/scenarios/index.ts web/e2e/scenarios.spec.ts README.md docs/pr/lavish-viewer/
git commit -m "test(web): the artifact scenario for web-fake, its Playwright checks and the viewer's screenshots"
```

---

### Task 10: Whole-tree verification

- [x] **Step 1:** Run: `just check` — Expected: PASS.
- [x] **Step 2:** Run: `RS_TEST_BUDGET=180 just test` — Expected: PASS (the openapi drift test included).
- [x] **Step 3:** Run: `just web-gate` — Expected: PASS.
- [x] **Step 4:** Run: `just web-check` (stories in both themes, `ArtifactPanel.stories.tsx` among them) — Expected: PASS.
- [ ] **Step 5:** By hand on a real install with PR 2 and the dock: a worker runs `overlord lavish .lavish/demo/index.html`; open the link it prints; the Artifacts tab opens in the dock, on whatever page you are on, in both themes; switch to the Brief tab and back (the page is where you left it); edit the file and watch the panel reload within about 2 s with its scroll kept; End review shows the banner and the Brief pin goes.

---

## Self-review

- **Spec coverage.** §2 Reload → Task 1 (poll + topic) and Task 6/7 (re-frame, swap, `restoreScroll`, keep-alive); §2 "Where they are listed": Brief → Task 8, Ticket → Task 8, Chat chips → PR 4. §3's service-worker line → Task 2. §4 Head (title and state chip, End review; without "Cite element", PR 4), Frame, Theme, Messages (`documentMeta`; `setAnnotationMode` and `restoreScroll` to the frame) → Tasks 6–8; §4's Placement and Which chat are superseded by the right dock (Spec corrections 11 and 12); the rest of §4's table → PR 4. §5 injected theme → Tasks 3 and 5, the token test → Task 3; §5 bridge → Task 4, its build → Task 5. §10's "before/after screenshots" → Task 9.
- **Placeholders.** PR 2's plan (`docs/plans/2026-12-06-lavish-runtime.md`) was read for the names this plan consumes: `store::get`, `ArtifactState::Open`, `routes/artifacts.rs`'s `frame` (`service::frame(&call.deps, &project, &id, scheme, session_id)`), `Rig` in `api_artifacts.rs`, `ArtifactView` / `ArtifactFrame`'s camelCase fields, `end` answering `ArtifactView` with an optional `project`. The dock's names (`DockRow`, `ArtifactsTab`, `useDock`, `openArtifact`, `DockProvider`) come from `docs/specs/2026-12-06-right-dock.md`, not yet in this tree: Global Constraints says where to adapt them.
- **Type consistency.** `frameKey(project, id)` (Task 6) is what `changes.ts` maps `artifact:<id>` to and what `invalidateArtifact` invalidates; `FrameMessage`/`readFrameMessage`/`postToFrame` (Task 6) are what `ArtifactFrameView` (Task 7) uses; `ArtifactPanel({ artifactId, project })` (Task 7) is what the dock's `ArtifactsTab` renders; `artifactOfPin` (Task 8) feeds the pin row, which calls `openArtifact(id)` as the ticket row does; `ARTIFACT`/`TITLE` (Task 9) are the scenario's and the spec's.

## Spec corrections

1. **Reload payload.** The spec's "publishes an `artifacts` change on the front change stream, `{id, mtime}`" does not fit the stream: a `changed` event carries only topic names (`crates/overlord/src/api/stream.rs:262`, `changed_event`; `schema::StreamChanged`), and a topic changes when its fingerprint moves (`stream.rs:77`, `Fingerprints::changed`). The plan adds a per-artifact topic `artifact:<id>` whose fingerprint is the file's mtime and size (Task 1), taken on the existing 1 s tick only for artifacts framed in the last 2 minutes; the web maps it to the frame's query (`web/src/features/shell/changes.ts:34`).
2. **A frame's `revision` is per load, not per file change.** lavish bumps `artifact_revision` and mints a new load token at every `artifact-loads/begin` (`lavish-axi/dist/cli.mjs:9180-9195`), and a newer load makes an older token invalid for `index.html` and `sdk.js` (`cli.mjs:9198-9215`, `11431-11446`). So the viewer cannot compare revisions to see a change, and the minute's re-frame (spec §2) must not be shown: the plan uses the keep-alive answer only to keep overlordd watching, and swaps frames only when `artifact:<id>` fires (Task 6). A side effect to know: a second viewer of the same artifact makes the first one's token stale; the first page keeps working until it reloads, since assets (`cli.mjs:11456-11475`) need no token.
3. **Two more lavish messages are needed.** The SDK announces itself with `lavish:annotationMode {enabled}` (`cli.mjs:7289`) and reports scroll with `lavish:scroll {x, y}` (`cli.mjs:7220`); the viewer needs the first to turn the card off as soon as the SDK runs, and the second to have a position for `lavish:restoreScroll` after a reload. Both are in `lavishProtocol.ts`; `lavish:documentMeta` comes only when the page calls `window.lavish.setDocumentMeta` (`cli.mjs:7119-7130`), so the head's title is the frame's `title` otherwise.
4. **The Brief drops pins with a source.** `mainPins` keeps only `source === null` (`web/src/features/brief/lists.ts:28`) and the Inbox lists every pin with a source (`web/src/features/inbox/Pins.tsx:14`); an `artifact:<id>` pin would land in the Inbox and never in the Brief. Task 8 keeps it in the Brief and out of the Inbox.
5. **The service worker answers iframe loads.** An iframe's load is a `navigate` request, which `policy` answers with the cached shell (`web/src/sw/worker.js:34-36`) unless the path goes to the network first; `/lavish/` is added to the network branch, before `navigate` (Task 2).
6. **`theme.css` is a build output, not a committed file.** It is generated by `web/scripts/artifact-theme.ts` into `web/dist/artifact-kit/theme.css` (Tasks 3, 5); no copy lives under `web/src/features/artifacts/kit/`, so it cannot drift from `index.css`.
7. **`-content` pairs and `secondary`.** `index.css` has no paired foreground for the status tokens, `accent-foreground` or `muted-foreground` (only `primary-foreground`, `secondary-foreground`, `card-foreground`…; `web/src/index.css:128-170`), and the spec maps no token to `secondary`. The plan takes `primary-content` ← `primary-foreground`, every other `-content` ← `card` or `foreground`, whichever contrasts more (tested ≥ 3.5:1), and `secondary` ← `purple`.
8. **Fonts.** The kit ships Geist and Geist Mono's Latin and Latin Extended variable faces only (four `.woff2`), read from the fontsource packages the app already bundles (`web/package.json`: `@fontsource-variable/geist` 5.3.0).
9. **Fake stack.** The fake overlordd runs no lavish server, so `just web-fake artifact` stands in for the frame route and the proxy through `Seeded.intercept` (`web/e2e/fake/scenario.ts:9`); reload is covered by unit tests only.
10. **A hidden tab reloads the page it shows.** `useChangeStream` closes the stream while a tab is hidden and invalidates every query when it opens again (`web/src/features/shell/useChangeStream.ts:64-69`, `:84-93`); the frame's query is one of them, so coming back to the tab frames the artifact again and swaps it in with its scroll restored. That reload is also what covers a change made while the tab was hidden: the stream's per-artifact print is forgotten with the stream (`Fingerprints::keep`), so no `artifact:<id>` event names it. What the page held in itself (a half-chosen form, a selection) is lost; accepted. (PR 4 keeps an open comment field across a reload.)
11. **Placement is the right dock's: spec §4 "Placement" and "Which chat" are superseded.** The spec opens the panel as the file panel's other occupant beside the authoring session's chat, chosen by the chat routes' `?artifact=`. The user's right-dock brief (`docs/specs/2026-12-06-right-dock.md`, PR #970) replaces the file panel with a dock whose Artifacts tab holds the viewer on every page; its contract (`<ArtifactPanel artifactId project />` as the tab body, `?artifact=<id>` on any `/_authed` page, `openArtifact(id)` in code) replaces the spec's placement. So this plan has no `WithFilePanel`, no `FilePanel` side or full modes, no `?artifact=` on the chat routes, no `artifact` props on `SessionChat`, and no per-session link: the Brief pin, the ticket's row and PR 4's chips call `openArtifact(id)`, and the authoring session's chat matters only to citing (PR 4: `useCiteSink`).
12. **The panel has no head of its own.** The spec's head (title, state, End review, "Open large" / "Back to side", Close) is the dock's tab strip plus the panel's `DockRow`: the title and state chip on the left, End review on the right. Close is the tab's ×, Full screen is the dock's, Escape is the dock's (Full screen, the sheet, the Ticket tab), and a phone's sheet needs no "Back to chat". "Open large" and "Back to side" no longer exist.

## Open questions

- **`secondary` ← `purple`** (Spec correction 7). Recommendation: keep; it is the palette's one hue not otherwise mapped, distinct from primary and the status colours.
- **The keep-alive mints a lavish load every minute** (Spec correction 2). Recommendation: keep the spec's re-frame (no new route); if two-viewer token churn ever shows, PR 2 can add a `touch`-only route later.
- **Full screen's button for Artifacts** (Spec correction 12). The dock spec lists Full screen among the Files tab's row actions and says the dock "owns" it for Artifacts, without saying who draws the button. Recommendation: the dock draws it; if it expects each tab's row to carry it, add a ghost "Full screen" button to the panel's `actions` calling `useDock((dock) => dock.setFull)`, three lines in `ArtifactPanel.tsx`.
- **A hidden Artifacts tab is still kept alive.** The dock keeps a tab's body mounted while another tab is active, so the frame's one-minute keep-alive and the `artifact:<id>` watch run while the tab is behind the Brief (one frame request a minute, one stat a second). Recommendation: accept; pausing on `useDock((dock) => dock.active === "artifacts")` is the later fix if it shows.
- **The dock's PRs 2 and 3 are assumed in** (Global Constraints). The dock spec's PR list is not an ordering promise. If the viewer must land before them, Task 8's ticket row and Task 7's mount still hold, but the home of `?artifact=` and the cite popover's sink (PR 4) do not: ask the dock's author.

## Dock facts confirmed by its author (2026-12-06), overriding the text above where they differ

- The whole dock lands as ONE PR, spare-cycles/overlord#970 (spec and code), not four: this PR depends on #970 merged.
- The Artifacts tab's stub is `ArtifactPanel` in `web/src/features/dock/tabs/ArtifactPanel.tsx`. This PR replaces that stub with the real panel: `web/src/features/artifacts/ArtifactPanel.tsx`, and the dock's import points at it (or the stub file re-exports it, whichever #970's code makes the one-line change).
- Full screen: the dock owns the state (`useDock().state.full`, `setFull`). The control is `<DockFullScreen />` from `@/features/dock/DockFullScreen`, which renders "Full screen" / "Side view" and nothing in a sheet, and each tab draws it in its own row. The panel's `DockRow` actions are `<CiteToggle/>` (PR 4), End review, `<DockFullScreen/>`. Open question "Full screen's button for Artifacts" is settled by this.

## Differences found while executing Tasks 7-10 (2026-12-06), overriding the text above

- `useDock` has no selector form and lives in `@/features/dock/DockProvider` (there is no `store.ts`): the pin row reads `const { openArtifact, project } = useDock()`. `ArtifactsTab.tsx` renders the real panel with `key={state.artifact}`; the dock's stub `dock/tabs/ArtifactPanel.tsx` is deleted.
- The panel's `DockRow` actions are End review (while open) and `<DockFullScreen />`; its root is `flex min-h-0 flex-1 flex-col` (the dock's tab body is already the flex column). A story and a unit test wrap it in `DockProvider` (the story with `withDock`, the test with a root route).
- The ticket's "Artifacts" row reads `useDockOrNull()`: outside the shell (a page drawn alone, the existing ticket-panel unit tests) no row is drawn and no read is made; its click-through is tested in `routes/-dock.test.tsx` through the real route tree, not in `sessions.test.tsx`.
- The closed-artifact banner says "when its work closed", not "when the ticket closed": `vocabulary-literals.test.ts` forbids the word in display text.
- The dock's close × is `aria-hidden` (the focused tab's Delete closes it), so tests and Playwright find it by `getByTitle(/^Close Artifacts/)`; a hidden tab's panel leaves the accessibility tree, so the hidden-frame check uses `#dock-panel-artifacts iframe`.
- `Seeded.intercept` returns `Response | Promise<Response> | null` (never a promise of null): `artifactIntercept` decides synchronously and hands the async work to `frameOf` and `proxiedPath`. The scenario seeds the main session (`kit.startMain()`), as the other scenarios with a dock do; without it every page 404s `GET /api/sessions/Lead/status`.
- The panel is opened by `?artifact=` in both the before and after runs so the base, which has no pin, shows its stub.
- Task 10 Step 5 (a real install with PR 2) was not run: no real install here.
