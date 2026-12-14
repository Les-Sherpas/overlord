//! A slot whose head's migration steps collide with its base's is never told callable: a ready one goes back to
//! preparing, its session is told to renumber once per head and per base step, and `ready` is refused on that head.

use super::*;
use crate::merge::migration_steps::{COLLISION, MIGRATIONS_FILE};
use crate::merge::slots::{Update, plan, refresh, slot_json};
use crate::sha::short;

/// A `migrations.rs` whose `MIGRATIONS` holds main's steps 1 to `upto`, then `added` (`(number, code)` each).
fn migrations(upto: i64, added: &[(i64, &str)]) -> String {
    let mut steps: Vec<(i64, String)> = (1..=upto).map(|n| (n, format!("main {n}"))).collect();
    steps.extend(added.iter().map(|(n, c)| (*n, (*c).to_owned())));
    let body = steps
        .iter()
        .map(|(n, code)| {
            format!("    // {n}: step {n}\n    &|c: &Connection| c.execute_batch(\"{code}\"),\n")
        })
        .collect::<Vec<_>>()
        .concat();
    format!("pub const MIGRATIONS: &[Step<'static>] = &[\n{body}];\n")
}

/// `#5` open on `head`, green and approved, the orchestrator `Orch` running; its diff changes `file`.
fn green_approved(fx: &Fx, head: &str, file: &str) {
    fx.exec.on("gh auth token", Ran::ok("token"));
    fx.exec.on(
        "gh pr view",
        Ran::ok(
            json!({
                "state": "OPEN", "title": "fix: x", "headRefOid": head, "headRefName": "fix", "baseRefName": "main",
                "statusCheckRollup": [{
                    "name": "pr / rust", "status": "COMPLETED", "conclusion": "SUCCESS",
                    "detailsUrl": "https://ci.example/repos/1/pipeline/9",
                }],
            })
            .to_string(),
        ),
    );
    fx.exec.on(
        &format!("compare/main...{head}"),
        Ran::ok(format!(
            "diff --git a/{file} b/{file}\nindex 1..2 100644\n--- a/{file}\n+++ b/{file}\n@@ -1,1 +1,2 @@\n ctx\n+new\n"
        )),
    );
    fx.sql(&format!(
        "UPDATE merge_slot SET reviewer='Rev' WHERE pr=5;
         INSERT INTO merge_reviews (workspace, repo, pr, sha, reviewer, verdict, note, ts)
           VALUES ('{KEY}', '{MERGE_REPO}', 5, '{head}', 'Rev', 'approved', 'ok', {T0});"
    ));
}

/// The migration list GitHub serves at `git_ref`.
fn serve(fx: &Fx, git_ref: &str, text: String) {
    fx.exec.on(
        &format!("contents/{MIGRATIONS_FILE}?ref={git_ref}"),
        Ran::ok(text),
    );
}

fn told(fx: &Fx, who: &str) -> Vec<String> {
    fx.told
        .sent()
        .iter()
        .filter(|(to, _)| to == who)
        .map(|sent| body(sent).to_owned())
        .collect()
}

fn ready_to_call() -> String {
    format!(
        "slot #1 ({MERGE_REPO}#5) is ready to call: approved, green on {}. Call it (`merge_call` with `slot`: 1).",
        short(HEAD_A)
    )
}

async fn round(fx: &Fx, pass: &mut SlotsPass, at: f64) {
    fx.at(at);
    pass.run(&fx.swarm).await.unwrap();
}

fn ready_again(fx: &Fx) -> Result<Slot, Error> {
    let update = Update {
        ready: true,
        ..Update::default()
    };
    refresh(&fx.db(), KEY, 1, &update, fx.clock.now())
}

#[tokio::test]
async fn a_slot_whose_head_adds_no_migration_step_is_never_checked_and_is_told_callable() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    green_approved(&fx, HEAD_A, "src/a.rs");
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;
    assert_eq!(told(&fx, "Orch"), [ready_to_call()]);
    assert!(
        fx.exec.calls("contents/").is_empty(),
        "no migration list is read"
    );
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
}

#[tokio::test]
async fn a_ready_slot_numbering_a_step_main_already_has_goes_back_to_preparing_and_is_never_told_callable()
 {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    green_approved(&fx, HEAD_A, MIGRATIONS_FILE);
    serve(&fx, "main", migrations(61, &[]));
    serve(&fx, HEAD_A, migrations(57, &[(58, "mine")]));
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;

    let slot = merge_slot_now(&fx);
    assert_eq!(slot.state, SlotState::Preparing);
    let orch = told(&fx, "Orch");
    assert_eq!(orch.len(), 1, "{orch:?}");
    assert!(
        orch[0].starts_with(&format!(
            "slot #1 (`{MERGE_REPO}#5`) went back to preparing: its migration steps collide with main: step 58 \
             already on main (main ends at step 61). Do not call it"
        )),
        "{orch:?}"
    );
    assert_eq!(
        told(&fx, "Ann"),
        [
            "slot #1 went back to preparing: its migration steps collide with main: step 58 already on main (main ends \
          at step 61). main now has step 61: renumber yours to 62, rebase on origin/main, re-gate, push and \
          `merge_update` the slot's `head`, then mark it ready again."
        ]
    );
    let refused = ready_again(&fx).unwrap_err();
    assert!(
        refused
            .message()
            .contains("step 58 already on main (main ends at step 61)"),
        "{}",
        refused.message()
    );
    assert_eq!(
        slot_json(&fx.db(), &slot, T0 + 1.0).unwrap()["migrations"],
        "step 58 already on main (main ends at step 61)"
    );
    let waiting = plan(&fx.db(), KEY, T0 + 1.0).unwrap().places[0]
        .waiting
        .clone();
    assert_eq!(
        waiting,
        "its migration steps collide with main: step 58 already on main (main ends at step 61): its session \
         renumbers them"
    );

    round(&fx, &mut pass, T0 + 2.0).await;
    assert_eq!(fx.told.sent().len(), 2, "told once per head and main step");
    assert_eq!(count_events(&fx.db(), KEY, 1, COLLISION).unwrap(), 1);
}

#[tokio::test]
async fn a_slot_renumbered_after_mains_last_step_is_told_callable() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    green_approved(&fx, HEAD_A, MIGRATIONS_FILE);
    serve(&fx, "main", migrations(61, &[]));
    serve(&fx, HEAD_A, migrations(57, &[(62, "mine")]));
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;
    assert_eq!(told(&fx, "Orch"), [ready_to_call()]);
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    assert_eq!(count_events(&fx.db(), KEY, 1, COLLISION).unwrap(), 0);
}

#[tokio::test]
async fn a_slot_rewording_the_comments_of_mains_steps_is_told_callable() {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    green_approved(&fx, HEAD_A, MIGRATIONS_FILE);
    serve(&fx, "main", migrations(61, &[]));
    let reworded = migrations(61, &[])
        .replace("// 58: step 58", "// 58: step 58, reworded")
        .replace(
            "c.execute_batch(\"main 59\"),",
            "c.execute_batch(\"main 59\"), // runs once",
        );
    serve(&fx, HEAD_A, reworded);
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;
    assert_eq!(told(&fx, "Orch"), [ready_to_call()]);
    assert_eq!(merge_slot_now(&fx).state, SlotState::Ready);
    assert_eq!(count_events(&fx.db(), KEY, 1, COLLISION).unwrap(), 0);
}

#[tokio::test]
async fn a_main_move_that_takes_the_slots_step_demotes_it_once_and_each_further_move_tells_its_session_again()
 {
    let fx = Fx::new();
    merge_slot(&fx, "ready");
    orchestrator(&fx);
    green_approved(&fx, HEAD_A, MIGRATIONS_FILE);
    serve(&fx, "main", migrations(57, &[]));
    serve(&fx, HEAD_A, migrations(57, &[(58, "mine")]));
    let mut pass = SlotsPass::new(fx.exec());
    round(&fx, &mut pass, T0 + 1.0).await;
    assert_eq!(
        told(&fx, "Orch"),
        [ready_to_call()],
        "callable before main moves"
    );

    // Another pull request merged its own step 58.
    serve(&fx, "main", migrations(58, &[]));
    round(&fx, &mut pass, T0 + 2.0).await;
    assert_eq!(merge_slot_now(&fx).state, SlotState::Preparing);
    let ann = told(&fx, "Ann");
    assert_eq!(ann.len(), 1, "{ann:?}");
    assert!(
        ann[0].contains("main now has step 58: renumber yours to 59"),
        "{ann:?}"
    );
    assert_eq!(told(&fx, "Orch").len(), 2);

    round(&fx, &mut pass, T0 + 3.0).await;
    assert_eq!(told(&fx, "Ann").len(), 1, "one message per main move");
    assert_eq!(told(&fx, "Orch").len(), 2, "demoted once");

    serve(&fx, "main", migrations(59, &[]));
    round(&fx, &mut pass, T0 + 4.0).await;
    let ann = told(&fx, "Ann");
    assert_eq!(ann.len(), 2, "{ann:?}");
    assert!(
        ann[1].starts_with("slot #1's migration steps collide with main: step 58 already on main (main ends at step 59). main now has step 59: renumber yours to 60"),
        "{ann:?}"
    );
    assert_eq!(
        told(&fx, "Orch").len(),
        2,
        "a preparing slot is no news to the orchestrator"
    );
}
