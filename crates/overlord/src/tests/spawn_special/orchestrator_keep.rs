//! The daemon's `orchestrator` pass over a swarm on the fake session host: the keeper's production ops spawn the
//! orchestrator a workspace lacks and relaunch an idle one on the model the setting names.

use super::*;
use crate::config::stored::ORCHESTRATOR_MODEL;
use crate::daemon::boot::Pass;
use crate::orchestrator::keep::{ORCHESTRATOR, StandingPass};
use crate::store::stored::store_value;

#[tokio::test]
async fn a_workspace_with_no_orchestrator_gets_one_on_its_default_model_and_keeps_that_one() {
    let fx = Fx::new();
    let mut pass = StandingPass::new(ORCHESTRATOR);
    pass.run(&fx.swarm).await.unwrap();
    let first = fx.special(Profile::Orchestrator, None).unwrap();
    assert_eq!(first.model.as_deref(), Some(MODEL));
    assert!(first.pane.is_some());

    pass.run(&fx.swarm).await.unwrap();
    let again = fx.special(Profile::Orchestrator, None).unwrap();
    assert_eq!(
        again.name, first.name,
        "a live orchestrator is not respawned"
    );
    assert_eq!(
        fx.count(
            "SELECT COUNT(*) FROM sessions WHERE profile='orchestrator' AND workspace=?",
            [KEY]
        ),
        1
    );
}

#[tokio::test]
async fn an_idle_orchestrator_on_another_model_than_the_setting_is_relaunched_on_it() {
    let fx = Fx::new();
    let mut pass = StandingPass::new(ORCHESTRATOR);
    pass.run(&fx.swarm).await.unwrap();
    let before = fx.special(Profile::Orchestrator, None).unwrap();
    store_value(
        &fx.db(),
        KEY,
        ORCHESTRATOR_MODEL,
        "openrouter/other/new-model",
        T,
    )
    .unwrap();

    pass.run(&fx.swarm).await.unwrap();
    let after = fx.special(Profile::Orchestrator, None).unwrap();
    assert_eq!(after.name, before.name, "the session is kept");
    assert_eq!(after.model.as_deref(), Some("openrouter/other/new-model"));
}
