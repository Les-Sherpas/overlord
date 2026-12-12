//! Archiving an artifact when its ticket closes (`lavish::archive`): the export is faked by an `Exec` that writes the
//! `--out` file, so no node runs.

use crate::tests::api_support;
use crate::tests::lavish_support;

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use crate::lavish::archive::ArchiveArtifacts;
use crate::lavish::store::{self, ArtifactState, NewArtifact};
use crate::pins::{PinInput, Store as Pins};
use crate::store::tickets::{self, Closed, NewTicket, close};
use crate::swarm::Swarm;
use crate::swarm::tickets::{CloseHook, TicketHooks};
use api_support::{Fixture, KEY, T0};
use lavish_support::{lavish_root, node_exec};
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
                    title: a.title.clone(),
                    text: String::new(),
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
