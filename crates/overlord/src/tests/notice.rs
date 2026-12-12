//! `crate::notice::RpcNotify`: a notice is the session host's `notify` (a follow-up prompt on a host without omp's
//! IRC, as this fake is), and the host's refusal is the notice's error.

use std::sync::Arc;

use crate::notice::{Notice, OVERLORD, RpcNotify, tell};
use serde_json::json;

use crate::tests::api_support::FakeBackend;

fn merged() -> Notice<'static> {
    Notice {
        tag: "merge",
        subject: "o/r#12 merged",
        from: OVERLORD,
        body: "Next: none.",
    }
}

#[tokio::test]
async fn a_notice_is_one_follow_up_prompt_into_the_session() {
    let rpc = FakeBackend::default();
    let n = RpcNotify::new(Arc::new(rpc.clone()));
    tell(&n, "Ann", &merged()).await.unwrap();
    assert_eq!(
        rpc.calls(),
        [json!(["prompt", "Ann", merged().text(), "followUp", []])]
    );
}

#[tokio::test]
async fn a_refused_prompt_is_the_notice_error() {
    let rpc = FakeBackend::default();
    rpc.0
        .lock()
        .unwrap()
        .refuse
        .insert("prompt".to_owned(), "rpc Ann is not running".to_owned());
    let n = RpcNotify::new(Arc::new(rpc));
    let err = tell(&n, "Ann", &merged()).await.unwrap_err();
    assert_eq!(err.message(), "rpc Ann is not running");
}
