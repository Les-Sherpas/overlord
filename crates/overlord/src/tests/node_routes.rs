//! The central's `/node/v1/enroll` through its real router, served in process: `overlord node join`'s enrollment
//! reaches it as it reaches a central, and a body that is no enroll request of this major is refused.

use std::sync::Arc;

use overlord_core::http::HttpClient;
use overlord_testkit::fake_origin;

use crate::node::enroll::issue;
use crate::node::identity::join;
use crate::node::registry::{NodeState, list};
use crate::tests::api_support::{Fixture, T0};
use crate::tests::in_process::InProcessServer;

const LAPTOP: &str = "laptop-work-fpwffdbk";

#[tokio::test]
async fn a_node_joins_through_the_centrals_enroll_route_and_a_bad_request_is_refused() {
    let fixture = Fixture::new();
    let origin = fake_origin();
    let _server = InProcessServer::serve(
        &fixture.env,
        &origin,
        crate::node::http::router(Arc::new(fixture.deps())),
    );
    let code = issue(&fixture.open_db(), LAPTOP, None, T0).unwrap();
    let node_dir = tempfile::tempdir().unwrap();
    let path = node_dir.path().join("node-identity.json");

    let wrong = join(&fixture.env, &path, &origin, "ovl_ne_unknown")
        .await
        .unwrap_err();
    assert!(
        wrong.message().contains("refused the enrollment (403)"),
        "{}",
        wrong.message()
    );
    let identity = join(&fixture.env, &path, &origin, &code.code)
        .await
        .unwrap();
    let nodes = list(&fixture.open_db()).unwrap();
    assert_eq!(nodes[0].id, *identity.node());
    assert_eq!(nodes[0].state, NodeState::Enrolled);

    let client = HttpClient::new(&fixture.env).unwrap();
    let url = format!("{origin}/node/v1/enroll");
    for body in [
        "not json".to_owned(),
        format!(
            r#"{{"v":2,"code":"{}","public_key":"{}"}}"#,
            code.code,
            "A".repeat(43)
        ),
    ] {
        let reply = client
            .raw(
                "POST",
                &url,
                &[("content-type", "application/json")],
                Some(body),
                None,
            )
            .await
            .unwrap();
        assert_eq!(reply.status, 400, "{}", reply.body);
        assert!(reply.body.contains("\"error\""), "{}", reply.body);
    }
}
