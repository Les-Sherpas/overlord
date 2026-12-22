//! The daemon's `orchestrator` pass over a swarm on the fake session host: the keeper's production ops spawn the
//! orchestrator a workspace lacks on the role's model, and leave a live one on its own.

use super::*;
use crate::daemon::boot::Pass;
use crate::orchestrator::keep::{ORCHESTRATOR, StandingPass};
use crate::role_models::{RoleModel, write_role_model};

fn with_efforts(fx: &mut Fx, efforts: &Value) {
    let catalog = fx.world.state_dir().join("role-catalog.json");
    std::fs::write(&catalog, json!({ "efforts": efforts }).to_string()).unwrap();
    fx.swarm.env = fx
        .swarm
        .env
        .clone()
        .with(crate::catalog::CATALOG_ENV, catalog.to_str().unwrap());
}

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
    let mut fx = Fx::new();
    with_efforts(
        &mut fx,
        &json!({ "openrouter/other/new-model": ["super-fast"] }),
    );
    let mut pass = StandingPass::new(ORCHESTRATOR);
    pass.run(&fx.swarm).await.unwrap();
    let before = fx.special(Profile::Orchestrator).unwrap();
    write_role_model(
        &fx.db(),
        KEY,
        Profile::Orchestrator,
        &RoleModel {
            model: Some("openrouter/other/new-model".to_owned()),
            effort: Some("super-fast".to_owned()),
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
    assert_eq!(
        next.model.as_deref(),
        Some("openrouter/other/new-model:super-fast")
    );
    let specs = fx.specs();
    assert_eq!(
        specs.last().unwrap()["model"],
        "openrouter/other/new-model:super-fast"
    );
}

#[tokio::test]
async fn the_orchestrator_starts_without_an_inherited_effort_its_model_does_not_serve() {
    let mut fx = Fx::new();
    with_efforts(&mut fx, &json!({ (MODEL): ["super-fast"], "p/none": [] }));
    write_role_model(
        &fx.db(),
        KEY,
        Profile::Lead,
        &RoleModel {
            model: Some(MODEL.to_owned()),
            effort: Some("super-fast".to_owned()),
        },
        T,
    )
    .unwrap();
    write_role_model(
        &fx.db(),
        KEY,
        Profile::Orchestrator,
        &RoleModel {
            model: Some("p/none".to_owned()),
            effort: None,
        },
        T,
    )
    .unwrap();
    StandingPass::new(ORCHESTRATOR)
        .run(&fx.swarm)
        .await
        .unwrap();
    let row = fx.special(Profile::Orchestrator).unwrap();
    assert_eq!(row.model.as_deref(), Some("p/none"));
    assert_eq!(fx.specs().last().unwrap()["model"], "p/none");
}
