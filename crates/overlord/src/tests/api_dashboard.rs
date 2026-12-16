#![allow(clippy::unwrap_used)]

use axum::http::{Method, StatusCode};
use serde_json::json;

use super::api_support::{As, Fixture, KEY, T0, app, send};

fn path() -> String {
    format!("/api/dashboard/layout?project={}", KEY.replace('/', "%2F"))
}

#[tokio::test]
async fn a_layout_is_empty_until_written_then_read_back_whole() {
    let f = Fixture::new();
    let api = app(f.deps_at(T0));
    let empty = send(&api, Method::GET, &path(), &As::Bearer, None).await;
    assert_eq!(empty.status, StatusCode::OK);
    assert_eq!(empty.json(), json!({ "cards": [] }));

    let layout = json!({ "cards": [
        { "ref": "tasks", "col": 0, "row": 0, "w": 1, "h": 2 },
        { "ref": "reference/main", "col": 1, "row": 3, "w": 1, "h": 1 },
    ] });
    let put = send(
        &api,
        Method::PUT,
        &path(),
        &As::Bearer,
        Some(&layout.to_string()),
    )
    .await;
    assert_eq!(put.status, StatusCode::OK);
    let read = send(&api, Method::GET, &path(), &As::Bearer, None).await;
    assert_eq!(read.json(), layout);

    let replaced = json!({ "cards": [{ "ref": "week", "col": 0, "row": 0, "w": 2, "h": 1 }] });
    send(
        &api,
        Method::PUT,
        &path(),
        &As::Bearer,
        Some(&replaced.to_string()),
    )
    .await;
    let read = send(&api, Method::GET, &path(), &As::Bearer, None).await;
    assert_eq!(read.json(), replaced, "a write replaces, never merges");
}

#[tokio::test]
async fn a_cell_outside_the_two_columns_is_refused() {
    let f = Fixture::new();
    let api = app(f.deps_at(T0));
    for cell in [
        json!({ "ref": "tasks", "col": 2, "row": 0, "w": 1, "h": 1 }),
        json!({ "ref": "tasks", "col": 0, "row": 0, "w": 3, "h": 1 }),
        json!({ "ref": "tasks", "col": 0, "row": 0, "w": 1, "h": 0 }),
        json!({ "ref": "", "col": 0, "row": 0, "w": 1, "h": 1 }),
    ] {
        let body = json!({ "cards": [cell] }).to_string();
        let put = send(&api, Method::PUT, &path(), &As::Bearer, Some(&body)).await;
        assert_eq!(put.status, StatusCode::BAD_REQUEST, "{body}");
    }
}
