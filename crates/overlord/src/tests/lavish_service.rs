//! What publishing, framing and ending an artifact do, against the fake lavish and a real db.

use crate::tests::api_support;
use crate::tests::lavish_support;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::api::ApiDeps;
use crate::api::auth::sessions::create_session;
use crate::lavish::runtime::{Lavish, Timing};
use crate::lavish::service::{self, Author, Ender, Scheme};
use crate::lavish::store::{self, ArtifactKind, ArtifactState};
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
    deps.web = Some(Fixture::web());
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
async fn publishing_inside_the_ticket_worktree_stores_the_row_and_opens_lavish() {
    let rig = rig();
    let file = write(rig.tree.path(), ".lavish/billing/index.html", PAGE);
    let published = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap())
        .await
        .unwrap();
    assert!(published.id.starts_with("art-") && published.id.len() == 12);
    assert_eq!(published.title, "Billing options");
    assert_eq!(
        published.url,
        format!("http://workspace.test/artifacts?artifact={}", published.id)
    );
    let db = rig.fixture.open_db();
    let row = store::get(&db, KEY, &published.id).unwrap().unwrap();
    assert_eq!(
        (
            row.kind,
            row.session.as_deref(),
            row.slug.as_deref(),
            row.state,
            row.lavish_key.as_deref()
        ),
        (
            ArtifactKind::Lavish,
            Some("Ann"),
            Some("t1"),
            ArtifactState::Open,
            Some("fakekey")
        )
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
    // The same file again is the same artifact.
    let again = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap())
        .await
        .unwrap();
    assert_eq!(again.id, published.id);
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
    // The page's title is read at each frame; a changed one reaches the row.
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
async fn ending_tells_a_running_lavish_and_only_the_author_or_the_user_may() {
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

    // Again, by the user: nothing changes and lavish is not asked twice.
    let again = service::end(&rig.deps, KEY, &published.id, Ender::User)
        .await
        .unwrap();
    assert_eq!(again.ended_ts, ended.ended_ts);
    assert_eq!(lavish_calls(&rig, "/api/end").len(), 1);
    // Publishing the file again reopens the artifact.
    let back = service::publish(&rig.deps, &author("Ann"), file.to_str().unwrap())
        .await
        .unwrap();
    assert_eq!(back.id, published.id);
    assert_eq!(
        store::get(&rig.fixture.open_db(), KEY, &back.id)
            .unwrap()
            .unwrap()
            .state,
        ArtifactState::Open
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

fn files_of(paths: &[&Path]) -> Vec<String> {
    paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect()
}

#[tokio::test]
async fn markdown_svg_and_images_file_rows_of_their_kind_with_copies_that_outlive_the_worktree() {
    let rig = rig();
    let md = write(
        rig.tree.path(),
        "notes/plan.md",
        "intro\n\n```\n# not a title\n```\n\n# The plan\n\nbody",
    );
    let svg = write(
        rig.tree.path(),
        "flow.svg",
        "<svg><title>Flow</title></svg>",
    );
    let one = write(rig.tree.path(), "a/shot.png", "png-a");
    let two = write(rig.tree.path(), "b/shot.png", "png-b");
    let db = rig.fixture.open_db();
    let mut seen = Vec::new();
    for (given, title, expect) in [
        (files_of(&[&md]), None, ("The plan", ArtifactKind::Doc)),
        (files_of(&[&svg]), None, ("Flow", ArtifactKind::Diagram)),
        (
            files_of(&[&one, &two]),
            None,
            ("shot", ArtifactKind::Images),
        ),
        (files_of(&[&md]), Some("Mine"), ("Mine", ArtifactKind::Doc)),
    ] {
        let kind = service::kind_of(&given).unwrap();
        assert_eq!(kind, expect.1);
        let published = service::file_documents(&rig.deps, &author("Ann"), kind, &given, title)
            .await
            .unwrap();
        assert_eq!((published.title.as_str(), published.kind), expect);
        assert_eq!(
            published.url,
            format!("http://workspace.test/artifacts?artifact={}", published.id)
        );
        let row = store::get(&db, KEY, &published.id).unwrap().unwrap();
        assert_eq!(
            (
                row.kind,
                row.session.as_deref(),
                row.slug.as_deref(),
                row.state
            ),
            (expect.1, Some("Ann"), Some("t1"), ArtifactState::Open)
        );
        assert_eq!(row.files.len(), given.len());
        assert_eq!(row.file, row.files[0]);
        for copy in &row.files {
            assert!(
                copy.is_file() && !copy.starts_with(rig.tree.path()),
                "{}",
                copy.display()
            );
            assert_eq!(
                copy.parent().unwrap().file_name().unwrap().to_str(),
                Some(published.id.as_str())
            );
        }
        seen.push(row);
    }
    // Two images of one name keep apart, in reading order, with their own bytes.
    let images = &seen[2];
    assert_eq!(std::fs::read_to_string(&images.files[0]).unwrap(), "png-a");
    assert_eq!(std::fs::read_to_string(&images.files[1]).unwrap(), "png-b");
    // The copies survive the worktree, and the lavish server was never asked.
    drop(std::fs::remove_dir_all(rig.tree.path()));
    assert!(seen[0].files[0].is_file());
    assert!(lavish_calls(&rig, "/api/sessions").is_empty());
}

#[tokio::test]
async fn mixed_kinds_unknown_extensions_and_files_outside_the_worktree_are_refused() {
    let rig = rig();
    let html = write(rig.tree.path(), "p.html", PAGE);
    let md = write(rig.tree.path(), "n.md", "# n");
    let png = write(rig.tree.path(), "i.png", "x");
    let outside = tempfile::tempdir().unwrap();
    let away = write(outside.path(), "away.md", "# away");
    for (given, says) in [
        (files_of(&[&md, &html]), "alone"),
        (files_of(&[&png, &md]), "n.md"),
        (files_of(&[&html, &html]), "alone"),
        (vec!["/x/data.csv".to_owned()], "data.csv"),
        (Vec::new(), "no file"),
    ] {
        let refused = service::kind_of(&given).unwrap_err();
        assert!(
            refused.message().contains(says),
            "{given:?}: {}",
            refused.message()
        );
    }
    let many = (0..21).map(|n| format!("/x/{n}.png")).collect::<Vec<_>>();
    assert!(
        service::kind_of(&many)
            .unwrap_err()
            .message()
            .contains("more than 20")
    );
    let given = files_of(&[&away]);
    let refused =
        service::file_documents(&rig.deps, &author("Ann"), ArtifactKind::Doc, &given, None)
            .await
            .unwrap_err();
    assert!(
        refused.message().contains("outside"),
        "{}",
        refused.message()
    );
    let relative = vec!["n.md".to_owned()];
    let refused = service::file_documents(
        &rig.deps,
        &author("Ann"),
        ArtifactKind::Doc,
        &relative,
        None,
    )
    .await
    .unwrap_err();
    assert!(
        refused.message().contains("absolute"),
        "{}",
        refused.message()
    );
    assert_eq!(
        store::list(&rig.fixture.open_db(), KEY, None, None, None)
            .unwrap()
            .len(),
        0
    );
}

#[tokio::test]
async fn the_list_narrows_to_a_kind() {
    let rig = rig();
    let page = write(rig.tree.path(), "p.html", PAGE);
    let md = write(rig.tree.path(), "n.md", "# n");
    service::publish(&rig.deps, &author("Ann"), page.to_str().unwrap())
        .await
        .unwrap();
    let given = files_of(&[&md]);
    service::file_documents(&rig.deps, &author("Ann"), ArtifactKind::Doc, &given, None)
        .await
        .unwrap();
    let db = rig.fixture.open_db();
    let kinds = |kind| {
        store::list(&db, KEY, None, None, kind)
            .unwrap()
            .into_iter()
            .map(|a| a.kind)
            .collect::<Vec<_>>()
    };
    assert_eq!(kinds(None).len(), 2);
    assert_eq!(kinds(Some(ArtifactKind::Doc)), [ArtifactKind::Doc]);
    assert_eq!(kinds(Some(ArtifactKind::Lavish)), [ArtifactKind::Lavish]);
    assert_eq!(kinds(Some(ArtifactKind::Images)).len(), 0);
}

#[tokio::test]
async fn a_document_has_no_review_to_end_and_a_link_to_another_kind_is_refused() {
    let rig = rig();
    let md = write(rig.tree.path(), "n.md", "# n");
    let doc = service::file_documents(
        &rig.deps,
        &author("Ann"),
        ArtifactKind::Doc,
        &files_of(&[&md]),
        None,
    )
    .await
    .unwrap();
    let refused = service::end(&rig.deps, KEY, &doc.id, Ender::User)
        .await
        .unwrap_err();
    assert!(
        refused.message().contains("only an HTML artifact"),
        "{}",
        refused.message()
    );
    let png = rig.tree.path().join("shot.png");
    std::os::unix::fs::symlink(&md, &png).unwrap();
    let refused = service::file_documents(
        &rig.deps,
        &author("Ann"),
        ArtifactKind::Images,
        &files_of(&[&png]),
        None,
    )
    .await
    .unwrap_err();
    assert!(
        refused.message().contains("links to another kind"),
        "{}",
        refused.message()
    );
}

#[tokio::test]
async fn pictures_of_one_name_keep_every_copy() {
    let rig = rig();
    let a = write(rig.tree.path(), "a/x.png", "1");
    let b = write(rig.tree.path(), "b/1-x.png", "2");
    let c = write(rig.tree.path(), "c/x.png", "3");
    let published = service::file_documents(
        &rig.deps,
        &author("Ann"),
        ArtifactKind::Images,
        &files_of(&[&a, &b, &c]),
        None,
    )
    .await
    .unwrap();
    let row = store::get(&rig.fixture.open_db(), KEY, &published.id)
        .unwrap()
        .unwrap();
    let contents: Vec<String> = row
        .files
        .iter()
        .map(|f| std::fs::read_to_string(f).unwrap())
        .collect();
    assert_eq!(contents, ["1", "2", "3"]);
}
