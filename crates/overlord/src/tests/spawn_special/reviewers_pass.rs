//! The daemon's `reviewers` pass over a swarm on the fake session host: the pool's production ops spawn a reviewer
//! per slot and retire the ones beyond a lowered size.

use super::*;
use crate::config::stored::POOL_SIZE;
use crate::daemon::boot::Pass;
use crate::reviewer::pool::ReviewersPass;
use crate::store::stored::store_value;

fn slots(fx: &Fx) -> Vec<String> {
    let db = fx.db();
    let mut stmt = db
        .conn()
        .prepare("SELECT instance FROM sessions WHERE profile='reviewer' AND workspace=? ORDER BY instance")
        .unwrap();
    stmt.query_map([KEY], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[tokio::test]
async fn the_pass_spawns_a_reviewer_per_slot_and_retires_the_ones_beyond_a_lowered_size() {
    let fx = Fx::new();
    store_value(&fx.db(), KEY, POOL_SIZE, "2", T).unwrap();
    let mut pass = ReviewersPass::default();
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(slots(&fx), ["1", "2"]);
    let beyond = fx.special(Profile::Reviewer, Some("2")).unwrap();
    let pane = beyond.pane.clone().unwrap();
    assert!(fx.rpc.lock().unwrap().sessions.contains_key(&pane));

    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(slots(&fx), ["1", "2"], "a full pool is left alone");

    store_value(&fx.db(), KEY, POOL_SIZE, "1", T).unwrap();
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(slots(&fx), ["1"]);
    assert!(
        !fx.rpc.lock().unwrap().sessions.contains_key(&pane),
        "the retired reviewer's home is closed"
    );
}
