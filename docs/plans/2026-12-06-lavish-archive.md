# Lavish archive at ticket close, the daily clean and the pin-bump recipe Implementation Plan

> **For the implementing agent:** Execute one task at a time. Tick each checkbox
> (`- [ ]` → `- [x]`) as you finish a step, and stop to ask if any step is unclear —
> never guess.

**Goal:** When a ticket closes, every artifact it published is exported to one self-contained file, in a folder of its own under the state dir, and its row points there; a daily host job deletes artifacts and their folders 30 days after they ended; `just lavish-pin <version>` does the mechanical half of a lavish pin bump, and the README documents bump steps 1 and 2 (PR 6 adds 3 and 4) and the artifact-folder rule.

**Architecture:** A new close hook `ArchiveArtifacts` (`crates/overlord/src/lavish/archive.rs`) joins `TicketHooks::baseline()`: it ends the ticket's still-open artifacts, then runs lavish's `export` through the runtime plan's `Tools` and an injected `Exec` into a folder of the artifact's own, and moves each row to `archived`. A host cron row `artifacts-clean` (seeded by `ensure_host_cron`, job action `artifacts.clean`) runs `lavish::clean`, which deletes rows and archive folders with the injected `Clock`. `scripts/lavish-pin.ts` (bun, called by `just lavish-pin`) rewrites `packaging/lavish/package.json`, regenerates the lockfile with the found npm and writes the version and the lockfile's sha256 into the pin row.

**Tech Stack:** Rust (tokio, rusqlite), bun + TypeScript (`scripts/lavish-pin.ts`, `bun test`), the runtime plan's `lavish::{store, service, tools}`.

**Spec:** `docs/specs/2026-12-06-lavish-native.md` (§2 "End, archive, clean", §1 "Bumping the pin", D11; PR 7 of §10). Depends on PR 2, `docs/plans/2026-12-06-lavish-runtime.md`: every name from `crate::lavish::{store, service, tools}` below is the one that plan gives in its **Interfaces** blocks (Tasks 5, 7, 10).

## Global Constraints

- Archive: `<root>/bin/node <cli.mjs> export <file> --out <state>/artifacts/<key slug>/<id>/index.html`, one folder per artifact (lavish serves a page's whole folder, so no two archives share one), run at ticket close before the worktree goes; then `file` points at the archive and `state = archived`. An export that fails leaves the row `ended` with the error in overlordd's log.
- Artifacts live `<state>/artifacts/`; they are deleted 30 days after `ended_ts`.
- A new host cron row, `artifacts-clean`, seeded with `ensure_host_cron`, daily, removes archived and ended rows, and the archived ones' `<id>/` folders, 30 days after `ended_ts`.
- Time comes from the injected `Clock`; running a command comes from the injected `Exec`: no test spawns node or waits.
- Every line that knows a lavish route, header, environment variable, injected tag or message type lives in `crates/overlord/src/lavish/adapter.rs`; this plan adds none (the only lavish knowledge here is the `export <file> --out <path>` command line, which §7's table lists under "archive" and which `Tools::argv` carries).
- Bump procedure (spec §1). This PR's README carries steps (1) and (2): (1) `just lavish-pin <version>` rewrites `packaging/lavish/package.json`, regenerates the lockfile with the pinned npm, writes the new version and the lockfile's sha256 into the `npm lavish-axi` row; (2) re-vendor `skills/lavish` at the matching upstream commit and re-apply the packaging patch (§6), then `just skill-pin lavish <version>`. Steps (3) `just lavish-upgrade-check <version>` and (4) `just lavish-record` are written into README by PR 6, which adds those recipes.
- `just lavish-pin` runs a bun TypeScript script (`scripts/lavish-pin.ts`); it needs no `jq`, `awk` or `shasum`.
- README asks agents to keep artifacts in their own folder (`.lavish/<name>/index.html`): lavish serves the file's whole directory tree, dotfiles included.
- Nothing runs `npx -y`. The user's `~/.lavish-axi` and port 4387 are never touched. `skills/lavish/SKILL.md` is not changed here.
- Commits: one per task, conventional-commit subjects. Every task ends green on its own tests; the whole PR is green on `just check`, `RS_TEST_BUDGET=300 just test` and `just web-gate`, and `bun test scripts/lavish-pin.test.ts`.
- Known limits, accepted: an `export` that exits 0 with unresolved local assets counts as archived; an artifact whose export failed is not retried (it stays `ended` until the clean); a ticket's exports run one after the other inside the close.

## File map

| File | Responsibility |
|---|---|
| `crates/overlord/src/lavish/store.rs` | `set_archived`, `ended_before`, `delete` beside the PR 2 functions |
| `crates/overlord/src/lavish/service.rs` | `drop_pin`, the Brief-pin close both `keep_pin(.., false)` and the archive hook use |
| `crates/overlord/src/swarm/panes.rs` | `artifacts_dir`: the workspace's archive folder (one `<id>/` per artifact inside), from the same `key_slug` as `brief_dir` |
| `crates/overlord/src/lavish/archive.rs` | `ArchiveArtifacts` (the close hook), `archive_ticket`, the export call |
| `crates/overlord/src/swarm/tickets.rs` | `TicketHooks::baseline()` gains the hook |
| `crates/overlord/src/lavish/clean.rs` | `clean` (rows and archive folders), the `artifacts.clean` handler, `ensure_artifacts_schedule`, `lavish_handlers` |
| `crates/overlord/src/lavish/mod.rs` | `pub mod archive; pub mod clean;` |
| `crates/overlord/src/jobs/{actions,handlers}.rs`, `crates/overlord/src/daemon/{boot,compose}.rs` | the declared action, the table, the start's schedule slot |
| `scripts/lavish-pin.ts`, `scripts/lavish-pin.test.ts`, `justfile` | the bump recipe (bun, like `scripts/eval-scrub.ts`) and its tests |
| `README.md` | bump steps 1 and 2, the artifact lifecycle and folder rule (steps 3 and 4 are PR 6's) |
| `crates/overlord/tests/it/lavish_archive.rs`, `lavish_clean.rs`, `main.rs` | the integration tests |
| `crates/overlord/tests/it/{cron,jobs,tickets,daemon_loops}.rs`, `crates/overlord-testkit/goldens/cli/*` | existing assertions the new action and hook change |

## Facts read from the code that the tasks rely on

- The swarm never removes a worktree at a ticket's close. The only `git worktree remove` calls are `drop_branch`, `take_back` and `discard_worktree` in `swarm/worktree.rs` (lines 555, 587, 595), all for a dispatch that failed, and the file header says `subject worktree-rm` was cut. A ticket's close is `store::tickets::close` followed by `swarm.tickets.closed(..)` (`cli/subject.rs:190`, `swarm/self_close.rs:74`), which runs every `CloseHook` of `TicketHooks::baseline()` (`swarm/tickets.rs:34-45`) and logs a failing hook as `close <slug>: <hook name>: <message>`. That seam runs inside the close, before anything else could remove the checkout.
- `Swarm` holds `db`, `clock`, `env` and `state_dir()`, not an `Exec` and not the `Lavish` object (that lives in `ApiDeps`).
- A host cron row: `ensure_host_cron(db, workspace, &CronSeed, now)` (`cron/seed.rs:85`); the daemon seeds one per start slot (`daemon/compose.rs:130-186`, `ScheduleSlot` in `daemon/boot.rs:231`); a cron row's `action` must be in `JOB_ACTIONS` (`jobs/actions.rs`) and in a handler table gathered by `jobs/handlers.rs::tables()`, and `JobTables::compose` fails the daemon's start when the two disagree (`jobs/mod.rs:81-106`). The upgrade domain is the template: `upgrade/handlers.rs`.
- `host_workspace(db, env, "OVERLORD_<X>_WORKSPACE")` picks the row's workspace (`store/workspaces.rs:213`).
- `lavish-axi export <file> --out <path>` (read in `lavish-axi@0.1.100 dist/cli.mjs`, `exportCommand`): needs no server, reads the file, inlines local assets confined to the file's directory, `writeFile`s the output **without creating its folder**, exits 1 with `error: …` on stdout on failure. Verified on the installed copy: a missing output folder gives `ENOENT` and exit 1; a missing source gives `File not found` and exit 1.
- A workspace key is a path (`/perso/overlord`), so `<state>/artifacts/<workspace>/…` must use the key's slug: `Path::join` of an absolute key would discard the left side. Lavish serves the whole folder of the file it is given, so each archive gets a folder of its own: `<state>/artifacts/<key slug>/<id>/index.html`.

---

### Task 1: The store's three archive and clean operations, and `drop_pin`

**Files:**
- Modify: `crates/overlord/src/lavish/store.rs` (three functions and their tests, in its `mod tests`)
- Modify: `crates/overlord/src/lavish/service.rs` (`drop_pin`; `keep_pin` calls it)

**Interfaces:**
- Consumes: PR 2's `store::{Artifact, ArtifactState, publish, get, set_ended, NewArtifact}`, `service::{keep_pin, pin_source}` (private `pin_source(id: &str) -> String`), `pins::Store::keep_source_pin`.
- Produces:
  - `store::set_archived(db: &Db, workspace: &str, id: &str, archive: &Path, now: f64) -> Result<bool, Error>`: `ended` → `archived`, `file` = `archive`, `updated_ts` = `now`; false (nothing changes) when the row is not `ended`. `ended_ts` is kept.
  - `store::ended_before(db: &Db, cutoff: f64) -> Result<Vec<Artifact>, Error>`: every workspace's `ended` or `archived` rows whose `ended_ts <= cutoff`, oldest first.
  - `store::delete(db: &Db, workspace: &str, id: &str) -> Result<bool, Error>`: true when a row went.
  - `service::drop_pin(db: &Db, workspace: &str, id: &str, now: f64) -> Result<(), Error>`: marks the artifact's Brief pin (`artifact:<id>`) done; nothing when it holds none.

- [x] **Step 1: Write the failing tests** — append to `mod tests` in `crates/overlord/src/lavish/store.rs` (it already has `WS`, `db()` and `new()`):

```rust
    #[test]
    fn set_archived_moves_only_an_ended_row_to_its_archive_and_keeps_when_it_ended() {
        let db = db();
        let (a, _) = publish(&db, WS, &new("Ann", "/w/a/index.html", "A"), 10.0).unwrap();
        assert!(!set_archived(&db, WS, &a.id, Path::new("/s/artifacts/w/x.html"), 20.0).unwrap(), "an open row is not archived");
        assert!(set_ended(&db, WS, &a.id, 30.0).unwrap());
        assert!(set_archived(&db, WS, &a.id, Path::new("/s/artifacts/w/x.html"), 40.0).unwrap());
        let got = get(&db, WS, &a.id).unwrap().unwrap();
        assert_eq!(
            (got.state, got.file.as_path(), got.ended_ts, got.updated_ts),
            (ArtifactState::Archived, Path::new("/s/artifacts/w/x.html"), Some(30.0), 40.0)
        );
        assert!(!set_archived(&db, WS, &a.id, Path::new("/s/other.html"), 50.0).unwrap(), "an archived row stays where it is");
        // The source path is free again: the same file published anew is a new artifact.
        let (again, how) = publish(&db, WS, &new("Ann", "/w/a/index.html", "A"), 60.0).unwrap();
        assert_eq!(how, Published::Created);
        assert_ne!(again.id, a.id);
    }

    #[test]
    fn ended_before_lists_every_workspaces_ended_and_archived_rows_up_to_the_cutoff_oldest_first() {
        let db = db();
        db.conn()
            .execute("INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/test/o', 1, 1)", [])
            .unwrap();
        let (a, _) = publish(&db, WS, &new("Ann", "/w/a.html", "A"), 1.0).unwrap();
        let (b, _) = publish(&db, WS, &new("Ann", "/w/b.html", "B"), 1.0).unwrap();
        let (c, _) = publish(&db, WS, &new("Ann", "/w/c.html", "C"), 1.0).unwrap();
        let (d, _) = publish(&db, "/test/o", &new("Bob", "/w/d.html", "D"), 1.0).unwrap();
        let (_open, _) = publish(&db, WS, &new("Ann", "/w/e.html", "E"), 1.0).unwrap();
        set_ended(&db, WS, &a.id, 300.0).unwrap();
        set_ended(&db, WS, &b.id, 100.0).unwrap();
        set_ended(&db, WS, &c.id, 900.0).unwrap();
        set_ended(&db, "/test/o", &d.id, 200.0).unwrap();
        set_archived(&db, WS, &b.id, Path::new("/s/b.html"), 150.0).unwrap();
        let ids: Vec<String> = ended_before(&db, 300.0).unwrap().into_iter().map(|x| x.id).collect();
        assert_eq!(ids, [b.id.clone(), d.id.clone(), a.id.clone()], "the cutoff is inclusive, open and later rows stay out");
        assert_eq!(ended_before(&db, 50.0).unwrap(), Vec::<Artifact>::new());
    }

    #[test]
    fn delete_removes_one_row_of_one_workspace() {
        let db = db();
        let (a, _) = publish(&db, WS, &new("Ann", "/w/a.html", "A"), 1.0).unwrap();
        assert!(!delete(&db, "/test/o", &a.id).unwrap());
        assert!(delete(&db, WS, &a.id).unwrap());
        assert!(!delete(&db, WS, &a.id).unwrap());
        assert_eq!(get(&db, WS, &a.id).unwrap(), None);
    }
```

- [x] **Step 2: Run to verify they fail**

Run: `cargo nextest run --locked -p overlord lavish::store`
Expected: compile error `cannot find function set_archived`.

- [x] **Step 3: Implement.** In `crates/overlord/src/lavish/store.rs`, after `set_ended`:

```rust
/// `ended` → `archived`: the file is now the archive. False when the artifact was not `ended`.
pub fn set_archived(db: &Db, workspace: &str, id: &str, archive: &Path, now: f64) -> Result<bool, Error> {
    let changed = db.conn().execute(
        "UPDATE artifacts SET state='archived', file=?, updated_ts=? WHERE workspace=? AND id=? AND state='ended'",
        params![archive.to_string_lossy(), now, workspace, id],
    )?;
    Ok(changed > 0)
}

/// Every workspace's `ended` or `archived` rows that ended at or before `cutoff`, oldest first: what the daily clean
/// deletes.
pub fn ended_before(db: &Db, cutoff: f64) -> Result<Vec<Artifact>, Error> {
    let mut stmt = db.conn().prepare(&format!(
        "SELECT {COLUMNS} FROM artifacts WHERE state IN ('ended','archived') AND ended_ts <= ?
          ORDER BY ended_ts, workspace, id"
    ))?;
    let rows = stmt.query_map([cutoff], read)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Delete one row; true when it existed.
pub fn delete(db: &Db, workspace: &str, id: &str) -> Result<bool, Error> {
    let changed = db
        .conn()
        .execute("DELETE FROM artifacts WHERE workspace=? AND id=?", params![workspace, id])?;
    Ok(changed > 0)
}
```

In `crates/overlord/src/lavish/service.rs` (add `use overlord_db::Db;` if the file does not import it), add beside `pin_source`:

```rust
/// Mark the artifact's Brief pin done; nothing happens when it holds none.
pub fn drop_pin(db: &Db, workspace: &str, id: &str, now: f64) -> Result<(), Error> {
    Pins::new(db, workspace).keep_source_pin(&pin_source(id), now, None)?;
    Ok(())
}
```

and replace the head of `keep_pin` (the `let db`, `let pins`, `let source`, `let now`, and the `if !open { … return Ok(()); }` block) with:

```rust
pub fn keep_pin(deps: &ApiDeps, artifact: &Artifact, open: bool) -> Result<(), Error> {
    let db = deps.db();
    let now = deps.now();
    if !open {
        return drop_pin(&db, &artifact.workspace, &artifact.id, now);
    }
    let pins = Pins::new(&db, &artifact.workspace);
    let source = pin_source(&artifact.id);
```

The rest of `keep_pin` (the `want`, the `keep_source_pin(&source, now, Some(&want))`, the dismissed-pin revival) is unchanged.

- [x] **Step 4: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord lavish::store` and `cargo nextest run --locked -p overlord --test it lavish_service`
Expected: PASS (the service tests that assert "ending closes the pin" still hold through `drop_pin`).

- [x] **Step 5: Commit**

```bash
git add crates/overlord/src/lavish/store.rs crates/overlord/src/lavish/service.rs
git commit -m "feat(lavish): archive and expiry operations on the artifacts store"
```

---

### Task 2: Archive a ticket's artifacts when it closes

**Files:**
- Modify: `crates/overlord/src/swarm/panes.rs` (`artifacts_dir`, beside `brief_dir`)
- Create: `crates/overlord/src/lavish/archive.rs`
- Modify: `crates/overlord/src/lavish/mod.rs` (`pub mod archive;`)
- Modify: `crates/overlord/src/swarm/tickets.rs` (`baseline()`), `crates/overlord/tests/it/tickets.rs` (the baseline's names)
- Test: `crates/overlord/tests/it/lavish_archive.rs`; `crates/overlord/tests/it/main.rs` (`mod lavish_archive;`)

**Interfaces:**
- Consumes: Task 1's `store::{set_archived, set_ended}`, `service::drop_pin`; PR 2's `store::{list, Artifact, ArtifactState}`, `tools::Tools` (`Tools::of(env: &Env, exec: &dyn Exec) -> Result<Tools, Error>`, `argv(&self, args: &[String]) -> Vec<String>`, `env(&self) -> Vec<(String, String)>`); `Swarm::{db, now, state_dir, env}`; `swarm::tickets::{CloseHook, HookFuture}`; `overlord_core::exec::{Call, Exec}`.
- Produces:
  - `swarm::panes::artifacts_dir(key: &str, dir: &Path) -> PathBuf` = `<dir>/artifacts/<key slug>`, not created; an artifact's archive is `<that>/<id>/index.html`.
  - `lavish::archive::ArchiveArtifacts { pub exec: Option<Arc<dyn Exec>> }` (`Default`: none = `RealExec::new(swarm.env)`), a `CloseHook` named `"archive artifacts"`.
  - `lavish::archive::archive_ticket(swarm: &Swarm, exec: &dyn Exec, key: &str, slug: &str) -> Result<(), Error>`: the ticket's non-archived artifacts end if open (row `ended`, `ended_ts` = now, Brief pin closed), then each is exported to `artifacts_dir(key, state)/<id>/index.html` (a folder of its own, created first) and becomes `archived` with its canonical archive path as `file`. A failure of one export leaves that row `ended`, removes that artifact's folder and goes on with the others; the result is then `Err` naming each failed id with what lavish printed (the close log line `close <slug>: archive artifacts: …`). `Tools::of` failing (no node, no install) is the same `Err`, every row left `ended`.

- [x] **Step 1: Write the failing tests** — create `crates/overlord/tests/it/lavish_archive.rs`:

```rust
//! Archiving an artifact when its ticket closes (`lavish::archive`): the export is faked by an `Exec` that writes the
//! `--out` file, so no node runs.

use crate::api_support;
use crate::lavish_support;

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use api_support::{Fixture, KEY, T0};
use lavish_support::{lavish_root, node_exec};
use overlord::lavish::archive::ArchiveArtifacts;
use overlord::lavish::store::{self, ArtifactState, NewArtifact};
use overlord::pins::{PinInput, Store as Pins};
use overlord::store::tickets::{self, Closed, NewTicket, close};
use overlord::swarm::Swarm;
use overlord::swarm::tickets::{CloseHook, TicketHooks};
use overlord_core::exec::{Call, Exec, FakeExec, Ran};
use overlord_core::levels::Level;

/// When Ann's ticket closes, and so when its open artifacts end.
const CLOSE: f64 = T0 + 100.0;

/// Node answers `--version` as the plan's `node_exec` does; an `export` call writes `<!-- exported -->` plus the source
/// to its `--out`, unless its source path contains one of `fail`.
#[derive(Debug)]
struct ExportExec {
    node: Arc<FakeExec>,
    fail: Mutex<Vec<String>>,
    exports: Mutex<Vec<Call>>,
}

impl ExportExec {
    fn new() -> Arc<ExportExec> {
        Arc::new(ExportExec {
            node: node_exec(),
            fail: Mutex::default(),
            exports: Mutex::default(),
        })
    }

    fn failing(self: &Arc<Self>, source_part: &str) {
        self.fail.lock().unwrap().push(source_part.to_owned());
    }

    fn exports(&self) -> Vec<Call> {
        self.exports.lock().unwrap().clone()
    }
}

impl Exec for ExportExec {
    fn run(&self, call: &Call) -> Ran {
        // argv: node, cli.mjs, then lavish's own arguments.
        if call.argv.get(2).map(String::as_str) != Some("export") {
            return self.node.run(call);
        }
        self.exports.lock().unwrap().push(call.clone());
        let (source, out) = (&call.argv[3], &call.argv[5]);
        assert_eq!(call.argv[4], "--out");
        if self
            .fail
            .lock()
            .unwrap()
            .iter()
            .any(|part| source.contains(part.as_str()))
        {
            return Ran::ok(format!(
                "error: \"File not found: {source}\"\ncode: NOT_FOUND\n"
            ))
            .with_code(1);
        }
        let html = std::fs::read_to_string(source).unwrap();
        std::fs::write(out, format!("<!-- exported -->{html}")).unwrap();
        Ran::ok(format!("export:\n  source: {source}\n  output: {out}\n"))
    }

    fn run_async<'a>(&'a self, call: &'a Call) -> Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
        Box::pin(std::future::ready(self.run(call)))
    }
}

/// `Ran` with another exit code, keeping its output.
trait WithCode {
    fn with_code(self, code: i32) -> Ran;
}

impl WithCode for Ran {
    fn with_code(mut self, code: i32) -> Ran {
        self.code = code;
        self
    }
}

struct Rig {
    fixture: Fixture,
    swarm: Swarm,
    exec: Arc<ExportExec>,
    /// Ann's worktree.
    tree: tempfile::TempDir,
}

/// Ann holds t1 and Bob t2, the pinned lavish install is under the root, the swarm's clock reads `CLOSE`.
fn rig() -> Rig {
    let fixture = Fixture::new();
    let mut swarm = fixture.swarm(CLOSE);
    swarm.env = lavish_root(&fixture.world);
    {
        let db = swarm.db();
        for (slug, session) in [("t1", "Ann"), ("t2", "Bob")] {
            tickets::add(
                &db,
                KEY,
                &NewTicket {
                    slug,
                    title: slug,
                    session: Some(session),
                    ..NewTicket::default()
                },
                T0,
            )
            .unwrap();
        }
    }
    Rig {
        fixture,
        swarm,
        exec: ExportExec::new(),
        tree: tempfile::tempdir().unwrap(),
    }
}

impl Rig {
    fn hook(&self) -> ArchiveArtifacts {
        ArchiveArtifacts {
            exec: Some(Arc::<ExportExec>::clone(&self.exec)),
        }
    }

    fn page(&self, rel: &str) -> PathBuf {
        let path = std::fs::canonicalize(self.tree.path()).unwrap().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, format!("<html><title>{rel}</title></html>")).unwrap();
        path
    }

    /// A published artifact with its Brief pin, as `service::publish` leaves it.
    fn publish(&self, session: &str, slug: Option<&str>, file: &Path) -> String {
        let db = self.swarm.db();
        let new = NewArtifact {
            session,
            slug,
            file,
            title: "Billing",
            lavish_key: "k1",
        };
        let (a, _) = store::publish(&db, KEY, &new, T0).unwrap();
        Pins::new(&db, KEY)
            .keep_source_pin(
                &format!("artifact:{}", a.id),
                T0,
                Some(&PinInput {
                    text: a.title.clone(),
                    links: Vec::new(),
                    cmd: None,
                    level: Level::None,
                    until: None,
                    expires_in: None,
                    doc: None,
                }),
            )
            .unwrap();
        a.id
    }

    fn close(&self, slug: &str) -> Closed {
        close(&self.swarm.db(), KEY, slug, "Lead", "closed by Lead", CLOSE).unwrap()
    }

    fn row(&self, id: &str) -> store::Artifact {
        store::get(&self.swarm.db(), KEY, id).unwrap().unwrap()
    }

    fn pin_done(&self, id: &str) -> bool {
        let done: Option<f64> = self
            .swarm
            .db()
            .conn()
            .query_row(
                "SELECT done_ts FROM pins WHERE workspace=? AND source=?",
                [KEY, &format!("artifact:{id}")],
                |r| r.get(0),
            )
            .unwrap();
        done.is_some()
    }

    /// Where an artifact's archive is: the state dir's `artifacts/<workspace slug>/<id>/index.html`, canonical.
    fn archive_of(&self, id: &str) -> PathBuf {
        let dir = self
            .fixture
            .world
            .state_dir()
            .join("artifacts/test-workspace");
        std::fs::canonicalize(dir)
            .unwrap()
            .join(id)
            .join("index.html")
    }
}

#[tokio::test]
async fn closing_a_ticket_exports_its_open_artifact_ends_it_and_points_the_row_at_the_archive() {
    let rig = rig();
    let source = rig.page(".lavish/billing/index.html");
    let id = rig.publish("Ann", Some("t1"), &source);
    let closed = rig.close("t1");
    rig.hook().run(&rig.swarm, KEY, &closed).await.unwrap();
    let archive = rig.archive_of(&id);
    let a = rig.row(&id);
    assert_eq!(
        (a.state, a.file.as_path(), a.ended_ts, a.updated_ts),
        (
            ArtifactState::Archived,
            archive.as_path(),
            Some(CLOSE),
            CLOSE
        )
    );
    assert_eq!(
        std::fs::read_to_string(&archive).unwrap(),
        format!(
            "<!-- exported -->{}",
            std::fs::read_to_string(&source).unwrap()
        )
    );
    assert!(rig.pin_done(&id), "the Brief pin closes with the artifact");
    assert!(source.is_file(), "the author's file is not touched");
    // The call: `<node> <cli.mjs> export <source> --out <archive>`, lavish's environment with telemetry off.
    let calls = rig.exec.exports();
    assert_eq!(calls.len(), 1);
    let argv = &calls[0].argv;
    assert!(
        argv[1].ends_with("lavish-axi-0.1.100/node_modules/lavish-axi/dist/cli.mjs"),
        "{argv:?}"
    );
    assert_eq!(
        argv[2..],
        [
            "export".to_owned(),
            source.to_string_lossy().into_owned(),
            "--out".to_owned(),
            a.file.to_string_lossy().into_owned()
        ]
    );
    let overlord_core::exec::CallEnv::Add(env) = &calls[0].env;
    assert_eq!(
        env.get("LAVISH_AXI_TELEMETRY").map(String::as_str),
        Some("0")
    );
}

#[tokio::test]
async fn an_artifact_ended_earlier_is_archived_with_its_own_end_time_and_only_this_tickets_are_touched()
 {
    let rig = rig();
    let ended = rig.publish("Ann", Some("t1"), &rig.page("a/index.html"));
    store::set_ended(&rig.swarm.db(), KEY, &ended, T0 + 10.0).unwrap();
    let archived = rig.publish("Ann", Some("t1"), &rig.page("b/index.html"));
    {
        let db = rig.swarm.db();
        store::set_ended(&db, KEY, &archived, T0 + 11.0).unwrap();
        store::set_archived(&db, KEY, &archived, Path::new("/elsewhere.html"), T0 + 12.0).unwrap();
    }
    let other_ticket = rig.publish("Bob", Some("t2"), &rig.page("c/index.html"));
    let main = rig.publish("Lead", None, &rig.page("d/index.html"));
    let closed = rig.close("t1");
    rig.hook().run(&rig.swarm, KEY, &closed).await.unwrap();
    let a = rig.row(&ended);
    assert_eq!(
        (a.state, a.ended_ts),
        (ArtifactState::Archived, Some(T0 + 10.0))
    );
    assert_eq!(
        rig.row(&archived).file,
        Path::new("/elsewhere.html"),
        "an archived artifact is not exported again"
    );
    for untouched in [&other_ticket, &main] {
        let a = rig.row(untouched);
        assert_eq!((a.state, a.ended_ts), (ArtifactState::Open, None));
        assert!(!rig.pin_done(untouched));
    }
    assert_eq!(rig.exec.exports().len(), 1);
}

#[tokio::test]
async fn a_failed_export_leaves_that_artifact_ended_names_it_in_the_error_and_the_others_are_still_archived()
 {
    let rig = rig();
    let bad = rig.publish("Ann", Some("t1"), &rig.page("bad/index.html"));
    let good = rig.publish("Ann", Some("t1"), &rig.page("good/index.html"));
    rig.exec.failing("/bad/");
    let closed = rig.close("t1");
    let err = rig
        .hook()
        .run(&rig.swarm, KEY, &closed)
        .await
        .unwrap_err()
        .message()
        .to_owned();
    assert!(
        err.contains(&bad) && err.contains("File not found") && !err.contains(&good),
        "{err}"
    );
    let a = rig.row(&bad);
    assert_eq!(
        (a.state, a.ended_ts, a.file.ends_with("bad/index.html")),
        (ArtifactState::Ended, Some(CLOSE), true)
    );
    assert!(
        !rig.archive_of(&bad).parent().unwrap().exists(),
        "a failed export leaves no folder behind"
    );
    assert_eq!(rig.row(&good).state, ArtifactState::Archived);
    assert!(
        rig.pin_done(&bad),
        "the pin closes with the end, not with the archive"
    );
}

#[tokio::test]
async fn without_node_or_the_install_nothing_is_exported_and_every_artifact_is_left_ended() {
    let rig = rig();
    let id = rig.publish("Ann", Some("t1"), &rig.page("a/index.html"));
    let mut swarm = rig.fixture.swarm(CLOSE);
    // The fixture's own environment: no `OVERLORD_ROOT`, so no pinned lavish and no node of the runtime's.
    swarm.env = rig.fixture.env.clone().with("PATH", "/nonexistent");
    let closed = rig.close("t1");
    let err = rig
        .hook()
        .run(&swarm, KEY, &closed)
        .await
        .unwrap_err()
        .message()
        .to_owned();
    assert!(err.contains("overlord doctor --host --fix"), "{err}");
    assert_eq!(rig.row(&id).state, ArtifactState::Ended);
    assert!(rig.exec.exports().is_empty());
}

#[tokio::test]
async fn a_ticket_without_artifacts_needs_no_node_and_the_baseline_close_carries_the_hook() {
    let rig = rig();
    let closed = rig.close("t1");
    let mut swarm = rig.fixture.swarm(CLOSE);
    swarm.env = rig.fixture.env.clone().with("PATH", "/nonexistent");
    swarm.tickets = TicketHooks {
        on_close: vec![Arc::new(rig.hook())],
    };
    // Through the close seam itself: nothing to archive, so even a host without node closes cleanly.
    assert!(rig.hook().run(&swarm, KEY, &closed).await.is_ok());
    swarm.tickets.closed(&swarm, KEY, &closed).await;
    assert!(rig.exec.exports().is_empty());
    let names: Vec<&str> = TicketHooks::baseline()
        .on_close
        .iter()
        .map(|h| h.name())
        .collect();
    assert!(names.contains(&"archive artifacts"), "{names:?}");
}
```

- [x] **Step 2: Declare the module and run the tests to verify they fail**

In `crates/overlord/tests/it/main.rs`, with the other `lavish_*` modules: `mod lavish_archive;`.

Run: `cargo nextest run --locked -p overlord --test it lavish_archive`
Expected: compile error `unresolved import overlord::lavish::archive`.

- [x] **Step 3: Implement.** `crates/overlord/src/swarm/panes.rs`, after `brief_dir`:

```rust
/// Where a workspace's archived artifacts live: `<dir>/artifacts/<key slug>`, not created; each artifact's archive is
/// `<id>/index.html` inside it. The key is a path, so it goes through the same slug as the briefs' directory: joined as it
/// is, it would replace `dir`.
pub fn artifacts_dir(key: &str, dir: &Path) -> PathBuf {
    dir.join("artifacts").join(key_slug(key))
}
```

`crates/overlord/src/lavish/mod.rs`: add `pub mod archive;`.

Create `crates/overlord/src/lavish/archive.rs`:

```rust
//! Archiving a closed ticket's artifacts: lavish's `export` inlines a page's local assets into one file, so what the user
//! reviewed outlives the worktree it was written in. A close hook of `TicketHooks::baseline()`, run inside the close,
//! before anything removes the checkout. `export` needs no lavish server, so this runs with lavish stopped.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::{Error, RealExec};

use super::service::drop_pin;
use super::store::{self, Artifact, ArtifactState};
use super::tools::Tools;
use crate::store::tickets::Closed;
use crate::swarm::Swarm;
use crate::swarm::panes::artifacts_dir;
use crate::swarm::tickets::{CloseHook, HookFuture};

/// One export's ceiling: node plus a page and its local assets.
const EXPORT_TIMEOUT: Duration = Duration::from_secs(60);
/// How much of what lavish printed a failure's message keeps.
const SAID_MAX: usize = 300;

/// The close hook that archives the closed ticket's artifacts. `exec` is how `export` runs: none means the real one.
#[derive(Debug, Default)]
pub struct ArchiveArtifacts {
    pub exec: Option<Arc<dyn Exec>>,
}

impl CloseHook for ArchiveArtifacts {
    fn name(&self) -> &'static str {
        "archive artifacts"
    }

    fn run<'a>(&'a self, swarm: &'a Swarm, key: &'a str, closed: &'a Closed) -> HookFuture<'a> {
        Box::pin(async move {
            let real;
            let exec: &dyn Exec = if let Some(exec) = &self.exec {
                exec.as_ref()
            } else {
                real = RealExec::new(swarm.env.clone());
                &real
            };
            archive_ticket(swarm, exec, key, &closed.ticket.slug).await
        })
    }
}

/// End the ticket's open artifacts, then export each non-archived one to `<state>/artifacts/<workspace slug>/<id>/index.html`.
/// A failed export leaves its row `ended`; the others go on, and the error names each failure.
pub async fn archive_ticket(
    swarm: &Swarm,
    exec: &dyn Exec,
    key: &str,
    slug: &str,
) -> Result<(), Error> {
    let pending: Vec<Artifact> = {
        let db = swarm.db();
        store::list(&db, key, None, Some(slug))?
            .into_iter()
            .filter(|a| a.state != ArtifactState::Archived)
            .collect()
    };
    if pending.is_empty() {
        return Ok(());
    }
    {
        let db = swarm.db();
        let now = swarm.now();
        for artifact in pending.iter().filter(|a| a.state == ArtifactState::Open) {
            store::set_ended(&db, key, &artifact.id, now)?;
            drop_pin(&db, key, &artifact.id, now)?;
        }
    }
    let tools = Tools::of(&swarm.env, exec)?;
    let dir = artifacts_dir(key, swarm.state_dir()?.path());
    let mut failed = Vec::new();
    for artifact in &pending {
        match export(exec, &tools, artifact, &dir).await {
            Ok(archive) => {
                let db = swarm.db();
                store::set_archived(&db, key, &artifact.id, &archive, swarm.now())?;
            }
            Err(why) => failed.push(format!("{}: {why}", artifact.id)),
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(Error::internal(format!(
            "not archived, left ended: {}",
            failed.join("; ")
        )))
    }
}

/// One `export` into the artifact's own folder, `<dir>/<id>/index.html` (lavish serves a page's whole folder, so no two
/// archives share one): the archive's canonical path, or what went wrong. A failure removes the folder.
async fn export(
    exec: &dyn Exec,
    tools: &Tools,
    artifact: &Artifact,
    dir: &Path,
) -> Result<PathBuf, String> {
    let folder = dir.join(&artifact.id);
    // `export` writes its output without creating the folder. Canonical, so the path lavish is told, the path the row
    // keeps and the path the clean later compares are one.
    tokio::fs::create_dir_all(&folder)
        .await
        .map_err(|e| format!("{}: {e}", folder.display()))?;
    let folder = tokio::fs::canonicalize(&folder)
        .await
        .map_err(|e| format!("{}: {e}", folder.display()))?;
    let out = folder.join("index.html");
    let args = [
        "export".to_owned(),
        artifact.file.to_string_lossy().into_owned(),
        "--out".to_owned(),
        out.to_string_lossy().into_owned(),
    ];
    let mut call = Call::new(tools.argv(&args)).timeout(EXPORT_TIMEOUT);
    for (name, value) in tools.env() {
        call = call.env_add(&name, value);
    }
    let ran = exec.run_async(&call).await;
    if ran.timed_out || ran.code != 0 || !out.is_file() {
        let _ = tokio::fs::remove_dir_all(&folder).await;
        if ran.timed_out {
            return Err(format!(
                "export timed out after {} s",
                EXPORT_TIMEOUT.as_secs()
            ));
        }
        let said: String = format!("{}\n{}", ran.out.trim(), ran.err.trim())
            .trim()
            .chars()
            .take(SAID_MAX)
            .collect();
        return Err(format!("export exited {}: {said}", ran.code));
    }
    Ok(out)
}
```

`crates/overlord/src/swarm/tickets.rs`, `baseline()`: insert the hook before the holder's retirement:

```rust
            on_close: vec![
                Arc::new(crate::hindsight::hooks::RetainOutcome),
                Arc::new(TodoLinks),
                Arc::new(crate::lavish::archive::ArchiveArtifacts::default()),
                Arc::new(crate::swarm::retire_on_close::RetireSession),
            ],
```

and the doc comment above it: `…retain (18), todos (15), the ticket's artifacts' archive, the holder's retirement.`

`crates/overlord/tests/it/tickets.rs`, in `a_failing_hook_neither_undoes_the_close_nor_skips_the_next_hook`, the expected names become:

```rust
        ["hindsight retain", "linked todos", "archive artifacts", "retire-session"]
```

- [x] **Step 4: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord --test it lavish_archive tickets::`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/overlord/src crates/overlord/tests/it/lavish_archive.rs crates/overlord/tests/it/main.rs crates/overlord/tests/it/tickets.rs
git commit -m "feat(lavish): archive a closed ticket's artifacts with lavish export"
```

---

### Task 3: The daily `artifacts-clean` job

**Files:**
- Create: `crates/overlord/src/lavish/clean.rs`
- Modify: `crates/overlord/src/lavish/mod.rs` (`pub mod clean;`)
- Modify: `crates/overlord/src/jobs/actions.rs`, `crates/overlord/src/jobs/handlers.rs`
- Modify: `crates/overlord/src/daemon/boot.rs` (`ScheduleSlot::Artifacts`), `crates/overlord/src/daemon/compose.rs` (the slot's step)
- Modify: `crates/overlord/tests/it/{cron,jobs,daemon_loops}.rs`, `crates/overlord-testkit/goldens/cli/{cron-add-unknown-action/stdout,help/overlord__job__enqueue/stdout,usage-invalid-choice-long/stderr}`
- Test: `crates/overlord/tests/it/lavish_clean.rs`; `crates/overlord/tests/it/main.rs` (`mod lavish_clean;`)

**Interfaces:**
- Consumes: Task 1's `store::{ended_before, delete}`; PR 2's `store::{Artifact, ArtifactState}`; `jobs::{JobDeps, JobHandler, JobPayload, handler}`; `cron::seed::{CronSeed, ensure_host_cron}`; `store::workspaces::host_workspace`; `StateDir::resolve`.
- Produces (module `crate::lavish::clean`):
  - `pub const ARTIFACTS_CRON: &str = "artifacts-clean"`, `pub const ARTIFACTS_SCHEDULE: &str = "17 4 * * *"` (daily, 04:17), `pub const KEEP_SECONDS: f64 = 2_592_000.0` (30 days).
  - `pub fn clean(db: &Db, state: &Path, now: f64) -> Result<Value, Error>`: for each `store::ended_before(db, now - KEEP_SECONDS)` row: an `archived` row whose file is `<state>/artifacts/<slug>/<id>/index.html` (its folder under `<state>/artifacts` and named by the row's id) loses that whole folder first (a missing folder is fine; any other failure keeps the row and logs it); an `ended` row's file (the author's source in a worktree) and any other archived file are never touched; then the row is deleted. Answers `{"rows": <deleted>, "archives": <folders removed>}`.
  - `pub async fn artifacts_clean(p: JobPayload, deps: JobDeps) -> Result<Value, Error>` (job action `artifacts.clean`): `clean` on its own db handle, in the blocking pool, at `deps.clock.now()`.
  - `pub fn lavish_handlers() -> Vec<(&'static str, JobHandler)>`.
  - `pub fn ensure_artifacts_schedule(db: &Db, env: &Env, now: f64) -> Result<String, Error>`: `ensure_host_cron` of the row in `host_workspace(db, env, "OVERLORD_ARTIFACTS_WORKSPACE")`; `present`, `added` or `not added: …`.
  - `JOB_ACTIONS` is `[&str; 8]` with `"artifacts.clean"`; `ScheduleSlot::Artifacts` runs `ensure_artifacts_schedule`.

- [x] **Step 1: Write the failing tests** — create `crates/overlord/tests/it/lavish_clean.rs`:

```rust
//! The daily clean of artifacts (`lavish::clean`): rows and archive folders go 30 days after `ended_ts`, by the
//! injected clock.

use crate::api_support;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use api_support::{Fixture, KEY, T0};
use overlord::jobs::JobDeps;
use overlord::lavish::clean::{
    ARTIFACTS_CRON, ARTIFACTS_SCHEDULE, KEEP_SECONDS, artifacts_clean, clean,
    ensure_artifacts_schedule,
};
use overlord::lavish::store;
use overlord::rpc::fake::FakeHost;
use overlord_core::FixedClock;
use overlord_db::Db;
use serde_json::{Map, json};

const DAY: f64 = 86_400.0;
const NOW: f64 = T0 + 100.0 * DAY;

fn insert(db: &Db, id: &str, state: &str, file: &Path, ended: Option<f64>) {
    db.conn()
        .execute(
            "INSERT INTO artifacts (workspace, id, session, slug, file, title, lavish_key, state, created_ts, updated_ts, ended_ts)
             VALUES (?, ?, 'Ann', 't1', ?, 'Billing', 'k', ?, 1, 1, ?)",
            rusqlite::params![KEY, id, file.to_string_lossy(), state, ended],
        )
        .unwrap();
}

fn ids(db: &Db) -> Vec<String> {
    let mut ids: Vec<String> = store::list(db, KEY, None, None)
        .unwrap()
        .into_iter()
        .map(|a| a.id)
        .collect();
    ids.sort();
    ids
}

struct Rig {
    fixture: Fixture,
    state: PathBuf,
    /// A worktree: the source files of `ended` rows.
    tree: tempfile::TempDir,
}

fn rig() -> Rig {
    let fixture = Fixture::new();
    let state = fixture.world.state_dir();
    Rig {
        fixture,
        state,
        tree: tempfile::tempdir().unwrap(),
    }
}

impl Rig {
    /// An archive as `lavish::archive` writes it: `<state>/artifacts/test-workspace/<folder>/index.html`, with a second
    /// file beside it to show the whole folder goes. The canonical path of `index.html`.
    fn archive(&self, folder: &str) -> PathBuf {
        let dir = self.state.join("artifacts/test-workspace").join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("index.html"), "<html>archived</html>").unwrap();
        std::fs::write(dir.join("note.txt"), "beside it").unwrap();
        std::fs::canonicalize(dir.join("index.html")).unwrap()
    }

    fn source(&self, name: &str) -> PathBuf {
        let file = self.tree.path().join(name);
        std::fs::write(&file, "<html>source</html>").unwrap();
        file
    }
}

fn folder(file: &Path) -> &Path {
    file.parent().unwrap()
}

#[test]
fn clean_deletes_what_ended_thirty_days_ago_and_only_the_archive_folders_it_made() {
    let rig = rig();
    let db = rig.fixture.open_db();
    let old = NOW - KEEP_SECONDS - DAY;
    let (gone, boundary, kept) = (
        rig.archive("art-aaaaaaaa"),
        rig.archive("art-ffffffff"),
        rig.archive("art-bbbbbbbb"),
    );
    insert(&db, "art-aaaaaaaa", "archived", &gone, Some(old));
    insert(
        &db,
        "art-ffffffff",
        "archived",
        &boundary,
        Some(NOW - KEEP_SECONDS),
    );
    insert(
        &db,
        "art-bbbbbbbb",
        "archived",
        &kept,
        Some(NOW - KEEP_SECONDS + 1.0),
    );
    let source = rig.source("ended.html");
    insert(&db, "art-cccccccc", "ended", &source, Some(old));
    insert(&db, "art-dddddddd", "open", &rig.source("open.html"), None);
    // An archived row whose file is not one the archive made: the row goes, the file is nobody's to delete.
    let outside = rig.source("outside.html");
    insert(&db, "art-eeeeeeee", "archived", &outside, Some(old));
    // An archive already gone from disk does not keep its row.
    insert(
        &db,
        "art-hhhhhhhh",
        "archived",
        &rig.state
            .join("artifacts/test-workspace/art-hhhhhhhh/index.html"),
        Some(old),
    );
    // An archived row pointing into a folder that is not named by its id: the folder is not this row's to delete.
    let foreign = rig.archive("shared");
    insert(&db, "art-iiiiiiii", "archived", &foreign, Some(old));

    let out = clean(&db, &rig.state, NOW).unwrap();

    assert_eq!(out, json!({ "rows": 6, "archives": 2 }));
    assert_eq!(ids(&db), ["art-bbbbbbbb", "art-dddddddd"]);
    assert!(
        !folder(&gone).exists() && !folder(&boundary).exists(),
        "30 days after ended_ts, inclusive: the whole folder"
    );
    assert!(kept.exists(), "29 days and 23 h 59 min 59 s: kept");
    assert!(
        source.exists() && outside.exists() && foreign.exists(),
        "nothing that is not an archive folder of the row's goes"
    );
}

#[test]
fn an_archive_folder_that_cannot_be_removed_keeps_its_row_for_the_next_day() {
    use std::os::unix::fs::PermissionsExt as _;
    let rig = rig();
    let db = rig.fixture.open_db();
    // A folder its files cannot be unlinked from (not run as root: root ignores the mode).
    let stuck = rig.archive("art-gggggggg");
    std::fs::set_permissions(folder(&stuck), std::fs::Permissions::from_mode(0o555)).unwrap();
    insert(
        &db,
        "art-gggggggg",
        "archived",
        &stuck,
        Some(NOW - KEEP_SECONDS - 1.0),
    );
    insert(
        &db,
        "art-aaaaaaaa",
        "ended",
        &rig.source("e.html"),
        Some(NOW - KEEP_SECONDS - 1.0),
    );
    let out = clean(&db, &rig.state, NOW).unwrap();
    std::fs::set_permissions(folder(&stuck), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(out, json!({ "rows": 1, "archives": 0 }));
    assert_eq!(ids(&db), ["art-gggggggg"]);
    assert!(stuck.exists());
}

#[tokio::test]
async fn the_job_cleans_on_the_injected_clock_through_its_own_db_handle() {
    let rig = rig();
    let db = rig.fixture.open_db();
    let file = rig.archive("art-aaaaaaaa");
    insert(&db, "art-aaaaaaaa", "archived", &file, Some(T0));
    let shared = Arc::new(Mutex::new(rig.fixture.open_db()));
    let deps = |now: f64| JobDeps {
        db: Arc::clone(&shared),
        notify: Arc::new(overlord::notice::RecordingNotify::default()),
        env: rig.fixture.env.clone(),
        clock: Arc::new(FixedClock::new(now)),
        rpc: Arc::new(FakeHost::down()),
    };
    // Twenty-nine days on: nothing.
    let early = artifacts_clean(Map::new(), deps(T0 + 29.0 * DAY))
        .await
        .unwrap();
    assert_eq!(early, json!({ "rows": 0, "archives": 0 }));
    assert!(file.exists());
    let late = artifacts_clean(Map::new(), deps(T0 + 30.0 * DAY))
        .await
        .unwrap();
    assert_eq!(late, json!({ "rows": 1, "archives": 1 }));
    assert!(!folder(&file).exists());
    assert_eq!(ids(&db), Vec::<String>::new());
}

#[test]
fn the_cron_row_is_seeded_once_daily_and_an_edited_one_is_left_alone() {
    let rig = rig();
    let db = rig.fixture.open_db();
    let env = rig
        .fixture
        .env
        .clone()
        .with("OVERLORD_ARTIFACTS_WORKSPACE", KEY);
    assert_eq!(ensure_artifacts_schedule(&db, &env, T0).unwrap(), "added");
    let row = |db: &Db| -> (String, String, String, i64) {
        db.conn()
            .query_row(
                "SELECT workspace, schedule, action, enabled FROM crons WHERE name=?",
                [ARTIFACTS_CRON],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap()
    };
    assert_eq!(
        row(&db),
        (
            KEY.to_owned(),
            ARTIFACTS_SCHEDULE.to_owned(),
            "artifacts.clean".to_owned(),
            1
        )
    );
    assert_eq!(ARTIFACTS_SCHEDULE, "17 4 * * *");
    assert_eq!(
        ensure_artifacts_schedule(&db, &env, T0 + 1.0).unwrap(),
        "present"
    );
    db.conn()
        .execute("UPDATE crons SET enabled=0 WHERE name=?", [ARTIFACTS_CRON])
        .unwrap();
    assert_eq!(
        ensure_artifacts_schedule(&db, &env, T0 + 2.0).unwrap(),
        "present"
    );
    assert_eq!(row(&db).3, 0);
}

#[test]
fn the_action_is_declared_and_the_lavish_table_registers_it() {
    assert!(overlord::jobs::actions::JOB_ACTIONS.contains(&"artifacts.clean"));
    let registered: Vec<&str> = overlord::jobs::handlers::tables()
        .iter()
        .flatten()
        .map(|(name, _)| *name)
        .collect();
    assert!(registered.contains(&"artifacts.clean"), "{registered:?}");
}
```

- [x] **Step 2: Declare the module and run the tests to verify they fail**

In `crates/overlord/tests/it/main.rs`, with the other `lavish_*` modules: `mod lavish_clean;`.

Run: `cargo nextest run --locked -p overlord --test it lavish_clean`
Expected: compile error `unresolved import overlord::lavish::clean`.

- [x] **Step 3: Implement.** `crates/overlord/src/lavish/mod.rs`: add `pub mod clean;`. Create `crates/overlord/src/lavish/clean.rs`:

```rust
//! The daily clean of artifacts: an artifact is kept 30 days after it ended, then its row and, for an archived one,
//! the archive folder `lavish::archive` wrote go. The `artifacts-clean` cron row fires the `artifacts.clean` job.

use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use overlord_core::state::StateDir;
use overlord_core::{Env, Error};
use overlord_db::Db;
use serde_json::{Map, Value, json};

use super::store::{self, Artifact, ArtifactState};
use crate::cron::seed::{CronSeed, ensure_host_cron};
use crate::jobs::{JobDeps, JobHandler, JobPayload, handler};
use crate::store::workspaces::host_workspace;

pub const ARTIFACTS_CRON: &str = "artifacts-clean";
pub const ARTIFACTS_SCHEDULE: &str = "17 4 * * *";
/// 30 days.
pub const KEEP_SECONDS: f64 = 2_592_000.0;

/// Delete the rows that ended at least [`KEEP_SECONDS`] before `now`, and the archive folders of the archived ones. A
/// folder is removed only when it is the row's own, `<state>/artifacts/<slug>/<id>/` holding `index.html`: an `ended`
/// row still points at the author's own file. A folder that cannot be removed keeps its row, to be tried at the next run.
pub fn clean(db: &Db, state: &Path, now: f64) -> Result<Value, Error> {
    let archives = state.join("artifacts");
    let archives = std::fs::canonicalize(&archives).unwrap_or(archives);
    let (mut rows, mut removed) = (0_u64, 0_u64);
    for artifact in store::ended_before(db, now - KEEP_SECONDS)? {
        if let Some(folder) = own_folder(&artifact, &archives) {
            match std::fs::remove_dir_all(folder) {
                Ok(()) => removed += 1,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    tracing::info!(
                        "overlordd: artifacts-clean: {}: {}: {e}",
                        artifact.id,
                        folder.display()
                    );
                    continue;
                }
            }
        }
        if store::delete(db, &artifact.workspace, &artifact.id)? {
            rows += 1;
        }
    }
    Ok(json!({ "rows": rows, "archives": removed }))
}

/// The archive folder `lavish::archive` wrote for `artifact`: an archived row's `<archives>/<slug>/<id>/index.html`,
/// its folder named by the row's id. None for anything else.
fn own_folder<'a>(artifact: &'a Artifact, archives: &Path) -> Option<&'a Path> {
    let folder = artifact.file.parent()?;
    let own = artifact.state == ArtifactState::Archived
        && artifact
            .file
            .file_name()
            .is_some_and(|name| name == "index.html")
        && folder
            .file_name()
            .is_some_and(|name| name == artifact.id.as_str())
        && folder.parent().and_then(Path::parent) == Some(archives);
    own.then_some(folder)
}

/// `artifacts.clean`: payload `{}`; `{rows, archives}`. The sync file work runs in the blocking pool on its own db handle.
pub async fn artifacts_clean(_p: JobPayload, deps: JobDeps) -> Result<Value, Error> {
    let db_path: PathBuf = deps
        .db
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .path()
        .to_owned();
    let state = StateDir::resolve(&deps.env)?.path().to_owned();
    let now = deps.clock.now();
    let env = deps.env.clone();
    tokio::task::spawn_blocking(move || {
        let db = Db::open(&db_path, &env)?;
        clean(&db, &state, now)
    })
    .await
    .map_err(Error::internal)?
}

/// The job table this layer adds.
pub fn lavish_handlers() -> Vec<(&'static str, JobHandler)> {
    vec![("artifacts.clean", handler(artifacts_clean))]
}

/// overlordd's start: add the daily `artifacts-clean` row to the host workspace (`OVERLORD_ARTIFACTS_WORKSPACE`,
/// `host_workspace`) if no workspace has one. An edited or disabled row is left as it is.
pub fn ensure_artifacts_schedule(db: &Db, env: &Env, now: f64) -> Result<String, Error> {
    let row = CronSeed {
        name: ARTIFACTS_CRON.to_owned(),
        schedule: ARTIFACTS_SCHEDULE.to_owned(),
        action: "artifacts.clean".to_owned(),
        args: Map::new(),
    };
    ensure_host_cron(
        db,
        &host_workspace(db, env, "OVERLORD_ARTIFACTS_WORKSPACE")?,
        &row,
        now,
    )
}
```

`crates/overlord/src/jobs/actions.rs`: the array becomes `[&str; 8]` with `"artifacts.clean",` appended after `"upgrade.advise",`.

`crates/overlord/src/jobs/handlers.rs`: add `use crate::lavish::clean::lavish_handlers;` and `lavish_handlers(),` as the last entry of `tables()`; its doc comment ends `…then layer 18's, the upgrade advisor's and the artifacts' clean.`

`crates/overlord/src/daemon/boot.rs`: `ScheduleSlot` gains `Artifacts` after `Upgrade`.

`crates/overlord/src/daemon/compose.rs`: after the `ScheduleSlot::Upgrade` step in `early`:

```rust
    early.startup.set(
        ScheduleSlot::Artifacts,
        "artifacts",
        Box::new(|db, env, now| {
            Box::pin(async move {
                let db = db.lock().unwrap_or_else(PoisonError::into_inner);
                crate::lavish::clean::ensure_artifacts_schedule(&db, &env, now).map(Value::String)
            })
        }),
    );
```

- [x] **Step 4: Update the assertions the new action changes**

The refusals list the declared actions sorted, so `artifacts.clean` comes first. In `crates/overlord/tests/it/cron.rs` (two strings, lines 278 and 588) and `crates/overlord/tests/it/jobs.rs` (line 743) replace `one of backup.run, followup.order,` with `one of artifacts.clean, backup.run, followup.order,` (the `jobs.rs` string keeps its `\` line break after `notify.sync, `).

In `crates/overlord/tests/it/daemon_loops.rs`, extend `the_composed_start_adds_the_notify_and_upgrade_rows` (rename it `…_notify_upgrade_and_artifacts_rows`) with, after the upgrade assertion:

```rust
    let artifacts: (String, String, String) = db
        .conn()
        .query_row(
            "SELECT workspace, action, schedule FROM crons WHERE name='artifacts-clean'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        artifacts,
        (KEY.to_owned(), "artifacts.clean".to_owned(), "17 4 * * *".to_owned())
    );
```

Re-bless the three goldens that print the action list, and read each diff (only `artifacts.clean` and the re-wrapped lines may change):

```bash
just golden-bless cron-add-unknown-action overlord__job__enqueue usage-invalid-choice-long
git diff --stat crates/overlord-testkit/goldens
```

- [x] **Step 5: Run to verify they pass**

Run: `cargo nextest run --locked -p overlord --test it lavish_clean cron:: jobs:: daemon_loops goldens::`
Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add crates/overlord/src crates/overlord/tests/it crates/overlord-testkit/goldens
git commit -m "feat(lavish): the daily artifacts-clean job"
```

---

### Task 4: `just lavish-pin <version>`

**Files:**
- Create: `scripts/lavish-pin.ts`, `scripts/lavish-pin.test.ts`
- Modify: `justfile` (the recipe, after `skill-pin`)

**Interfaces:**
- Consumes: PR 2's `packaging/lavish/package.json`, `packaging/lavish/package-lock.json` and the `npm lavish-axi` row of `packaging/pins.lock` (`npm lavish-axi <version> <sha256> lavish-axi need=design bin=… probe=… check=…`); `bun`. No `jq`, `awk` or `shasum`.
- Produces (module `scripts/lavish-pin.ts`, run as `bun scripts/lavish-pin.ts <x.y.z>` from the repository root, and by `just lavish-pin <version>`; it follows the repository's scripts convention, `scripts/eval-scrub.ts` with `scripts/eval-scrub.test.ts`, run by `bun test scripts/`):
  - `class PinError extends Error`;
  - `type Options = { repo: string; root: string; version: string; env: Readonly<Record<string, string | undefined>> }`;
  - `findNpm(root: string, path: string): string | undefined`: `<root>/bin/npm`, then the first `PATH` entry holding an executable `npm` (the order `doctor --host` finds a tool in);
  - `repinRow(pins: string, version: string, sum: string): string`: the text of `packaging/pins.lock` with the `npm lavish-axi` row's version (field 3) and checksum (field 4) replaced; `PinError` when there is no such row;
  - `lockProblem(lock: Lock, version: string): string | undefined`: why a lockfile is not acceptable (not v3, `node_modules/lavish-axi` not at `version`, a package other than a link without an `integrity`);
  - `pin(o: Options): Promise<string>`: refuses a version that is not `x.y.z`; works in a scratch folder (the manifest with the new version and the current lockfile copied there, `npm install --package-lock-only --ignore-scripts --no-audit --no-fund` run there with npm's folder first on `PATH`); only when `lockProblem` finds nothing does it write `package.json`, `package-lock.json` and the row (the lockfile's sha256). Any failure throws a `PinError` and leaves the repository as it was. Answers `npm lavish-axi <version> <sha256>`;
  - `main(argv, env, cwd): Promise<number>`: `pin` with `root` = `$OVERLORD_ROOT`, else `~/.local/share/overlord`; prints the answer, or `lavish-pin: <message>` on stderr and returns 1.

- [x] **Step 1: Write the failing tests** — create `scripts/lavish-pin.test.ts`:

```ts
// `bun test scripts/`: the lavish pin bump, through its exported functions and as the CLI, in a scratch repository whose
// runtime root holds a fake npm. The fake "resolves" package.json's lavish-axi into the lockfile and logs its arguments.
import { afterEach, describe, expect, test as it } from "bun:test";
import { createHash } from "node:crypto";
import { chmod, mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import process from "node:process";
import { findNpm, lockProblem, main, PinError, pin, repinRow } from "./lavish-pin.ts";

const ROW_TAIL =
  "lavish-axi need=design bin=node_modules/lavish-axi/dist/cli.mjs probe=lavish-axi check=node {path} --version";
const PINS = `# header\nbinary bun 1.4.4 aa https://x/bun need=hard\nnpm lavish-axi 0.1.100 0000 ${ROW_TAIL}\nskill lavish 0.1.100 bb vendored\n`;
const PACKAGE = `{\n  "name": "overlord-lavish",\n  "version": "0.0.0",\n  "private": true,\n  "dependencies": {\n    "lavish-axi": "0.1.100"\n  }\n}\n`;
const OLD_LOCK = `{"lockfileVersion":3,"packages":{"":{},"node_modules/lavish-axi":{"version":"0.1.100","integrity":"sha512-old"}}}`;
const FAKE_NPM = `#!/usr/bin/env bun
import { readFileSync, writeFileSync } from "node:fs";
writeFileSync(\`\${process.env.OVERLORD_ROOT}/npm-args\`, process.argv.slice(2).join(" "));
const asked = JSON.parse(readFileSync("package.json", "utf8")).dependencies["lavish-axi"];
const version = process.env.FAKE_NPM_RESOLVES ?? asked;
writeFileSync("package-lock.json", JSON.stringify({ lockfileVersion: 3, packages: { "": {}, "node_modules/lavish-axi": { version, integrity: "sha512-new" } } }));
`;
const BROKEN_NPM = "#!/bin/sh\necho 'npm error network' >&2\nexit 1\n";

let dir = "";

afterEach(async () => {
  await rm(dir, { force: true, recursive: true });
});

type Scratch = { repo: string; root: string; env: Record<string, string | undefined> };

async function scratch(npm: string = FAKE_NPM): Promise<Scratch> {
  dir = await mkdtemp(join(tmpdir(), "lavish-pin-"));
  const repo = join(dir, "repo");
  const root = join(dir, "root");
  await mkdir(join(repo, "packaging/lavish"), { recursive: true });
  await mkdir(join(root, "bin"), { recursive: true });
  await writeFile(join(repo, "packaging/lavish/package.json"), PACKAGE);
  await writeFile(join(repo, "packaging/lavish/package-lock.json"), OLD_LOCK);
  await writeFile(join(repo, "packaging/pins.lock"), PINS);
  await writeFile(join(root, "bin/npm"), npm);
  await chmod(join(root, "bin/npm"), 0o755);
  return { repo, root, env: { ...process.env, OVERLORD_ROOT: root, FAKE_NPM_RESOLVES: undefined } };
}

async function files(s: Scratch): Promise<string[]> {
  return await Promise.all(
    [
      "packaging/lavish/package.json",
      "packaging/lavish/package-lock.json",
      "packaging/pins.lock",
    ].map((f) => readFile(join(s.repo, f), "utf8")),
  );
}

describe("repinRow", () => {
  it("rewrites the version and checksum of the lavish row and nothing else", () => {
    expect(repinRow(PINS, "0.2.0", "abc")).toBe(PINS.replace("0.1.100 0000", "0.2.0 abc"));
  });
  it("refuses a pins.lock without the row", () => {
    expect(() => repinRow("npm other 1.0.0 x y\n", "0.2.0", "abc")).toThrow(PinError);
  });
});

describe("lockProblem", () => {
  const lock = (packages: Record<string, object>, lockfileVersion = 3) => ({
    lockfileVersion,
    packages,
  });
  const lavish = (version: string) => ({
    "node_modules/lavish-axi": { version, integrity: "sha512-x" },
  });
  it("accepts a v3 lockfile that pins lavish with an integrity on every package, links excepted", () => {
    expect(
      lockProblem(
        lock({ "": {}, ...lavish("0.2.0"), "node_modules/self": { link: true } }),
        "0.2.0",
      ),
    ).toBeUndefined();
  });
  it("names a v2 lockfile, another lavish version and a package without integrity", () => {
    for (const bad of [
      lock({ "": {}, ...lavish("0.2.0") }, 2),
      lock({ "": {}, ...lavish("0.1.100") }),
      lock({ "": {}, ...lavish("0.2.0"), "node_modules/x": { version: "1.0.0" } }),
    ]) {
      expect(lockProblem(bad, "0.2.0")).toContain("does not pin lavish-axi 0.2.0");
    }
  });
});

describe("findNpm", () => {
  it("takes the runtime's bin first, then PATH, else nothing", async () => {
    const s = await scratch();
    expect(findNpm(s.root, "/nonexistent")).toBe(join(s.root, "bin/npm"));
    const other = join(dir, "other");
    await mkdir(other);
    await writeFile(join(other, "npm"), "#!/bin/sh\n");
    await chmod(join(other, "npm"), 0o755);
    expect(findNpm(join(dir, "empty"), `/nonexistent:${other}`)).toBe(join(other, "npm"));
    expect(findNpm(join(dir, "empty"), "/nonexistent")).toBeUndefined();
  });
});

describe("pin", () => {
  it("rewrites the manifest, regenerates the lockfile and writes the row with the lockfile's sha256", async () => {
    const s = await scratch();
    const said = await pin({ env: s.env, repo: s.repo, root: s.root, version: "0.2.0" });
    const [manifest, lock, pins] = await files(s);
    expect(JSON.parse(manifest ?? "")).toEqual({
      dependencies: { "lavish-axi": "0.2.0" },
      name: "overlord-lavish",
      private: true,
      version: "0.0.0",
    });
    expect(lock).toContain('"version":"0.2.0"');
    const sum = createHash("sha256")
      .update(lock ?? "")
      .digest("hex");
    expect(pins).toBe(PINS.replace("0.1.100 0000", `0.2.0 ${sum}`));
    expect(said).toBe(`npm lavish-axi 0.2.0 ${sum}`);
    expect(await readFile(join(s.root, "npm-args"), "utf8")).toBe(
      "install --package-lock-only --ignore-scripts --no-audit --no-fund",
    );
  });

  it("changes nothing for a refused version, a lockfile of another version, a missing row or a failed npm", async () => {
    const s = await scratch();
    const before = await files(s);
    await expect(
      pin({ env: s.env, repo: s.repo, root: s.root, version: "latest" }),
    ).rejects.toThrow("'latest' is no x.y.z");
    await expect(
      pin({
        env: { ...s.env, FAKE_NPM_RESOLVES: "9.9.9" },
        repo: s.repo,
        root: s.root,
        version: "0.2.0",
      }),
    ).rejects.toThrow("does not pin lavish-axi 0.2.0");
    expect(await files(s)).toEqual(before);
    await writeFile(join(s.repo, "packaging/pins.lock"), "npm other 1.0.0 x y\n");
    await expect(pin({ env: s.env, repo: s.repo, root: s.root, version: "0.2.0" })).rejects.toThrow(
      "no npm lavish-axi row",
    );

    const broken = await scratch(BROKEN_NPM);
    const brokenBefore = await files(broken);
    await expect(
      pin({ env: broken.env, repo: broken.repo, root: broken.root, version: "0.2.0" }),
    ).rejects.toThrow("npm error network");
    expect(await files(broken)).toEqual(brokenBefore);
  });
});

describe("the CLI", () => {
  it("prints the new row's version and sum, or the refusal and exit 1", async () => {
    const s = await scratch();
    const run = async (version: string) => {
      const proc = Bun.spawn(["bun", join(import.meta.dir, "lavish-pin.ts"), version], {
        cwd: s.repo,
        env: s.env,
        stderr: "pipe",
        stdout: "pipe",
      });
      const [out, err, code] = await Promise.all([
        new Response(proc.stdout).text(),
        new Response(proc.stderr).text(),
        proc.exited,
      ]);
      return { code, err, out };
    };
    const bad = await run("latest");
    expect([bad.code, bad.err.trim()]).toEqual([1, "lavish-pin: 'latest' is no x.y.z"]);
    const ok = await run("0.2.0");
    expect(ok.code).toBe(0);
    expect(ok.out).toMatch(/^npm lavish-axi 0\.2\.0 [0-9a-f]{64}\n$/u);
  });

  it("main answers 1 for a PinError", async () => {
    const s = await scratch();
    expect(await main(["latest"], s.env, s.repo)).toBe(1);
  });
});
```

- [x] **Step 2: Run to verify they fail**

Run: `bun test scripts/lavish-pin.test.ts`
Expected: FAIL (`Cannot find module './lavish-pin.ts'`).

- [x] **Step 3: Implement.** Create `scripts/lavish-pin.ts`:

```ts
/**
 * `bun scripts/lavish-pin.ts <x.y.z>`: the mechanical half of a lavish-axi pin bump (README "Requirements"), from the
 * repository root. Rewrites packaging/lavish/package.json, regenerates packaging/lavish/package-lock.json with the npm
 * the doctor finds (`$OVERLORD_ROOT/bin`, else `~/.local/share/overlord/bin`, then `PATH`), and writes the version and the
 * lockfile's sha256 into the `npm lavish-axi` row of packaging/pins.lock. Nothing is written unless the new lockfile is
 * v3, pins lavish-axi at the version and gives every package its `integrity`.
 */
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { accessSync, constants, statSync } from "node:fs";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { homedir, tmpdir } from "node:os";
import { delimiter, dirname, join } from "node:path";
import process from "node:process";

const VERSION = /^\d+\.\d+\.\d+$/u;
const NPM_ARGS = ["install", "--package-lock-only", "--ignore-scripts", "--no-audit", "--no-fund"];

export class PinError extends Error {}

export type Options = {
  readonly repo: string;
  readonly root: string;
  readonly version: string;
  readonly env: Readonly<Record<string, string | undefined>>;
};

type LockPackage = {
  readonly version?: unknown;
  readonly integrity?: unknown;
  readonly link?: unknown;
};
type Lock = {
  readonly lockfileVersion?: unknown;
  readonly packages?: Readonly<Record<string, LockPackage>>;
};

function isExecutable(file: string): boolean {
  try {
    accessSync(file, constants.X_OK);
    return statSync(file).isFile();
  } catch {
    return false;
  }
}

/** `<root>/bin/npm`, else the first `PATH` entry holding an executable `npm`. */
export function findNpm(root: string, path: string): string | undefined {
  const folders = [join(root, "bin"), ...path.split(delimiter).filter((entry) => entry !== "")];
  return folders.map((folder) => join(folder, "npm")).find(isExecutable);
}

/** `pins` with the `npm lavish-axi` row's version and checksum replaced; throws when there is no such row. */
export function repinRow(pins: string, version: string, sum: string): string {
  let found = false;
  const text = pins
    .split("\n")
    .map((line) => {
      const fields = line.split(/\s+/u);
      if (fields[0] !== "npm" || fields[1] !== "lavish-axi") {
        return line;
      }
      found = true;
      fields[2] = version;
      fields[3] = sum;
      return fields.join(" ");
    })
    .join("\n");
  if (!found) {
    throw new PinError("packaging/pins.lock has no npm lavish-axi row");
  }
  return text;
}

/** Why `lock` cannot be the lavish lockfile at `version`, or undefined. */
export function lockProblem(lock: Lock, version: string): string | undefined {
  const packages = lock.packages ?? {};
  const sound =
    lock.lockfileVersion === 3 &&
    packages["node_modules/lavish-axi"]?.version === version &&
    Object.entries(packages).every(
      ([path, p]) => path === "" || p.link === true || typeof p.integrity === "string",
    );
  return sound
    ? undefined
    : `the new lockfile does not pin lavish-axi ${version} with an integrity on every package`;
}

async function slurp(path: string): Promise<string> {
  try {
    return await readFile(path, "utf8");
  } catch {
    throw new PinError(`cannot read ${path}: run it from the repository root`);
  }
}

/** Bump the pin to `o.version`; answers the new row's `npm lavish-axi <version> <sha256>`. */
export async function pin(o: Options): Promise<string> {
  if (!VERSION.test(o.version)) {
    throw new PinError(`'${o.version}' is no x.y.z`);
  }
  const dir = join(o.repo, "packaging/lavish");
  const target = {
    lock: join(dir, "package-lock.json"),
    manifest: join(dir, "package.json"),
    pins: join(o.repo, "packaging/pins.lock"),
  };
  const manifest = JSON.parse(await slurp(target.manifest)) as {
    dependencies?: Record<string, string>;
  };
  const lockBefore = await slurp(target.lock);
  const pins = await slurp(target.pins);
  repinRow(pins, o.version, "");
  const path = o.env["PATH"] ?? "";
  const npm = findNpm(o.root, path);
  if (npm === undefined) {
    throw new PinError(
      `no npm in ${join(o.root, "bin")} or on PATH: run overlord doctor --host --fix`,
    );
  }
  manifest.dependencies = { ...manifest.dependencies, "lavish-axi": o.version };
  const manifestText = `${JSON.stringify(manifest, null, 2)}\n`;
  const work = await mkdtemp(join(tmpdir(), "lavish-pin-"));
  try {
    await writeFile(join(work, "package.json"), manifestText);
    await writeFile(join(work, "package-lock.json"), lockBefore);
    const ran = spawnSync(npm, NPM_ARGS, {
      cwd: work,
      encoding: "utf8",
      env: { ...o.env, PATH: `${dirname(npm)}${delimiter}${path}` },
    });
    if (ran.error !== undefined || ran.status !== 0) {
      throw new PinError(`npm install failed: ${(ran.error?.message ?? ran.stderr).trim()}`);
    }
    const lockText = await readFile(join(work, "package-lock.json"), "utf8");
    const problem = lockProblem(JSON.parse(lockText) as Lock, o.version);
    if (problem !== undefined) {
      throw new PinError(problem);
    }
    const sum = createHash("sha256").update(lockText).digest("hex");
    await writeFile(target.manifest, manifestText);
    await writeFile(target.lock, lockText);
    await writeFile(target.pins, repinRow(pins, o.version, sum));
    return `npm lavish-axi ${o.version} ${sum}`;
  } finally {
    await rm(work, { force: true, recursive: true });
  }
}

export async function main(
  argv: readonly string[],
  env: Options["env"],
  cwd: string,
): Promise<number> {
  try {
    const root = env["OVERLORD_ROOT"] ?? join(env["HOME"] ?? homedir(), ".local/share/overlord");
    console.log(await pin({ env, repo: cwd, root, version: argv[0] ?? "" }));
    return 0;
  } catch (e) {
    if (e instanceof PinError) {
      console.error(`lavish-pin: ${e.message}`);
      return 1;
    }
    throw e;
  }
}

if (import.meta.main) {
  process.exit(await main(process.argv.slice(2), process.env, process.cwd()));
}
```

In `justfile`, after the `skill-pin` recipe:

```just
# The mechanical half of a lavish-axi pin bump; README "Requirements" lists the other steps.
[doc("Pin lavish-axi at <version>: rewrite packaging/lavish/package.json, regenerate its lockfile with the found npm, write the version and the lockfile's sha256 into the `npm lavish-axi` row of packaging/pins.lock")]
lavish-pin version:
    bun scripts/lavish-pin.ts {{ quote(version) }}
```

- [x] **Step 4: Run to verify they pass, and the lint**

Run: `bun test scripts/lavish-pin.test.ts` then `bun run check`
Expected: PASS; biome and `tsc --noEmit` clean over `scripts/` (if biome reformats a line, run `bun run fmt` and keep its output). `just evals-test` runs `bun test scripts/`, so this file runs there too.

- [x] **Step 5: Commit**

```bash
git add scripts/lavish-pin.ts scripts/lavish-pin.test.ts justfile
git commit -m "feat(lavish): just lavish-pin rewrites the manifest, the lockfile and the pin row"
```

---

### Task 5: README: bump steps 1 and 2, the artifact folder rule and the artifact lifecycle

**Files:**
- Modify: `README.md` (Requirements: after the "Bump a pin" paragraph; Tickets: after the "Ticket alerts" paragraph)

**Interfaces:**
- Consumes: Tasks 2 to 4's behaviour and names; PR 2's README edits to "Requirements" and "Install the skills" (read the section first: PR 2 rewrites the `npx -y lavish-axi` sentences, PR 5 the packaging-patch paragraph; this task adds paragraphs and touches neither).
- Produces: README text only. **Steps 3 and 4 of the bump procedure (`just lavish-upgrade-check`, `just lavish-record`) are not written here:** they are PR 6's recipes and PR 6 appends them to the list this task creates.

- [x] **Step 1: Read `README.md`'s "Requirements" and "Tickets" sections as they stand after PR 2** (`grep -n 'Bump a pin\|Ticket alerts' README.md`). Do not rewrite their existing paragraphs.

- [x] **Step 2: Add steps 1 and 2 of the bump procedure** to "Requirements", directly after the paragraph that starts `**Bump a pin** by editing its row`:

```markdown
**Bump the lavish pin** (`npm lavish-axi`). Its row's checksum is the sha256 of `packaging/lavish/package-lock.json`, so the
row is not edited by hand:

1. `just lavish-pin <version>` (a `bun` script, `scripts/lavish-pin.ts`) rewrites `packaging/lavish/package.json`,
   regenerates the lockfile with the npm `overlord doctor --host` finds (`<root>/bin`, then `PATH`), and writes the new
   version and the lockfile's sha256 into the row. It changes nothing when npm fails or the lockfile does not pin that
   version.
2. Re-vendor `skills/lavish` at the matching upstream commit, re-apply the packaging patch ([Install the
   skills](#install-the-skills)), then `just skill-pin lavish <version>` and update the `skill lavish` row's source.
```

- [x] **Step 3: Add the artifact paragraph** to "Tickets", directly after the `**Ticket alerts:**` paragraph:

```markdown
**Artifacts.** An agent publishes an HTML artifact with `overlord lavish <file>`; the file lies in its ticket's worktree
(a session without a ticket: its working directory). Lavish serves the file's whole directory tree, dotfiles included, so
keep each artifact in its own folder, `.lavish/<name>/index.html` (lavish's own habit), never at the root of the
worktree. An artifact is live while its ticket is open. When the ticket closes, its close hook archives the ticket's
artifacts (`src/lavish/archive.rs`): one still open ends, then `lavish-axi export` writes one self-contained file to
`$OVERLORD_STATE_DIR/artifacts/<workspace slug>/<id>/index.html`, a folder of its own, and the artifact points there. An
export that fails leaves the artifact `ended` and logs `close <slug>: archive artifacts: …`; the viewer then says the
file is gone. The daily `artifacts-clean` cron row (job `artifacts.clean`, `src/lavish/clean.rs`) deletes an artifact,
and its archive folder, 30 days after it ended.
```

- [x] **Step 4: Check the links and the names**

Run: `grep -n 'lavish-pin\|artifacts-clean\|install-the-skills' README.md` and `grep -n '^### Install the skills' README.md`
Expected: each name above appears in the new text, and the anchor's heading exists.

- [x] **Step 5: Commit**

```bash
git add README.md
git commit -m "docs(lavish): pin bump steps 1 and 2, artifact folders and the archive lifecycle"
```

---

### Task 6: The whole PR green, and one run against the real lavish

**Files:** none new.

**Interfaces:** none new.

- [x] **Step 1: The gates**

Run: `just check`, then `RS_TEST_BUDGET=300 just test`, then `just web-gate`, then `bun test scripts/lavish-pin.test.ts`.
Expected: all PASS (this PR changes no web file; the gate is the repository's rule).

- [x] **Step 2: `lavish-pin` against the real npm**, in a scratch copy of the tree (it needs network and the pinned node):

```bash
SCRATCH=$(mktemp -d)
OVERLORD_ROOT=$SCRATCH target/debug/overlord doctor --host --fix --tool node
cp -R packaging "$SCRATCH/packaging" && cd "$SCRATCH" && OVERLORD_ROOT=$SCRATCH bun "$OLDPWD/scripts/lavish-pin.ts" 0.1.100
diff -r "$OLDPWD/packaging" packaging && echo "same pin, same lockfile, same row"
cd "$OLDPWD"
```

Expected: the script prints `npm lavish-axi 0.1.100 <sha256>` and `diff` prints nothing. A difference means npm resolved the lockfile differently from PR 2's: read it before shipping.

- [x] **Step 3: `export` against the real lavish, with the argument shape Task 2 uses**:

```bash
CLI=$(ls -d "$HOME"/.local/share/overlord/tools/lavish-axi-*/node_modules/lavish-axi/dist/cli.mjs | tail -1)
mkdir -p /tmp/lavish-archive-smoke/src /tmp/lavish-archive-smoke/out/art-test
printf '<html><head><title>t</title></head><body>x</body></html>' > /tmp/lavish-archive-smoke/src/index.html
LAVISH_AXI_TELEMETRY=0 node "$CLI" export /tmp/lavish-archive-smoke/src/index.html --out /tmp/lavish-archive-smoke/out/art-test/index.html; echo "exit=$?"
rm -rf /tmp/lavish-archive-smoke
```

Expected: `exit=0` and an `export:` block naming the output. (Without the `art-test/` folder the same call exits 1 with `ENOENT`: why the hook creates it.)

- [x] **Step 4: Commit any fix the gates asked for**, then stop. The PR (`feat/lavish-archive`, base `main` after PR 2) is opened by the main session.

---

## Self-review

1. **Spec coverage.** §2 "End, archive, clean": the archive at close with `export … --out <state>/artifacts/<workspace slug>/<id>/index.html`, `file` pointed there, `archived`, the failed export left `ended` with a log line, the Brief pin closed (Tasks 1 and 2); the `artifacts-clean` host row, `ensure_host_cron`, daily, 30 days after `ended_ts` with the injected `Clock`, deleting the archive folder (Task 3); §1 "Bumping the pin": `just lavish-pin` (Task 4) and steps 1 and 2 in README (Task 5; steps 3 and 4 are PR 6's, by decision); README's artifact-folder guidance (Task 5). Not in this plan, by the spec's own split: `overlord lavish end` and the viewer's "End review" (PR 2), the viewer's "file is gone" state and ended banner (PR 3), `lavish-upgrade-check` and `lavish-record` with their README steps (PR 6).
2. **Placeholder scan.** No TBD or "similar to" text; every code step carries its code; the existing-file edits that are one-line changes (`tickets.rs` names, the three `one of …` strings, `jobs/handlers.rs`, `actions.rs`, `boot.rs`) are given in full in their steps.
3. **Type consistency.** `store::{set_archived, ended_before, delete}` (Task 1) are called with those exact arguments in `archive.rs` and `clean.rs`; `service::drop_pin(db, workspace, id, now)` is the one name in Tasks 1 and 2; `ArchiveArtifacts { exec }`, `archive_ticket(swarm, exec, key, slug)`, `artifacts_dir(key, dir)` (Task 2) match their test uses; `clean(db, state, now)`, `artifacts_clean`, `lavish_handlers`, `ensure_artifacts_schedule`, `ARTIFACTS_CRON`, `ARTIFACTS_SCHEDULE`, `KEEP_SECONDS` (Task 3) match `lavish_clean.rs`; `PinError`, `Options`, `findNpm`, `repinRow`, `lockProblem`, `pin`, `main` (Task 4) match `lavish-pin.test.ts`; the hook's name `"archive artifacts"` is the string in `tickets.rs` and in the log line README quotes.

## Spec corrections

1. **"the swarm's close path, before its worktree is removed" (§2).** The swarm never removes a worktree at a ticket's close. `git worktree remove` appears only in `swarm/worktree.rs:555`, `:587`, `:595` (`drop_branch`, `take_back`, `discard_worktree`), all for a dispatch that failed, and that file's header says `subject worktree-rm` was cut. A close is `store::tickets::close` then `swarm.tickets.closed(..)` (`cli/subject.rs:190`, `swarm/self_close.rs:74`). The archive is therefore a `CloseHook` in `TicketHooks::baseline()`; "before the worktree is removed" holds because the hook runs inside the close and whoever removes the checkout does it later (D11's "worktrees that are deleted with their ticket" is the user's or the worktree command's doing, not overlord's).
2. **`<state>/artifacts/<workspace>/<id>.html` (§2, D11).** Two changes. A workspace key is a path (`/perso/overlord`); joined to the state dir it would replace it, so the folder uses the slug `brief_dir` and `workspace_dir` already use (`swarm/panes.rs:23-50`): `artifacts_dir`. And lavish serves the whole directory of the file it is given, so archives of one workspace must not share a folder: each artifact gets its own, `<state>/artifacts/<key slug>/<id>/index.html` (Main's decision). The clean deletes that folder.
3. **`export … --out <path>` (§2, §7).** Lavish's `export` does not create the output's folder: `writeFile` only (`dist/cli.mjs`, `exportCommand`; run on the installed copy: ENOENT, exit 1). The hook creates `<id>/` first. Export also starts no lavish server (the same function has no `ensureServer`), so archiving works with lavish stopped and needs no `Lavish` handle, which `Swarm` does not have (it lives in `ApiDeps`); the hook therefore does not send lavish `POST /api/end` the way `service::end` does, and lavish forgets the file with its idle exit.
4. **"removes archived and ended rows, and their archive files" (§2).** Only an archived row has an archive. An `ended` row's `file` is the author's own source in a worktree, and the clean never touches it; an archived row's `<id>/` folder is deleted only when it lies under `<state>/artifacts` and is named by the row's id.
5. **"each of its artifacts is archived" (§2).** An artifact still `open` at the close is not mentioned. It is ended first (row `ended`, `ended_ts` = the close, Brief pin closed), so a failed export leaves it in the state §2 names (`ended`), not `open` on a closed ticket.
6. **"with the error in overlordd's log" (§2).** The log line is the close seam's own: `close <slug>: archive artifacts: not archived, left ended: <id>: export exited <code>: <what lavish printed>` (`swarm/tickets.rs`, `TicketHooks::closed`).
7. **"A new host cron row … seeded with `ensure_host_cron`" (§2)** needs a workspace to live in. It follows the other host rows: `host_workspace(db, env, "OVERLORD_ARTIFACTS_WORKSPACE")` (the same pattern as `OVERLORD_UPGRADE_WORKSPACE`, `OVERLORD_NOTIFY_WORKSPACE`), and a start slot `ScheduleSlot::Artifacts`.
8. **`README "Requirements" gains the procedure` (§1)** sits against the paragraph above it, "Bump a pin by editing its row … and nothing else", which stops being true for this row: its checksum is the lockfile's. The new paragraph says so; `packaging/pins.lock`'s header line "A pin is bumped in this file alone" is PR 2's to reword with its other header edits. §1's steps 3 and 4 name PR 6's recipes, so PR 6's README carries them; this PR's list stops at step 2.
9. **`just lavish-pin` (§1)** is a bun script, not shell: it needs no `jq`, `awk` or `shasum`, and follows `scripts/eval-scrub.ts` with its `.test.ts`.

## Deviations found while executing

1. **The artifacts table is migration 40 here, not 39** (this plan never names the number; PR 2's table landed after another migration).
2. **The archive folder is canonicalized before `export` runs**, not after it: `export` creates `<id>/`, canonicalizes it, and gives lavish, the row and the clean the same path. Canonicalizing afterwards left lavish an uncanonical `/var/...` path on macOS while the row held `/private/var/...`.
3. **Lints the plan's snippets tripped** (`single_match_else`, `assert_is_empty`, the workspace's no-`as` rule) and `cargo fmt`: the code blocks above are the files as committed.
4. **README's "Install the skills > Bump a pin" lavish bullet** said to set the `npm lavish-axi` row by hand; it now points at `just lavish-pin` and the new Requirements paragraph. The rest of that bullet (PR 5's packaging-patch text) is untouched.
5. **Gate noise on a loaded host** (load average above 100): `extension/overlord-merge-guard.test.ts` (5 s timeout) and `web/src/features/settings/settings.test.tsx` ("hands the URL no search typed…") each failed once inside the full gate and passed alone; neither touches this PR.

## Known limits (accepted)

- An `export` that exits 0 with unresolved local assets (lavish prints them, it does not fail) is archived as a success; the archived page may then show broken references once the worktree goes.
- No retry: an artifact left `ended` after a failed export is not archived again; it is cleaned 30 days after it ended, and its source dies with the worktree.
- The exports of one ticket run one after the other inside `overlord subject close` (about a second of node start-up each, 60 s ceiling each).

## Open questions

1. `scripts/lavish-pin.test.ts` runs under `just evals-test` (`bun test scripts/`) and `bun run check` lints it, but `just test` and CI do not run the `scripts/` tests; a pin bump is rare, so the plan does not add them.
