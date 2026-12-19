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
