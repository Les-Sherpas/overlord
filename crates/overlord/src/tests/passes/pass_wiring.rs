//! The boot loop's own passes, run the way the daemon runs them (`Pass::run` on the swarm): what each does to the db and
//! whom it tells, with the same fixtures as the functions underneath.

use super::*;
use crate::swarm::pr_facts::PrsPass;
use crate::swarm::reconcile::ReconcilePass;
use crate::swarm::waits::WaitsPass;

#[tokio::test]
async fn the_waits_pass_releases_a_wait_on_a_merged_pull_request_and_wakes_its_session_once() {
    let fx = waits_fx();
    wait_on(&fx, "a", "merged", PR);
    fx.exec.on("gh pr view", Ran::ok(pr_json("MERGED")));
    fx.at(T0 + 10.0);
    let mut pass = WaitsPass::new(fx.exec());
    pass.run(&fx.swarm).await.unwrap();
    let sent = fx.told.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].0, "Ann");
    assert!(body(&sent[0]).contains("- o/r#7 merged (67516a8)"));
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(
        fx.told.sent().len(),
        1,
        "a released wait is not released again"
    );
}

#[tokio::test]
async fn the_reconcile_pass_nudges_an_idle_held_ticket_after_its_first_look_and_opens_the_stall_later()
 {
    let fx = Fx::new();
    fx.session("Ann");
    fx.ticket("a", "Ann", T0, None);
    started(&fx, "a");
    let mut pass = ReconcilePass::new(fx.exec());
    fx.at(T0 + 100.0);
    pass.run(&fx.swarm).await.unwrap();
    none(&fx.told.sent());
    fx.at(T0 + 200.0);
    pass.run(&fx.swarm).await.unwrap();
    let sent = fx.told.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(body(&sent[0]).contains("You are idle with this task assigned: continue it."));
    fx.at(T0 + 1300.0);
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(
        fx.open_alert("a", "stall").unwrap(),
        format!("Ann idle since {}", iso(Some(T0)).unwrap())
    );
}

#[tokio::test]
async fn the_prs_pass_records_the_pull_request_found_on_a_tickets_branch() {
    let fx = pr_fx();
    fx.ticket("s", "Ann", T0, Some("/wt/s"));
    fx.at(T0);
    let mut pass = PrsPass::new(fx.exec());
    pass.run(&fx.swarm).await.unwrap();
    assert_eq!(recorded(&fx, "s"), (Some(7), Some(PR.to_owned())));
}

#[tokio::test]
async fn the_alert_pass_tells_the_main_session_a_pane_gone_for_a_while_through_the_state_dirs_episodes()
 {
    let fx = alert_fx();
    fx.host.gone("Ann");
    let mut pass = crate::swarm::alerts::AlertPass;
    for t in [0.0, 60.0, 120.0, 180.0] {
        fx.at(T0 + t);
        pass.run(&fx.swarm).await.unwrap();
    }
    assert_eq!(
        fx.told.heads("[alert]"),
        strings(&["[alert] Ann pane gone"]),
        "one episode, told once"
    );
    assert!(fx.state().join("alerts.json").exists());
}
