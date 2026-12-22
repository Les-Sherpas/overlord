//! `GET /memory` and `POST /memory/{id}/delete`: the Memory page's rows through the router. The meaning side of the
//! search is off (no model is loaded in a test), so a hit's keyword rank and BM25 are what show the shared recall ran.

use crate::tests::api_support;

use crate::config::stored::{MEMORY_BACKEND, MEMORY_EMBEDDER, MEMORY_RERANK};
use crate::memory::corpus::{Doc, Source};
use crate::memory::store;
use crate::store::stored::store_value;
use api_support::{As, Fixture, KEY, app, get, send, sign_in};
use axum::http::{Method, StatusCode};
use overlord_db::Db;
use serde_json::{Value, json};

const P: &str = "project=%2Ftest%2Fworkspace";

struct T {
    router: axum::Router,
    db: Db,
    session: api_support::Session,
    _f: Fixture,
}

fn put(db: &Db, source: Source, reference: &str, text: &str, ts: f64) {
    let doc = Doc {
        source,
        reference: reference.to_owned(),
        text: text.to_owned(),
        tags: vec![format!("subject:{reference}")],
        ts,
    };
    store::sync(db, KEY, source, reference, &[doc]).unwrap();
}

fn api() -> T {
    let f = Fixture::new();
    let mut deps = f.deps();
    deps.web = Some(Fixture::web());
    let db = f.open_db();
    let session = sign_in(&db, api_support::T0);
    store_value(&db, KEY, MEMORY_EMBEDDER, "off", 0.0).unwrap();
    store_value(&db, KEY, MEMORY_RERANK, "off", 0.0).unwrap();
    put(
        &db,
        Source::Note,
        "n1#0",
        "The merge guard refused the push",
        10.0,
    );
    put(
        &db,
        Source::Retain,
        "r1#0",
        "Lunch is at noon, the guard knows",
        30.0,
    );
    put(&db, Source::Subject, "s1#0", "Plan the lunch menu", 20.0);
    T {
        router: app(deps),
        db,
        session,
        _f: f,
    }
}

async fn rows(t: &T, query: &str) -> Value {
    let answer = get(&t.router, &format!("/api/memory?{P}{query}")).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
    answer.json()
}

fn sources(page: &Value) -> Vec<&str> {
    page["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["source"].as_str().unwrap())
        .collect()
}

async fn delete(t: &T, id: i64, who: &As) -> api_support::Answer {
    send(
        &t.router,
        Method::POST,
        &format!("/api/memory/{id}/delete?{P}"),
        who,
        Some("{}"),
    )
    .await
}

#[tokio::test]
async fn without_a_query_the_rows_are_newest_first_and_the_source_filter_narrows_them() {
    let t = api();
    t.db.conn()
        .execute(
            "INSERT INTO memory_docs (workspace, source, ref, text, ts)
             VALUES (?, 'pin', 'historic#0', 'An old pin', 5)",
            [KEY],
        )
        .unwrap();
    let page = rows(&t, "").await;
    assert_eq!(page["backend"], "local");
    assert_eq!(page["docs"], 3);
    assert_eq!(page["total"], 4);
    assert_eq!(sources(&page), ["retain", "subject", "note", "pin"]);
    assert_eq!(page["rows"][0]["rank"], Value::Null);
    let offset = rows(&t, "&offset=4").await;
    assert_eq!(offset["docs"], 3);
    assert_eq!(offset["total"], 4);
    assert_eq!(offset["rows"], json!([]));
    let page = rows(&t, "&source=note,retain").await;
    assert_eq!(page["docs"], 3);
    assert_eq!(page["total"], 2);
    assert_eq!(sources(&page), ["retain", "note"]);
    let page = rows(&t, "&since=15&until=25").await;
    assert_eq!(page["docs"], 3);
    assert_eq!(page["total"], 1);
    assert_eq!(sources(&page), ["subject"]);
    let bad = get(&t.router, &format!("/api/memory?{P}&source=nope")).await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_query_is_ranked_by_the_shared_recall_with_each_hits_scores() {
    let t = api();
    let page = rows(&t, "&q=guard").await;
    assert_eq!(page["query"], "guard");
    assert_eq!(page["docs"], 3);
    assert_eq!(page["total"], 2);
    assert!(page["vector"].as_str().unwrap().starts_with("skipped"));
    assert_eq!(page["rows"].as_array().unwrap().len(), 2);
    let first = &page["rows"][0];
    assert_eq!(first["rank"], 1);
    assert_eq!(first["lexical"]["rank"], 1);
    assert!(first["lexical"]["score"].is_number());
    assert!(first["score"].as_f64().unwrap() > 0.0);
    let unfiltered_note = page["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["source"] == "note")
        .unwrap()["lexical"]
        .clone();
    let only_note = rows(&t, "&q=guard&source=note").await;
    assert_eq!(only_note["docs"], 3);
    assert_eq!(only_note["total"], 1);
    assert_eq!(sources(&only_note), ["note"]);
    assert_eq!(only_note["rows"][0]["lexical"], unfiltered_note);
}

#[tokio::test]
async fn only_a_retained_row_deletes_and_a_derived_row_says_why_it_stays() {
    let t = api();
    let page = rows(&t, "").await;
    let by = |source: &str| {
        page["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["source"] == source)
            .unwrap()
            .clone()
    };
    let (note, retained) = (by("note"), by("retain"));
    assert_eq!(note["deletable"], false);
    assert!(
        note["undeletableReason"]
            .as_str()
            .unwrap()
            .contains("would write it again")
    );
    assert_eq!(retained["deletable"], true);
    let me = As::Session(t.session.clone());
    let refused = delete(&t, note["id"].as_i64().unwrap(), &me).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);
    let session_only = delete(&t, retained["id"].as_i64().unwrap(), &As::Bearer).await;
    assert_eq!(session_only.status, StatusCode::CONFLICT);
    let id = retained["id"].as_i64().unwrap();
    let done = delete(&t, id, &me).await;
    assert_eq!(done.status, StatusCode::OK, "{}", done.text);
    assert_eq!(done.json(), json!({ "id": id }));
    assert_eq!(sources(&rows(&t, "").await), ["subject", "note"]);
    let again = delete(&t, id, &me).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn an_off_or_hindsight_backend_says_why_there_is_nothing_to_show() {
    let t = api();
    store_value(&t.db, KEY, MEMORY_BACKEND, "off", 0.0).unwrap();
    let page = rows(&t, "").await;
    assert_eq!(page["backend"], "off");
    assert!(page["reason"].as_str().unwrap().contains("is off"));
    assert_eq!(page["rows"], json!([]));
    store_value(&t.db, KEY, MEMORY_BACKEND, "hindsight", 0.0).unwrap();
    let page = rows(&t, "&q=guard").await;
    assert_eq!(page["backend"], "hindsight");
    assert!(page["reason"].as_str().unwrap().contains("Hindsight"));
}
