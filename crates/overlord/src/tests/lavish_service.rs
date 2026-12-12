//! What publishing, framing and ending an artifact do, against the fake lavish and a real db.

use crate::tests::api_support;
use crate::tests::lavish_support;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::api::ApiDeps;
use crate::api::actions::answered_by_message;
use crate::api::auth::sessions::create_session;
use crate::api::http::Caller;
use crate::lavish::runtime::{Lavish, Timing};
use crate::lavish::service::{self, Author, Ender, Scheme};
use crate::lavish::store::{self, ArtifactState};
use crate::pins::Store as Pins;
use crate::store::tickets::{NewTicket, add};
use api_support::{Fixture, KEY, T0};
use lavish_support::{FakeSpawner, Mode, lavish_root, listening, node_exec};
use overlord_core::FixedClock;
use overlord_node_proto::session::SessionStatus;

struct Rig {
    fixture: Fixture,
    spawner: Arc<FakeSpawner>,
    deps: ApiDeps,
    /// Ann's ticket worktree.
    tree: tempfile::TempDir,
}

fn rig() -> Rig {
    let fixture = Fixture::new();
    let env = lavish_root(&fixture.world);
    let spawner = FakeSpawner::new(&env, Mode::Healthy);
    let tree = tempfile::tempdir().unwrap();
    let tree_path = std::fs::canonicalize(tree.path()).unwrap();
    add(
        &fixture.open_db(),
        KEY,
        &NewTicket {
            slug: "t1",
            title: "Billing",
            session: Some("Ann"),
            worktree: Some(tree_path.to_str().unwrap()),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    let mut deps = fixture.deps();
    deps.web = Some(Fixture::web(true));
    deps.lavish = Arc::new(Lavish::with(
        &env,
        Arc::new(FixedClock::new(T0)),
        node_exec(),
        spawner.clone(),
        Timing {
            ready_within: Duration::from_millis(600),
            ready_poll: Duration::from_millis(20),
            term_after: Duration::from_millis(150),
            kill_after: Duration::from_millis(400),
        },
    ));
    Rig {
        fixture,
        spawner,
        deps,
        tree,
    }
}

fn author(session: &str) -> Author {
    Author {
        workspace: KEY.to_owned(),
        session: session.to_owned(),
    }
}

fn write(dir: &Path, rel: &str, html: &str) -> PathBuf {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, html).unwrap();
    path
}

const PAGE: &str = "<html><head><title>Billing options</title></head><body>hi</body></html>";

fn lavish_calls(rig: &Rig, path: &str) -> Vec<lavish_support::Seen> {
    rig.spawner
        .seen
        .lock()
        .unwrap()
        .iter()
        .filter(|s| s.path == path)
        .cloned()
        .collect()
}

#[tokio::test]
async fn publishing_inside_the_ticket_worktree_stores_the_row_opens_lavish_and_pins_the_brief() {
    let rig = rig();
    let file = write(rig.tree.path(), ".lavish/billing/index.html", PAGE);
    let published = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap())
        .await
        .unwrap();
    assert!(published.id.starts_with("art-") && published.id.len() == 12);
    assert_eq!(published.title, "Billing options");
    assert_eq!(
        published.url,
        format!(
            "http://workspace.test/sessions/Ann?artifact={}",
            published.id
        )
    );
    let db = rig.fixture.open_db();
    let row = store::get(&db, KEY, &published.id).unwrap().unwrap();
    assert_eq!(
        (
            row.session.as_str(),
            row.slug.as_deref(),
            row.state,
            row.lavish_key.as_str()
        ),
        ("Ann", Some("t1"), ArtifactState::Open, "fakekey")
    );
    assert_eq!(row.file, std::fs::canonicalize(&file).unwrap());
    // Lavish was asked to open the canonical file, `reopen` set.
    let opened = lavish_calls(&rig, "/api/sessions");
    assert_eq!(opened.len(), 1);
    assert_eq!(
        (opened[0].method.as_str(), opened[0].query.as_str()),
        ("POST", "")
    );
    let body: serde_json::Value = serde_json::from_str(&opened[0].body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({ "file": row.file, "reopen": true })
    );
    // One Brief pin, held by its source key, titled with the artifact's title, linking to the author's chat.
    let pins = Pins::new(&db, KEY).list(false).unwrap();
    let pin = pins
        .iter()
        .find(|p| p.source.as_deref() == Some(format!("artifact:{}", published.id).as_str()))
        .unwrap();
    assert_eq!(
        (pin.title.as_str(), pin.links.clone()),
        ("Billing options", vec![published.url.clone()])
    );
    // The same file again is the same artifact and still one pin.
    let again = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap())
        .await
        .unwrap();
    assert_eq!(again.id, published.id);
    assert_eq!(Pins::new(&db, KEY).list(false).unwrap().len(), pins.len());
}

#[tokio::test]
async fn the_users_feedback_to_the_author_takes_the_artifact_off_keep_in_mind_until_it_is_published_again()
 {
    let rig = rig();
    let file = write(rig.tree.path(), ".lavish/billing/index.html", PAGE);
    let published = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap())
        .await
        .unwrap();
    let db = rig.fixture.open_db();
    let source = format!("artifact:{}", published.id);
    let pinned = || {
        Pins::new(&db, KEY)
            .list(false)
            .unwrap()
            .iter()
            .any(|p| p.source.as_deref() == Some(source.as_str()))
    };
    let cite = format!(
        "[cite · artifact {} · section#plans] What follows is about this part of the artifact \"Billing options\" (/x); open it before answering.\n> Plan B\nGo with B",
        published.id
    );
    service::feedback_sent(&db, "Bob", &cite, T0 + 1.0).unwrap();
    assert!(
        pinned(),
        "a message to another session answers nothing of Ann's"
    );
    service::feedback_sent(&db, "Ann", "no citation here", T0 + 1.0).unwrap();
    assert!(pinned());
    service::feedback_sent(&db, "Ann", &cite, T0 + 2.0).unwrap();
    assert!(!pinned(), "answered: off Keep in mind");
    assert_eq!(
        store::get(&db, KEY, &published.id).unwrap().unwrap().state,
        ArtifactState::Open,
        "the artifact itself stays open for more feedback"
    );
    service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap())
        .await
        .unwrap();
    assert!(pinned(), "published again: a new round to review");
}

#[tokio::test]
async fn only_the_users_web_session_answers_an_artifact_by_citing_it() {
    let rig = rig();
    let file = write(rig.tree.path(), ".lavish/billing/index.html", PAGE);
    let published = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap())
        .await
        .unwrap();
    let db = rig.fixture.open_db();
    let source = format!("artifact:{}", published.id);
    let pinned = || {
        Pins::new(&db, KEY)
            .list(false)
            .unwrap()
            .iter()
            .any(|p| p.source.as_deref() == Some(source.as_str()))
    };
    let cite = format!(
        "[cite · artifact {} · section#plans] Go with B",
        published.id
    );
    let caller = |from_web_session| Caller {
        ip: None,
        project: None,
        from_web_session,
    };
    answered_by_message(&rig.deps, &caller(false), "Ann", &cite);
    assert!(
        pinned(),
        "a prompt from another session or an API token answers nothing"
    );
    answered_by_message(&rig.deps, &caller(true), "Ann", &cite);
    assert!(!pinned(), "the user's own message answers it");
}

#[tokio::test]
async fn a_session_without_a_ticket_publishes_inside_its_working_directory() {
    let rig = rig();
    let cwd = tempfile::tempdir().unwrap();
    let status = SessionStatus {
        cwd: Some(
            std::fs::canonicalize(cwd.path())
                .unwrap()
                .to_string_lossy()
                .into_owned(),
        ),
        ..api_support::running("Bob")
    };
    rig.fixture
        .rpc
        .0
        .lock()
        .unwrap()
        .children
        .insert("Bob".to_owned(), Some(status));
    let file = write(cwd.path(), "page.html", PAGE);
    let published = service::publish(&rig.deps, &author("Bob"), file.to_str().unwrap())
        .await
        .unwrap();
    let row = store::get(&rig.fixture.open_db(), KEY, &published.id)
        .unwrap()
        .unwrap();
    assert_eq!(row.slug, None);
}

#[tokio::test]
async fn a_file_that_is_not_html_not_there_relative_or_outside_the_worktree_is_refused_before_lavish_hears()
 {
    let rig = rig();
    let outside = tempfile::tempdir().unwrap();
    let elsewhere = write(outside.path(), "x.html", PAGE);
    let text = write(rig.tree.path(), "notes.txt", "x");
    let inside = write(rig.tree.path(), "ok.html", PAGE);
    // A link out of the worktree to a file outside it is outside once resolved.
    let link = rig.tree.path().join("link.html");
    std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
    for (file, says) in [
        (elsewhere.to_string_lossy().into_owned(), "outside"),
        (link.to_string_lossy().into_owned(), "outside"),
        (text.to_string_lossy().into_owned(), "not an HTML file"),
        (
            rig.tree
                .path()
                .join("missing.html")
                .to_string_lossy()
                .into_owned(),
            "No such file",
        ),
        ("ok.html".to_owned(), "absolute"),
    ] {
        let refused = service::publish(&rig.deps, &author("Ann"), &file)
            .await
            .unwrap_err();
        assert!(
            refused.message().contains(says),
            "{file}: {}",
            refused.message()
        );
    }
    assert!(lavish_calls(&rig, "/api/sessions").is_empty());
    assert!(rig.spawner.starts() == 0, "nothing started lavish");
    // A session that holds no ticket and has no working directory has no place to publish from.
    let none = service::publish(&rig.deps, &author("Bob"), inside.to_str().unwrap())
        .await
        .unwrap_err();
    assert!(
        none.message().contains("working directory"),
        "{}",
        none.message()
    );
}

#[tokio::test]
async fn a_frame_hands_lavishs_load_to_a_capability_bound_to_the_web_session_and_counts_up() {
    let rig = rig();
    let file = write(rig.tree.path(), ".lavish/billing/index.html", PAGE);
    let published = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap())
        .await
        .unwrap();
    let (_cookie, web) = create_session(&rig.fixture.open_db(), "user", T0).unwrap();
    let first = service::frame(&rig.deps, KEY, &published.id, Scheme::Dark, &web.id)
        .await
        .unwrap();
    assert_eq!(
        (first.revision, first.title.as_str(), first.state),
        (1, "Billing options", ArtifactState::Open)
    );
    let prefix = "/lavish/v/";
    assert!(first.src.starts_with(prefix), "{}", first.src);
    let (cap, rest) = first.src[prefix.len()..].split_once('/').unwrap();
    assert_eq!(
        rest,
        "artifact/fakekey/index.html?artifact_load_token=tok1&artifact_revision=1&overlord_scheme=dark"
    );
    let grant = rig
        .deps
        .lavish
        .capabilities
        .lookup(cap, T0, &rig.fixture.open_db())
        .unwrap();
    assert_eq!(
        (
            grant.workspace.as_str(),
            grant.id.as_str(),
            grant.key.as_str()
        ),
        (KEY, published.id.as_str(), "fakekey")
    );
    let second = service::frame(&rig.deps, KEY, &published.id, Scheme::Light, &web.id)
        .await
        .unwrap();
    assert_eq!(second.revision, 2);
    assert!(second.src.ends_with("overlord_scheme=light"));
    // Every handoff carried lavish's own origin, and each load asked for one more than the last.
    let loads = lavish_calls(&rig, "/api/fakekey/artifact-loads/begin");
    let sequences: Vec<u64> = loads
        .iter()
        .map(|c| {
            serde_json::from_str::<serde_json::Value>(&c.body).unwrap()["request_sequence"]
                .as_u64()
                .unwrap()
        })
        .collect();
    assert_eq!(sequences, [1, 2]);
    let handoffs = lavish_calls(&rig, "/api/fakekey/chrome-loads/begin");
    let port = rig.deps.lavish.running().unwrap().port;
    assert!(
        handoffs
            .iter()
            .all(|c| c.header("origin") == Some(format!("http://127.0.0.1:{port}").as_str()))
    );
    // The page's title is read at each frame; a changed one reaches the row and the pin.
    write(
        rig.tree.path(),
        ".lavish/billing/index.html",
        &PAGE.replace("Billing options", "Billing, revised"),
    );
    let third = service::frame(&rig.deps, KEY, &published.id, Scheme::Light, &web.id)
        .await
        .unwrap();
    assert_eq!(third.title, "Billing, revised");
    let db = rig.fixture.open_db();
    assert_eq!(
        store::get(&db, KEY, &published.id).unwrap().unwrap().title,
        "Billing, revised"
    );
    assert!(
        Pins::new(&db, KEY)
            .list(false)
            .unwrap()
            .iter()
            .any(|p| p.title == "Billing, revised")
    );
    // A file that has gone cannot be framed.
    std::fs::remove_file(&file).unwrap();
    let gone = service::frame(&rig.deps, KEY, &published.id, Scheme::Light, &web.id)
        .await
        .unwrap_err();
    assert!(gone.message().contains("gone"), "{}", gone.message());
    let unknown = service::frame(&rig.deps, KEY, "art-zzzzzzzz", Scheme::Light, &web.id)
        .await
        .unwrap_err();
    assert_eq!(unknown.status(), axum::http::StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn ending_closes_the_pin_tells_a_running_lavish_and_only_the_author_or_the_user_may() {
    let rig = rig();
    let file = write(rig.tree.path(), ".lavish/billing/index.html", PAGE);
    let published = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap())
        .await
        .unwrap();
    let other = service::end(&rig.deps, KEY, &published.id, Ender::Author("Bob"))
        .await
        .unwrap_err();
    assert_eq!(other.status(), axum::http::StatusCode::FORBIDDEN);
    let ended = service::end(&rig.deps, KEY, &published.id, Ender::Author("Ann"))
        .await
        .unwrap();
    assert_eq!(ended.state, ArtifactState::Ended);
    assert!(ended.ended_ts.is_some());
    assert_eq!(lavish_calls(&rig, "/api/end").len(), 1);
    let db = rig.fixture.open_db();
    assert!(
        Pins::new(&db, KEY)
            .list(false)
            .unwrap()
            .iter()
            .all(|p| p.source.as_deref() != Some(format!("artifact:{}", published.id).as_str()))
    );
    // Again, by the user: nothing changes and lavish is not asked twice.
    let again = service::end(&rig.deps, KEY, &published.id, Ender::User)
        .await
        .unwrap();
    assert_eq!(again.ended_ts, ended.ended_ts);
    assert_eq!(lavish_calls(&rig, "/api/end").len(), 1);
    // Publishing the file again reopens the artifact and its pin comes back, though it was closed with this very title.
    let back = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap())
        .await
        .unwrap();
    assert_eq!(back.id, published.id);
    assert_eq!(
        store::get(&db, KEY, &back.id).unwrap().unwrap().state,
        ArtifactState::Open
    );
    assert!(
        Pins::new(&db, KEY)
            .list(false)
            .unwrap()
            .iter()
            .any(|p| p.source.as_deref() == Some(format!("artifact:{}", back.id).as_str()))
    );
}

#[tokio::test]
async fn ending_with_lavish_stopped_starts_nothing() {
    let rig = rig();
    let file = write(rig.tree.path(), ".lavish/billing/index.html", PAGE);
    let published = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap())
        .await
        .unwrap();
    rig.spawner.stop_all();
    for _ in 0..100 {
        if rig.deps.lavish.running().is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let starts = rig.spawner.starts();
    service::end(&rig.deps, KEY, &published.id, Ender::User)
        .await
        .unwrap();
    assert_eq!(rig.spawner.starts(), starts);
}

/// Every running fake stops answering and reports its exit 500 ms later; back once nothing answers on the old port.
async fn vanished(rig: &Rig) -> u16 {
    let port = rig.deps.lavish.running().unwrap().port;
    rig.spawner.vanish();
    for _ in 0..100 {
        if !listening(&rig.fixture.env, port).await {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    port
}

#[tokio::test]
async fn a_publish_frame_or_end_that_finds_lavish_gone_starts_it_again_and_retries_once() {
    let rig = rig();
    let file = write(rig.tree.path(), ".lavish/billing/index.html", PAGE);
    let published = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap())
        .await
        .unwrap();
    // Publish.
    let old = vanished(&rig).await;
    let again = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap())
        .await
        .unwrap();
    assert_eq!(again.id, published.id);
    assert_eq!(rig.spawner.starts(), 2);
    assert_ne!(rig.deps.lavish.running().unwrap().port, old);
    // Frame: the new server's first load.
    let (_cookie, web) = create_session(&rig.fixture.open_db(), "user", T0).unwrap();
    vanished(&rig).await;
    let framed = service::frame(&rig.deps, KEY, &published.id, Scheme::Dark, &web.id)
        .await
        .unwrap();
    assert_eq!((framed.revision, rig.spawner.starts()), (1, 3));
    // End: lavish is started again to hear it.
    vanished(&rig).await;
    let ended = service::end(&rig.deps, KEY, &published.id, Ender::User)
        .await
        .unwrap();
    assert_eq!(ended.state, ArtifactState::Ended);
    assert_eq!(rig.spawner.starts(), 4);
    assert_eq!(lavish_calls(&rig, "/api/end").len(), 1);
    // Those exits were clean: nothing refuses the next start.
    rig.spawner
        .quiet_exit
        .store(false, std::sync::atomic::Ordering::SeqCst);
    rig.deps.lavish.ensure().await.unwrap();
}

#[tokio::test]
async fn two_frames_of_one_artifact_at_once_take_turns_instead_of_superseding_each_other() {
    let rig = rig();
    let file = write(rig.tree.path(), ".lavish/billing/index.html", PAGE);
    let published = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap())
        .await
        .unwrap();
    let (_cookie, web) = create_session(&rig.fixture.open_db(), "user", T0).unwrap();
    // Without the turn, both handoffs land before either load and the first load is refused (409 `superseded`).
    rig.spawner
        .slow_handoffs
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let (a, b) = tokio::join!(
        service::frame(&rig.deps, KEY, &published.id, Scheme::Dark, &web.id),
        service::frame(&rig.deps, KEY, &published.id, Scheme::Light, &web.id),
    );
    let mut revisions = [a.unwrap().revision, b.unwrap().revision];
    revisions.sort_unstable();
    assert_eq!(revisions, [1, 2]);
    assert_eq!(
        lavish_calls(&rig, "/api/fakekey/chrome-loads/begin").len(),
        2
    );
}
