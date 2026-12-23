//! A merge slot links its task to its repository at the order, by a pending link on the head branch its pull request
//! will have; the slots pass attaches the open pull request of that branch itself (`merge::attach::attach_found`), and
//! tells the slot's session, or tells it once why it cannot.

use super::*;

use crate::merge::attach::{AttachCtx, attach_found};
use crate::merge::slots::{count_events, event_kind::ATTACHED};
use crate::merge::train::{carried_prs, train_of_pr};
use crate::store::history;
use crate::tests::notice_support::{Told, body};

impl Suite {
    /// `slug`'s links, one line each: `<state> <branch> pr=<n|-> slot=<n|-> <how>`, by link id.
    fn links(&self, slug: &str) -> Vec<String> {
        self.db()
            .conn()
            .prepare(
                "SELECT state || ' ' || branch || ' pr=' || COALESCE(pr, '-') || ' slot=' || COALESCE(slot_no, '-')
                        || ' ' || how
                   FROM task_links WHERE workspace=?1 AND slug=?2 ORDER BY link_id",
            )
            .unwrap()
            .query_map([KEY, slug], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    /// One slots-pass attach of `slot_no` at `now`, the round's read showing `open` as the open pull request of each
    /// branch it names: what it attached, and the notices it sent.
    async fn attach_found_at(
        &self,
        slot_no: i64,
        now: f64,
        open: &[(&str, i64)],
    ) -> (Option<Slot>, Vec<(String, String)>) {
        let db = Arc::new(Mutex::new(self.db()));
        let slot = slot_of_no(&db.lock().unwrap(), KEY, slot_no)
            .unwrap()
            .unwrap();
        let exec: Arc<dyn Exec> = Arc::<FakeGh>::clone(&self.gh);
        let told = Told::default();
        let c = AttachCtx {
            db: &db,
            exec: &exec,
            github: &crate::github_app::daemon::DaemonGithub::none(),
            notify: &told,
            key: KEY,
            now,
        };
        let open_on = |branch: &str| open.iter().find(|(b, _)| *b == branch).map(|(_, n)| *n);
        let attached = attach_found(&c, &slot, &open_on).await.unwrap();
        (attached, told.sent())
    }
}

/// The notices sent to `session`.
fn to(sent: &[(String, String)], session: &str) -> Vec<(String, String)> {
    sent.iter().filter(|(s, _)| s == session).cloned().collect()
}

#[test]
fn an_order_links_its_task_by_a_pending_link_on_its_branch_and_a_cancel_drops_it() {
    let s = Suite::new();
    // No worktree: the task's own `feat/<slug>`.
    assert_eq!(s.order("fix-one", &[]).code, 0);
    let named = s.order("fix-one", &["--branch", "release/v2"]);
    assert_eq!(named.code, 0, "{}", named.out);
    assert_eq!(
        s.links("fix-one"),
        [
            "pending feat/fix-one pr=- slot=1 merge-slot",
            "pending release/v2 pr=- slot=2 merge-slot",
        ]
    );
    let blank = s.order("fix-one", &["--branch", " "]);
    assert_eq!(blank.code, 1, "{}", blank.out);
    assert!(
        blank.error().starts_with("--branch names the head branch"),
        "{}",
        blank.out
    );
    assert_eq!(s.cancel(2).code, 0);
    assert_eq!(
        s.links("fix-one"),
        ["pending feat/fix-one pr=- slot=1 merge-slot"]
    );
}

#[tokio::test]
async fn the_open_pull_request_of_a_slots_branch_attaches_itself_and_its_session_is_told() {
    let s = Suite::new();
    assert_eq!(s.order("fix-one", &[]).code, 0);
    // Nothing open on the branch yet: nothing attaches, the link waits.
    let (none, sent) = s.attach_found_at(1, T0 + 60.0, &[]).await;
    assert!(none.is_none() && sent.is_empty(), "{sent:?}");
    s.pr(REPO, 10, "OPEN", "main", SHA);
    let (attached, sent) = s
        .attach_found_at(1, T0 + 120.0, &[("feat/fix-one", 10)])
        .await;
    let attached = attached.expect("the pull request of the slot's branch attaches");
    assert_eq!(
        (attached.pr, attached.state.as_str()),
        (Some(10), "preparing")
    );
    assert_eq!(s.links("fix-one"), ["open pr-10 pr=10 slot=1 merge-slot"]);
    let ann = to(&sent, ANN);
    assert_eq!(ann.len(), 1, "{sent:?}");
    assert!(
        body(&ann[0]).starts_with(&format!(
            "overlord attached `{STORED}#10` on 1111111 to slot #1: it is the open pull request of branch `feat/fix-one`."
        )),
        "{}",
        ann[0].1
    );
    assert_eq!(
        to(&sent, ORCH).len(),
        1,
        "the orchestrator hears the attach: {sent:?}"
    );
}

#[test]
fn reattaching_a_cancelled_slots_pr_moves_its_checks_and_records_the_new_owner() {
    use overlord_core::github::{CheckRead, CheckState, CiCheck};

    use crate::merge::ci::slot_ci;
    use crate::store::{task_link_checks, task_links};

    let s = Suite::new();
    s.pr(REPO, 10, "OPEN", "main", SHA);
    let first = s.order("fix-one", &[]).slot();
    assert_eq!(s.attach(first, 10).code, 0);
    let db = s.db();
    let original = task_links::links_of(&db, KEY, "fix-one").unwrap()[0].link_id;

    s.pr(REPO, 20, "OPEN", "main", HEAD20);
    let newer = s.order("fix-one", &["--branch", "pr-20"]).slot();
    assert_eq!(s.attach(newer, 20).code, 0);
    let links = task_links::links_of(&db, KEY, "fix-one").unwrap();
    assert!(
        links
            .iter()
            .any(|link| link.pr == Some(20) && link.link_id > original)
    );

    task_link_checks::record(
        &db,
        KEY,
        original,
        SHA,
        &[CheckRead {
            check: CiCheck {
                name: "rust".into(),
                url: "https://ci.example/head".into(),
            },
            state: CheckState::Fail,
            started: None,
            finished: None,
            queued: false,
        }],
        T0,
    )
    .unwrap();
    task_link_checks::record_step(&db, KEY, original, SHA, "rust", "test", "").unwrap();
    db.conn()
        .execute(
            "INSERT INTO task_link_trunk_checks (workspace, link_id, kind, sha, name, state, url, since)
             VALUES (?1, ?2, 'queue', ?3, 'rust', 'pending', 'https://ci.example/queue', ?4)",
            rusqlite::params![KEY, original, HEAD20, T0],
        )
        .unwrap();
    let previous_ci = slot_ci(&db, KEY, first).unwrap().unwrap();
    assert_eq!(previous_ci.red_since, Some(T0));

    assert_eq!(s.cancel(first).code, 0);
    let replacement = s.order("fix-two", &[]).slot();
    assert_eq!(s.attach(replacement, 10).code, 0);

    let links = task_links::links_of(&db, KEY, "fix-two").unwrap();
    assert_eq!(
        (links[0].link_id, links[0].slot_no),
        (original, Some(replacement))
    );
    let current_ci = slot_ci(&db, KEY, replacement).unwrap().unwrap();
    assert_eq!(current_ci.red, previous_ci.red);
    assert_eq!(current_ci.red_since, previous_ci.red_since);
    let from = ["fix-one".to_owned()];
    let to = ["fix-two".to_owned()];
    assert!(
        !task_link_checks::checks_of_tasks(&db, KEY, &from)
            .unwrap()
            .contains_key(&original)
    );
    let head_checks = task_link_checks::checks_of_tasks(&db, KEY, &to).unwrap();
    assert_eq!(head_checks[&original].1[0].step.as_deref(), Some("test"));
    let trunk_checks = task_link_checks::trunk_of_tasks(&db, KEY, &to).unwrap();
    assert_eq!(trunk_checks[&original][0].sha, HEAD20);
    assert_eq!(trunk_checks[&original][0].checks[0].since, T0);
    for slug in ["fix-one", "fix-two"] {
        let page = history::page(&db, KEY, slug, None, history::PAGE_DEFAULT).unwrap();
        assert!(page.entries.iter().any(|entry| {
            entry.kind == "pr_opened" && entry.data.as_ref().is_some_and(|data| data["pr"] == 10)
        }));
    }
}

#[tokio::test]
async fn a_refused_attach_is_told_once_per_reason_the_link_waits_and_the_fix_attaches_it() {
    let s = Suite::new();
    assert_eq!(s.order("fix-one", &[]).code, 0);
    s.pr(REPO, 10, "OPEN", "main", SHA);
    s.retitle(REPO, 10, "fixes the thing");
    let (none, sent) = s
        .attach_found_at(1, T0 + 60.0, &[("feat/fix-one", 10)])
        .await;
    assert!(none.is_none());
    let ann = to(&sent, ANN);
    assert_eq!(ann.len(), 1, "{sent:?}");
    assert!(
        body(&ann[0]).starts_with(&format!(
            "overlord found `{STORED}#10` on branch `feat/fix-one` but cannot attach it to slot #1: "

        )) && body(&ann[0]).contains("retitle it"),
        "{}",
        ann[0].1
    );
    // The same refusal on the same head is told once; the link still waits for its pull request.
    let (none, sent) = s
        .attach_found_at(1, T0 + 120.0, &[("feat/fix-one", 10)])
        .await;
    assert!(none.is_none() && to(&sent, ANN).is_empty(), "{sent:?}");
    assert_eq!(
        s.links("fix-one"),
        ["pending feat/fix-one pr=- slot=1 merge-slot"]
    );
    s.retitle(REPO, 10, "fix: the thing");
    let (attached, _) = s
        .attach_found_at(1, T0 + 180.0, &[("feat/fix-one", 10)])
        .await;
    assert_eq!(attached.and_then(|a| a.pr), Some(10));
}

#[tokio::test]
async fn invalid_carriages_roll_back_auto_attach_and_the_corrected_train_retries() {
    let s = Suite::new();
    s.pr(REPO, 10, "OPEN", "main", SHA);
    let carriage = s.order("fix-one", &[]).slot();
    assert_eq!(s.attach(carriage, 10).code, 0);
    let slot = s.order("fix-two", &["--branch", "pr-20"]).slot();
    let ordered = s.slot(slot);
    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Carries #999\n");

    let (none, sent) = s.attach_found_at(slot, T0 + 60.0, &[("pr-20", 20)]).await;
    assert!(none.is_none());
    let refused = to(&sent, ANN);
    assert_eq!(refused.len(), 1, "{sent:?}");
    assert!(body(&refused[0]).contains(&format!("{STORED}#999 has no slot")));
    assert!(to(&sent, ORCH).is_empty(), "{sent:?}");

    let db = s.db();
    assert_eq!(s.slot(slot), ordered);
    assert_eq!(s.links("fix-two"), ["pending pr-20 pr=- slot=2 merge-slot"]);
    assert_eq!(count_events(&db, KEY, slot, ATTACHED).unwrap(), 0);
    assert!(
        history::page(&db, KEY, "fix-two", None, history::PAGE_DEFAULT)
            .unwrap()
            .entries
            .iter()
            .all(|e| e.kind != "pr_opened")
    );
    assert!(train_of_pr(&db, KEY, REPO, 20).unwrap().is_none());

    // This refusal occurs after #10 has been registered provisionally, not just before registration.
    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Carries #10, #20\n");
    let (none, sent) = s.attach_found_at(slot, T0 + 120.0, &[("pr-20", 20)]).await;
    assert!(none.is_none());
    assert!(sent.iter().any(|m| body(m).contains("cannot carry itself")));
    assert_eq!(s.slot(slot), ordered);
    assert!(train_of_pr(&db, KEY, REPO, 20).unwrap().is_none());
    assert_eq!(count_events(&db, KEY, carriage, "carried").unwrap(), 0);

    s.pr_body(REPO, 20, "OPEN", "main", HEAD20, "Carries #10\n");
    let (attached, _) = s.attach_found_at(slot, T0 + 180.0, &[("pr-20", 20)]).await;
    let attached = attached.expect("the corrected train attaches on the same pending slot");
    assert_eq!(
        (attached.pr, attached.state.as_str()),
        (Some(20), "preparing")
    );
    assert_eq!(s.links("fix-two"), ["open pr-20 pr=20 slot=2 merge-slot"]);
    assert_eq!(count_events(&db, KEY, slot, ATTACHED).unwrap(), 1);
    assert_eq!(carried_prs(&db, KEY, REPO, 20).unwrap(), [10]);
}
