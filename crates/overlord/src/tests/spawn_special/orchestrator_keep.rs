//! The daemon's `orchestrator` pass over a swarm on the fake session host: the keeper's production ops spawn the
//! orchestrator a workspace lacks on the role's model, and leave a live one on its own.

use super::*;
use crate::daemon::boot::Pass;
use crate::orchestrator::keep::{ORCHESTRATOR, StandingPass};
use crate::role_models::{RoleModel, write_role_model};
use crate::swarm::restore::restore_one;
use crate::swarm::set_model::{LiveCatalog, SetModelOptions, restart_session, set_model};

fn with_efforts(fx: &mut Fx, efforts: &Value) {
    let catalog = fx.world.state_dir().join(MODEL_CATALOG);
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
    assert_eq!(next.model.as_deref(), Some("openrouter/other/new-model"));
    assert_eq!(next.model_effort.as_deref(), Some("super-fast"));
    let specs = fx.specs();
    let spec = specs.last().unwrap();
    assert_eq!(spec["model"], "openrouter/other/new-model");
    assert_eq!(spec["thinking"], "super-fast");

    write_role_model(
        &fx.db(),
        KEY,
        Profile::Orchestrator,
        &RoleModel::default(),
        T,
    )
    .unwrap();
    fx.swarm
        .host
        .stop(next.pane.as_deref().unwrap())
        .await
        .unwrap();
    restore_one(&fx.swarm, KEY, &next.name).await.unwrap();
    let specs = fx.specs();
    let restored = specs.last().unwrap();
    assert_eq!(restored["model"], "openrouter/other/new-model");
    assert_eq!(restored["thinking"], "super-fast");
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
    assert_eq!(row.model_effort, None);
    let specs = fx.specs();
    let spec = specs.last().unwrap();
    assert_eq!(spec["model"], "p/none");
    assert!(spec["thinking"].is_null());
}

#[tokio::test]
async fn sessions_leave_the_model_to_omp_when_nothing_is_configured() {
    let fx = Fx::new();
    {
        let db = fx.db();
        let lead = crate::store::sessions::main_session(&db, KEY).unwrap();
        crate::store::sessions::set_model(&db, KEY, &lead.name, None).unwrap();
        write_role_model(&db, KEY, Profile::Lead, &RoleModel::default(), T).unwrap();
    }

    crate::swarm::sessions_life::spawn_session(&fx.swarm, KEY, None)
        .await
        .unwrap();
    StandingPass::new(ORCHESTRATOR)
        .run(&fx.swarm)
        .await
        .unwrap();

    let specs = fx.specs();
    let [worker, orchestrator] = specs.as_slice() else {
        panic!("expected a worker and an orchestrator launch, got {specs:?}");
    };
    for spec in [worker, orchestrator] {
        assert!(spec["model"].is_null());
        assert!(spec["thinking"].is_null());
    }
}

#[tokio::test]
async fn forced_restart_uses_a_live_exact_model_switch_instead_of_stale_argv() {
    let mut fx = Fx::new();
    with_efforts(
        &mut fx,
        &json!({ "p/literal": ["high"], "p/literal:high": [] }),
    );
    StandingPass::new(ORCHESTRATOR)
        .run(&fx.swarm)
        .await
        .unwrap();
    let row = fx.special(Profile::Orchestrator).unwrap();
    let pane = row.pane.unwrap();
    let selector = "p/literal:high";
    set_model(
        &fx.swarm,
        KEY,
        &row.name,
        selector,
        &SetModelOptions {
            catalog: Some(Arc::new(LiveCatalog {
                env: fx.swarm.env.clone(),
            })),
            ..SetModelOptions::default()
        },
    )
    .await
    .unwrap();

    let rpc = Arc::clone(&fx.rpc);
    restart_session(
        &fx.swarm,
        KEY,
        &row.name,
        None,
        &SetModelOptions {
            force: true,
            stop: Some(Arc::new(move |_| {
                rpc.lock().unwrap().sessions.get_mut(&pane).unwrap().running = false;
                Ok(())
            })),
            ..SetModelOptions::default()
        },
    )
    .await
    .unwrap();

    let specs = fx.specs();
    let spec = specs.last().unwrap();
    assert_eq!(spec["model"], selector);
    assert!(spec["thinking"].is_null());
}

#[tokio::test]
async fn forced_restart_does_not_stop_an_agent_if_its_exact_saved_choice_disappeared() {
    for (model, effort, refused) in [
        ("p/m:high", None, "unknown model 'p/m:high'"),
        (
            "p/m",
            Some("persistent"),
            "does not offer effort 'persistent'",
        ),
    ] {
        let mut fx = Fx::new();
        with_efforts(&mut fx, &json!({ "p/m": ["high"] }));
        StandingPass::new(ORCHESTRATOR)
            .run(&fx.swarm)
            .await
            .unwrap();
        let row = fx.special(Profile::Orchestrator).unwrap();
        let pane = row.pane.unwrap();
        crate::store::sessions::write_model(&fx.db(), KEY, &row.name, Some(model), effort).unwrap();
        let rpc = Arc::clone(&fx.rpc);
        let stopped_pane = pane.clone();
        let options = SetModelOptions {
            force: true,
            stop: Some(Arc::new(move |_| {
                rpc.lock()
                    .unwrap()
                    .sessions
                    .get_mut(&stopped_pane)
                    .unwrap()
                    .running = false;
                Ok(())
            })),
            ..SetModelOptions::default()
        };

        let err = restart_session(&fx.swarm, KEY, &row.name, None, &options)
            .await
            .unwrap_err();
        assert!(err.message().contains(refused), "{}", err.message());

        let keep = SetModelOptions {
            keep: true,
            ..options
        };
        let err = set_model(&fx.swarm, KEY, &row.name, "", &keep)
            .await
            .unwrap_err();
        assert!(err.message().contains(refused), "{}", err.message());
        let rpc = fx.rpc.lock().unwrap();
        assert!(rpc.sessions[&pane].running);
        assert_eq!(rpc.specs.len(), 1, "the only start was the original child");
    }
}

#[tokio::test]
async fn a_denied_switch_keeps_the_saved_choice_and_a_success_saves_omps_actual_choice() {
    let mut fx = Fx::new();
    with_efforts(
        &mut fx,
        &json!({ "p/wanted": ["high"], "p/applied:high": ["fast"] }),
    );
    StandingPass::new(ORCHESTRATOR)
        .run(&fx.swarm)
        .await
        .unwrap();
    let row = fx.special(Profile::Orchestrator).unwrap();
    let options = SetModelOptions {
        catalog: Some(Arc::new(LiveCatalog {
            env: fx.swarm.env.clone(),
        })),
        ..SetModelOptions::default()
    };
    let requested = "p/wanted:high";
    *fx.sessions.next_switch.lock().unwrap() = Some(Err(Error::refused("a switch was denied")));
    let e = set_model(&fx.swarm, KEY, &row.name, requested, &options)
        .await
        .unwrap_err();
    assert_eq!(e.message(), "a switch was denied");
    let still = fx.special(Profile::Orchestrator).unwrap();
    assert_eq!(still.model, row.model);
    assert_eq!(still.model_effort, row.model_effort);

    *fx.sessions.next_switch.lock().unwrap() = Some(Ok(SessionModel {
        model: "p/applied:high".to_owned(),
        thinking: Some("fast".to_owned()),
    }));
    let switched = set_model(&fx.swarm, KEY, &row.name, requested, &options)
        .await
        .unwrap();
    assert_eq!(switched["model"], "p/applied:high:fast");
    let saved = fx.special(Profile::Orchestrator).unwrap();
    assert_eq!(saved.model.as_deref(), Some("p/applied:high"));
    assert_eq!(saved.model_effort.as_deref(), Some("fast"));
    assert!(saved.model_exact);

    set_model(&fx.swarm, KEY, &row.name, "", &options)
        .await
        .unwrap();
    let cleared = fx.special(Profile::Orchestrator).unwrap();
    assert!(cleared.model.is_none());
    assert!(cleared.model_effort.is_none());
}
