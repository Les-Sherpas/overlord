#![allow(clippy::unwrap_used)]

//! `GET /api/chantiers`, `POST /api/chantiers/done` and `/undone` through the router: hidden until both paths are set,
//! the tick and its Undo moving the line between the two files, and only the user's web session writing them.

use axum::http::{Method, StatusCode};
use serde_json::json;

use super::api_support::{As, Fixture, KEY, T0, app, get, send, sign_in};
use crate::chantiers::{
    ChantiersPass, Files, UndatedByFile, date_new_done_steps, tick_closed_tickets,
};
use crate::config::stored::{CHANTIERS_DONE_FILE, CHANTIERS_FILE};
use crate::daemon::boot::Pass;
use crate::store::stored::store_value;
use crate::store::tickets::{NewTicket, add, close};

const DAY: jiff::civil::Date = jiff::civil::date(2026, 12, 17);

fn path(route: &str) -> String {
    format!("/api/chantiers{route}?project={}", KEY.replace('/', "%2F"))
}

#[tokio::test]
async fn the_card_reads_ticks_and_brings_back_a_step_for_the_web_session_alone() {
    let f = Fixture::new();
    let dir = tempfile::tempdir().unwrap();
    let chantiers = dir.path().join("chantiers.md");
    let done = dir.path().join("faits.md");
    std::fs::write(&chantiers, "## SEO\n- [~] un · 40%\n- [ ] deux\n").unwrap();
    let mut deps = f.deps_at(T0);
    deps.web = Some(Fixture::web());
    let session = As::Session(sign_in(&f.open_db(), T0));
    let api = app(deps);

    assert_eq!(
        get(&api, &path("")).await.json(),
        json!({ "configured": false, "chantiers": [], "titles": [], "default_section": "To do", "done": [], "week_start": "wednesday" })
    );

    let db = f.open_db();
    store_value(&db, KEY, CHANTIERS_FILE, chantiers.to_str().unwrap(), T0).unwrap();
    store_value(&db, KEY, CHANTIERS_DONE_FILE, done.to_str().unwrap(), T0).unwrap();
    let read = get(&api, &path("")).await.json();
    assert_eq!(read["configured"], true);
    assert_eq!(read["chantiers"][0]["steps"][0]["percent"], 40);
    assert_eq!(read["chantiers"][0]["steps"][1]["line"], "- [ ] deux");

    let tick = json!({ "chantier": "SEO", "text": "deux" }).to_string();
    let refused = send(&api, Method::POST, &path("/done"), &As::Bearer, Some(&tick)).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert!(!done.exists());

    let today = {
        let d = crate::chantiers::today();
        format!("{:02}/{:02}", d.day(), d.month())
    };
    let ticked = send(&api, Method::POST, &path("/done"), &session, Some(&tick)).await;
    assert_eq!(ticked.status, StatusCode::OK, "{}", ticked.text);
    assert_eq!(
        ticked.json()["chantiers"][0]["steps"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        std::fs::read_to_string(&chantiers).unwrap(),
        "## SEO\n- [~] un · 40%\n"
    );
    assert_eq!(
        std::fs::read_to_string(&done).unwrap(),
        format!("## SEO\n- [x] deux · fait {today}\n")
    );

    let again = send(&api, Method::POST, &path("/done"), &session, Some(&tick)).await;
    assert_eq!(
        again.status,
        StatusCode::CONFLICT,
        "a step already moved is refused: {}",
        again.text
    );

    let added = json!({ "text": "trois [ticket:fix-login]" }).to_string();
    let refused = send(&api, Method::POST, &path("/add"), &As::Bearer, Some(&added)).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    let added_ok = send(&api, Method::POST, &path("/add"), &session, Some(&added)).await;
    assert_eq!(added_ok.status, StatusCode::OK, "{}", added_ok.text);
    assert_eq!(
        std::fs::read_to_string(&chantiers).unwrap(),
        format!(
            "## SEO\n- [~] un · 40%\n\n## To do\n- [ ] trois [ticket:fix-login] (créé {today})\n"
        ),
        "no chantier named: the default section, added at the end"
    );
    assert_eq!(added_ok.json()["titles"], json!(["SEO", "To do"]));
    let named = json!({ "chantier": "SEO", "text": "quatre" }).to_string();
    send(&api, Method::POST, &path("/add"), &session, Some(&named)).await;
    assert!(
        std::fs::read_to_string(&chantiers)
            .unwrap()
            .starts_with(&format!(
                "## SEO\n- [~] un · 40%\n- [ ] quatre (créé {today})\n"
            ))
    );
    std::fs::write(&chantiers, "## SEO\n- [~] un · 40%\n").unwrap();

    let undo = json!({ "chantier": "SEO", "text": "deux", "line": "- [ ] deux", "position": 1 })
        .to_string();
    let back = send(&api, Method::POST, &path("/undone"), &session, Some(&undo)).await;
    assert_eq!(back.status, StatusCode::OK, "{}", back.text);
    assert_eq!(
        std::fs::read_to_string(&chantiers).unwrap(),
        "## SEO\n- [~] un · 40%\n- [ ] deux\n"
    );
    assert_eq!(std::fs::read_to_string(&done).unwrap(), "## SEO\n");
}

#[tokio::test]
async fn the_card_reports_aliased_files_and_refuses_a_tick() {
    let f = Fixture::new();
    let db = f.open_db();
    let dir = tempfile::tempdir().unwrap();
    let chantiers = dir.path().join("chantiers.md");
    let done = dir.path().join("done.md");
    let original = "## A\n- [ ] open\n- [x] done\n";
    std::fs::write(&chantiers, original).unwrap();
    std::os::unix::fs::symlink(&chantiers, &done).unwrap();
    store_value(&db, KEY, CHANTIERS_FILE, chantiers.to_str().unwrap(), T0).unwrap();
    store_value(&db, KEY, CHANTIERS_DONE_FILE, done.to_str().unwrap(), T0).unwrap();
    let mut deps = f.deps_at(T0);
    deps.web = Some(Fixture::web());
    let session = As::Session(sign_in(&db, T0));
    let api = app(deps);

    let read = get(&api, &path("")).await.json();
    assert_eq!(read["configured"], true);
    assert_eq!(
        read["error"],
        "chantiers.file and chantiers.done-file must not point to the same file"
    );
    let tick = json!({ "chantier": "A", "text": "open" }).to_string();
    let refused = send(&api, Method::POST, &path("/done"), &session, Some(&tick)).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    assert_eq!(std::fs::read_to_string(&chantiers).unwrap(), original);
}

#[test]
fn dating_repeated_done_lines_counts_the_newest_excess_occurrences() {
    let f = Fixture::new();
    let db = f.open_db();
    let dir = tempfile::tempdir().unwrap();
    let (chantiers, done) = (dir.path().join("chantiers.md"), dir.path().join("done.md"));
    std::fs::write(&chantiers, "## A\n").unwrap();
    let first = "## A\r\n- [x] review\r\n## B\r\n- [x] review";
    std::fs::write(&done, first).unwrap();
    store_value(&db, KEY, CHANTIERS_FILE, chantiers.to_str().unwrap(), T0).unwrap();
    store_value(&db, KEY, CHANTIERS_DONE_FILE, done.to_str().unwrap(), T0).unwrap();
    let mut seen = UndatedByFile::new();
    let mut date = || date_new_done_steps(&db, KEY, dir.path(), &mut seen, DAY).unwrap();

    assert_eq!(date(), 0);
    assert_eq!(std::fs::read_to_string(&done).unwrap(), first);
    std::fs::write(
        &done,
        "## A\r\n- [x] review\r\n- [X] review\r\n- [x] review\r\n## B\r\n- [x] review",
    )
    .unwrap();

    assert_eq!(date(), 2);
    let stamped = "## A\r\n- [x] review · fait 17/12\r\n- [X] review · fait 17/12\r\n- [x] review\r\n## B\r\n- [x] review";
    assert_eq!(std::fs::read_to_string(&done).unwrap(), stamped);
    assert_eq!(date(), 0);
    assert_eq!(std::fs::read_to_string(&done).unwrap(), stamped);
}

#[tokio::test]
async fn a_step_follows_its_ticket_to_the_done_file_once_it_is_closed_and_not_before() {
    let f = Fixture::new();
    let db = f.open_db();
    for slug in ["still-open", "ended"] {
        add(
            &db,
            KEY,
            &NewTicket {
                slug,
                title: slug,
                ..NewTicket::default()
            },
            T0,
        )
        .unwrap();
    }
    close(&db, KEY, "ended", "test", "done", T0 + 1.0).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let files = Files {
        chantiers: dir.path().join("chantiers.md"),
        done: dir.path().join("faits.md"),
    };
    let md = "## A\n- [ ] Ship [ticket:ended]\n- [ ] Wait [ticket:still-open]\n- [ ] Ghost [ticket:unknown]\n- [ ] By hand\n- [~] Half [ticket:ended] · 50%\n";
    std::fs::write(&files.chantiers, md).unwrap();
    for (id, path) in [
        (CHANTIERS_FILE, &files.chantiers),
        (CHANTIERS_DONE_FILE, &files.done),
    ] {
        store_value(&db, KEY, id, path.to_str().unwrap(), T0).unwrap();
    }
    let ticked = tick_closed_tickets(&db, KEY, dir.path(), DAY).unwrap();
    assert_eq!(ticked, ["Ship [ticket:ended]", "Half [ticket:ended]"]);
    assert_eq!(
        std::fs::read_to_string(&files.chantiers).unwrap(),
        "## A\n- [ ] Wait [ticket:still-open]\n- [ ] Ghost [ticket:unknown]\n- [ ] By hand\n"
    );
    assert_eq!(
        std::fs::read_to_string(&files.done).unwrap(),
        "## A\n- [x] Half [ticket:ended] · fait 17/12\n- [x] Ship [ticket:ended] · fait 17/12\n"
    );
    assert_eq!(
        tick_closed_tickets(&db, KEY, dir.path(), DAY).unwrap(),
        Vec::<String>::new()
    );

    std::fs::write(&files.chantiers, "## A\n- [ ] Again [ticket:ended]\n").unwrap();
    let swarm = f.swarm(T0 + 60.0);
    ChantiersPass::default().run(&swarm).await.unwrap();
    assert_eq!(std::fs::read_to_string(&files.chantiers).unwrap(), "## A\n");
    assert!(
        std::fs::read_to_string(&files.done)
            .unwrap()
            .contains("- [x] Again [ticket:ended]"),
        "the daemon's round ticks it, as a click would"
    );
}

#[tokio::test]
async fn the_pass_dates_the_done_lines_written_without_a_date_after_its_first_round() {
    let f = Fixture::new();
    let db = f.open_db();
    let dir = tempfile::tempdir().unwrap();
    let (chantiers, done) = (dir.path().join("chantiers.md"), dir.path().join("faits.md"));
    std::fs::write(&chantiers, "## A\n").unwrap();
    std::fs::write(&done, "## A\n- [x] ancien\n").unwrap();
    store_value(&db, KEY, CHANTIERS_FILE, chantiers.to_str().unwrap(), T0).unwrap();
    store_value(&db, KEY, CHANTIERS_DONE_FILE, done.to_str().unwrap(), T0).unwrap();
    let swarm = f.swarm(T0 + 60.0);
    let mut pass = ChantiersPass::default();
    pass.run(&swarm).await.unwrap();
    assert_eq!(
        std::fs::read_to_string(&done).unwrap(),
        "## A\n- [x] ancien\n",
        "what the done file held when overlordd first read it stays undated"
    );
    std::fs::write(&done, "## A\n- [x] écrit à la main\n- [x] ancien\n").unwrap();
    pass.run(&swarm).await.unwrap();
    let d = crate::chantiers::today();
    assert_eq!(
        std::fs::read_to_string(&done).unwrap(),
        format!(
            "## A\n- [x] écrit à la main · fait {:02}/{:02}\n- [x] ancien\n",
            d.day(),
            d.month()
        )
    );
}
