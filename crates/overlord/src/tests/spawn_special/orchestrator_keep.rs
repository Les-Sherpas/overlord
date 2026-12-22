//! The daemon's `orchestrator` pass over a swarm on the fake session host: the keeper's production ops spawn the
//! orchestrator a workspace lacks on the role's model, and leave a live one on its own.

use super::*;
use crate::daemon::boot::Pass;
use crate::model::thinking::ThinkingLevel;
use crate::orchestrator::keep::{ORCHESTRATOR, StandingPass};
use crate::role_models::{RoleModel, write_role_model};

#[tokio::test]
async fn a_workspace_with_no_orchestrator_gets_one_on_its_default_model_and_keeps_that_one() {
    let fx = Fx::new();
    let mut pass = StandingPass::new(ORCHESTRATOR);
    pass.run(&fx.swarm).await.unwrap();
    let first = fx.special(Profile::Orchestrator).unwrap();
    assert_eq!(first.model.as_deref(), Some(MODEL));
    assert!(first.pane.is_some());

    pass.run(&fx.swarm).await.unwrap();
    let again = fx.special(Profile::Orchestrator).unwrap();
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
async fn a_role_model_change_reaches_the_next_orchestrator_and_leaves_the_live_one_on_its_own() {
    let fx = Fx::new();
    let mut pass = StandingPass::new(ORCHESTRATOR);
    pass.run(&fx.swarm).await.unwrap();
    let before = fx.special(Profile::Orchestrator).unwrap();
    write_role_model(
        &fx.db(),
        KEY,
        Profile::Orchestrator,
        &RoleModel {
            model: Some("openrouter/other/new-model".to_owned()),
            effort: Some(ThinkingLevel::High),
        },
        T,
    )
    .unwrap();

    pass.run(&fx.swarm).await.unwrap();
    let kept = fx.special(Profile::Orchestrator).unwrap();
    assert_eq!(kept.name, before.name, "the live one is kept");
    assert_eq!(kept.model, before.model, "on its own model");

    fx.db()
        .conn()
        .execute("DELETE FROM sessions WHERE profile='orchestrator'", [])
        .unwrap();
    pass.run(&fx.swarm).await.unwrap();
    let next = fx.special(Profile::Orchestrator).unwrap();
    assert_eq!(next.model.as_deref(), Some("openrouter/other/new-model"));
    assert_eq!(next.model_effort.as_deref(), Some("high"));
}
