//! A scout source's own icon: uploaded as base64 JSON, only a PNG, JPEG or WebP of the declared type and at most
//! 512 KiB (an SVG, which could carry script, never), checked here and forwarded to Vigie as its bytes; reset to the
//! logo. A refused upload never reaches Vigie.

use crate::tests::api_support;

use api_support::{As, Fixture, KEY, T0, app, audit_rows, send, sign_in};
use axum::http::{Method, StatusCode};
use base64::Engine as _;
use overlord_testkit::fake_vigie::{Answer, FakeVigie};
use serde_json::{Value, json};

const PNG_B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

struct Api {
    fixture: Fixture,
    app: axum::Router,
    browser: As,
    fake: FakeVigie,
}

fn api() -> Api {
    let fixture = Fixture::new();
    let fake = fixture.vigie();
    let session = sign_in(&fixture.open_db(), T0);
    let mut deps = fixture.deps();
    deps.web = Some(Fixture::web(true));
    Api {
        app: app(deps),
        fixture,
        browser: As::Session(session),
        fake,
    }
}

fn project() -> String {
    format!("project={}", KEY.replace('/', "%2F"))
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn png() -> Vec<u8> {
    base64::engine::general_purpose::STANDARD
        .decode(PNG_B64)
        .unwrap()
}

async fn upload(api: &Api, source: &str, body: &Value) -> api_support::Answer {
    send(
        &api.app,
        Method::PUT,
        &format!("/api/sources/{source}/icon?{}", project()),
        &api.browser,
        Some(&body.to_string()),
    )
    .await
}

#[tokio::test]
async fn a_valid_icon_goes_to_vigie_as_its_bytes_of_the_declared_type_and_is_audited() {
    let api = api();
    api.fake.route(
        "PUT",
        "/v1/sources/gmail-work/icon",
        Answer::json(
            200,
            &json!({"source": "gmail-work", "url": "/v1/sources/gmail-work/icon?v=cafe"}),
        ),
    );
    let res = upload(
        &api,
        "gmail-work",
        &json!({ "data": PNG_B64, "mimeType": "image/png" }),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(
        res.json()["url"],
        format!("/api/sources/gmail-work/icon?{}&v=cafe", project())
    );
    let sent = api.fake.requests_to("PUT", "/v1/sources/gmail-work/icon");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].raw, png());
    assert_eq!(sent[0].header("content-type"), Some("image/png"));
    let audit = audit_rows(&api.fixture.open_db());
    assert!(
        audit
            .iter()
            .any(|(_, verb, target, _, detail)| verb == "source.icon.set"
                && target.as_deref() == Some("gmail-work")
                && detail.as_deref() == Some(&format!("image/png, {} bytes", png().len()))),
        "{audit:?}"
    );
}

#[tokio::test]
async fn an_svg_a_gif_a_lie_about_the_type_or_non_base64_is_refused_and_never_reaches_vigie() {
    let api = api();
    let svg = b"<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";
    let gif = b"GIF89a\x01\x00\x01\x00\x00\x00\x00;";
    for body in [
        json!({ "data": b64(svg), "mimeType": "image/png" }),
        json!({ "data": b64(gif), "mimeType": "image/png" }),
        json!({ "data": PNG_B64, "mimeType": "image/jpeg" }),
        json!({ "data": "not base64!", "mimeType": "image/png" }),
        json!({ "data": b64(svg), "mimeType": "image/svg+xml" }),
    ] {
        let res = upload(&api, "slack", &body).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST, "{body} → {}", res.text);
    }
    assert_eq!(api.fake.requests().len(), 0);
}

#[tokio::test]
async fn an_icon_over_512_kib_is_refused_413_and_never_reaches_vigie() {
    let api = api();
    let mut big = png();
    big.resize(512 * 1024 + 1, 0);
    let res = upload(
        &api,
        "slack",
        &json!({ "data": b64(&big), "mimeType": "image/png" }),
    )
    .await;
    assert_eq!(res.status, StatusCode::PAYLOAD_TOO_LARGE, "{}", res.text);
    assert_eq!(api.fake.requests().len(), 0);
}

#[tokio::test]
async fn an_unknown_source_is_refused_and_never_reaches_vigie() {
    let api = api();
    let res = upload(
        &api,
        "telegram",
        &json!({ "data": PNG_B64, "mimeType": "image/png" }),
    )
    .await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "{}", res.text);
    assert_eq!(api.fake.requests().len(), 0);
}

#[tokio::test]
async fn an_upload_is_refused_while_vigie_is_off_and_reset_asks_vigie_to_drop_the_icon() {
    let fixture = Fixture::new();
    let browser = As::Session(sign_in(&fixture.open_db(), T0));
    let mut deps = fixture.deps();
    deps.web = Some(Fixture::web(true));
    let app = app(deps);
    let res = send(
        &app,
        Method::PUT,
        &format!("/api/sources/slack/icon?{}", project()),
        &browser,
        Some(&json!({ "data": PNG_B64, "mimeType": "image/png" }).to_string()),
    )
    .await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text);
    assert!(res.error().starts_with("to-dos are off"), "{}", res.error());

    // `vigie.enabled` is read on every call: switched on, the same API now reaches Vigie.
    let fake = fixture.vigie();
    fake.route(
        "DELETE",
        "/v1/sources/whatsapp/icon",
        Answer::json(200, &json!({ "source": "whatsapp", "url": null })),
    );
    let path = format!("/api/sources/whatsapp/icon?{}", project());
    let res = send(&app, Method::DELETE, &path, &browser, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    assert_eq!(res.json(), json!({ "source": "whatsapp", "url": null }));
    assert_eq!(
        fake.requests_to("DELETE", "/v1/sources/whatsapp/icon")
            .len(),
        1
    );
}
