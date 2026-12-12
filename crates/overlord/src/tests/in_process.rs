//! An axum router answered in this process: requests to its origin on a test's network (`Env::http_routes`) reach the
//! router as a function call on a runtime of its own, no socket involved. The runtime is the router's own so a handler
//! that blocks (a verb's `spawn_blocking`, a nested `block_on`) behaves as under overlordd, whatever runtime the client
//! sends from.

use std::net::SocketAddr;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use overlord_core::Env;
use overlord_core::http::HttpRoute;
use tower::ServiceExt as _;

/// The peer every in-process request comes from, as a loopback client would.
const PEER: ([u8; 4], u16) = ([127, 0, 0, 1], 40_000);

/// A router served on `origin` of a test's network until dropped.
pub struct InProcessServer {
    runtime: Option<tokio::runtime::Runtime>,
}

impl InProcessServer {
    /// Serves `router` on `origin` (`http://127.0.0.1:<port>`) for `env` and every environment sharing its network.
    pub fn serve(env: &Env, origin: &str, router: Router) -> InProcessServer {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let handle = runtime.handle().clone();
        env.http_routes().serve(
            origin,
            HttpRoute::from_async(move |request| {
                let answered = handle.spawn(answer(router.clone(), request));
                async move {
                    answered.await.unwrap_or_else(|e| {
                        http::Response::builder()
                            .status(500)
                            .body(format!("the in-process router failed: {e}").into_bytes())
                            .unwrap()
                    })
                }
            }),
        );
        InProcessServer {
            runtime: Some(runtime),
        }
    }
}

impl Drop for InProcessServer {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// `request` through `router`, the reply's body read whole.
async fn answer(router: Router, request: http::Request<Vec<u8>>) -> http::Response<Vec<u8>> {
    let mut request = request.map(Body::from);
    request
        .extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(PEER)));
    let reply = router.oneshot(request).await.unwrap();
    let (head, body) = reply.into_parts();
    let body = axum::body::to_bytes(body, usize::MAX)
        .await
        .map_or_else(|_| Vec::new(), |bytes| bytes.to_vec());
    http::Response::from_parts(head, body)
}
