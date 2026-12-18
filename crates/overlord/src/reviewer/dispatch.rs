//! Hand the pool's waiting review requests out and tell each assignee. The db is taken
//! behind its lock, held only around each read or write, never across a notice.

use std::sync::Mutex;

use overlord_core::Error;
use overlord_db::Db;

use super::requests::{
    RequestKind, ReviewRequest, assign, describe_request, drops_due, due_for_escalation,
    held_requests, mark_dropped, mark_escalated, settle, take_back,
};
use crate::config::stored::{QUEUE_MINUTES, QUEUE_SETTING};
use crate::locks::lock;
use crate::notice::{Notice, Notify, OVERLORD, tell, tell_main};
use crate::store::stored::stored_int;
use crate::store::workspaces::workspace_keys;

/// One workspace's dispatch: `<what> → <reviewer>` per ask told, then `<what>: waited N min` per request the main
/// session was told has waited past `reviewers.queue-minutes`. An ask whose notice is refused goes back to the head of
/// the queue.
pub async fn dispatch_reviews(
    db: &Mutex<Db>,
    key: &str,
    notify: &dyn Notify,
    now: f64,
) -> Result<Vec<String>, Error> {
    let assignments = {
        let db = lock(db);
        settle(&db, key, now)?;
        assign(&db, key, now)?
    };
    let mut sent = Vec::new();
    for a in assignments {
        let bracket = format!("[{}] ", a.request.slug);
        let notice = Notice {
            tag: &a.request.slug,
            subject: a
                .request
                .subject
                .strip_prefix(&bracket)
                .unwrap_or(&a.request.subject),
            from: OVERLORD,
            body: &a.request.body,
        };
        match tell(notify, &a.reviewer, &notice).await {
            Ok(()) => sent.push(format!("{} → {}", describe_request(&a.request), a.reviewer)),
            Err(e) => {
                let why = format!("ask not told: {}", e.message());
                tracing::info!(
                    "reviewers {key}: {} → {}: {why}",
                    describe_request(&a.request),
                    a.reviewer
                );
                take_back(&lock(db), key, a.request.id, now, &why)?;
            }
        }
    }
    sent.extend(tell_drops(db, key, notify).await?);
    sent.extend(escalate_waiting(db, key, notify, now).await?);
    Ok(sent)
}

/// Tell each reviewer whose held request closed with no verdict (superseded by a newer head, its head moved or turned
/// red, its slot closed) to drop it: a review of a stale or red head is wasted. A reviewer already holding a newer
/// request of the same pull request is not told apart: that ask says it replaces the old one. Told once, best effort:
/// a reviewer that cannot be reached has nothing to drop.
async fn tell_drops(db: &Mutex<Db>, key: &str, notify: &dyn Notify) -> Result<Vec<String>, Error> {
    let due = drops_due(&lock(db), key)?;
    let mut told = Vec::new();
    for r in due {
        let Some(reviewer) = r.reviewer.clone() else {
            mark_dropped(&lock(db), r.id)?;
            continue;
        };
        let replaced = held_requests(&lock(db), key, &reviewer)?
            .iter()
            .any(|h| h.kind == RequestKind::Merge && h.repo == r.repo && h.pr == r.pr);
        if !replaced {
            let what = describe_request(&r);
            let subject = format!("review dropped: {what}");
            let body = format!(
                "Drop your review of {what}: {}. Record no verdict on it; overlord asks again when there is a head to \
                 review.",
                r.note
            );
            let notice = Notice {
                tag: &r.slug,
                subject: &subject,
                from: OVERLORD,
                body: &body,
            };
            match tell(notify, &reviewer, &notice).await {
                Ok(()) => told.push(format!("{what}: dropped by {reviewer}")),
                Err(e) => tracing::info!(
                    "reviewers {key}: {what}: drop not told to {reviewer}: {}",
                    e.message()
                ),
            }
        }
        mark_dropped(&lock(db), r.id)?;
    }
    Ok(told)
}

/// Tell the main session once of each request that has waited past `reviewers.queue-minutes` with no reviewer to take
/// it. A notice that is refused records nothing, so the next pass tries again.
async fn escalate_waiting(
    db: &Mutex<Db>,
    key: &str,
    notify: &dyn Notify,
    now: f64,
) -> Result<Vec<String>, Error> {
    let (queue_minutes, due) = {
        let db = lock(db);
        let minutes = stored_int(&db, key, QUEUE_SETTING, QUEUE_MINUTES)?.max(1);
        (minutes, due_for_escalation(&db, key, minutes, now)?)
    };
    let mut told = Vec::new();
    for (r, waited) in due {
        let subject = match r.kind {
            RequestKind::Condition => format!(
                "{} review {} has waited {waited} min: no idle reviewer",
                describe_request(&r),
                r.id
            ),
            RequestKind::Merge => format!(
                "#{} review {} has waited {waited} min: no idle reviewer",
                r.pr.unwrap_or(0),
                r.id
            ),
        };
        let body = escalation_body(&r, waited, queue_minutes);
        let notice = Notice {
            tag: "review-queue",
            subject: &subject,
            from: OVERLORD,
            body: &body,
        };
        match tell_main(notify, db, key, &notice).await {
            Ok(()) => {
                mark_escalated(&lock(db), r.id, now)?;
                told.push(format!("{}: waited {waited} min", describe_request(&r)));
            }
            Err(e) => tracing::info!(
                "reviewers {key}: {} escalation not told: {}",
                describe_request(&r),
                e.message()
            ),
        }
    }
    Ok(told)
}

fn escalation_body(r: &ReviewRequest, waited: i64, queue_minutes: i64) -> String {
    if r.kind == RequestKind::Condition {
        return format!(
            "The condition review `{}` (request {}) has waited {waited} min for a reviewer, past `{QUEUE_SETTING}` \
             ({queue_minutes} min): every live pool reviewer is held or none is live. The cards waiting on it stay \
             parked until a reviewer takes it; raise `reviewers.pool_size` for more room, or leave it: the review goes \
             out as soon as a reviewer frees.",
            r.probe.as_deref().unwrap_or(&r.slug),
            r.id
        );
    }
    format!(
        "`{}` (request {}, slot `{}`) has waited {waited} min for a reviewer, past `{QUEUE_SETTING}` \
         ({queue_minutes} min): every live pool reviewer is held or none is live. overlordd retries a slot that \
         failed to start sooner while a review waits; raise `reviewers.pool_size` for more room, or leave it: the review goes out as soon \
         as a reviewer frees. A request pinned to a live reviewer never waits here.",
        describe_request(r),
        r.id,
        r.slug
    )
}

/// Every workspace's dispatch, in creation order; one workspace's failure never stops the next.
pub async fn dispatch_all(db: &Mutex<Db>, notify: &dyn Notify, now: f64) -> Vec<String> {
    let keys = workspace_keys(&lock(db));
    let keys = match keys {
        Ok(k) => k,
        Err(e) => {
            tracing::info!("reviewers: list workspaces: {}", e.message());
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    for key in keys {
        match dispatch_reviews(db, &key, notify, now).await {
            Ok(sent) => {
                for s in sent {
                    out.push(format!("{key}: {s}"));
                }
            }
            Err(e) => tracing::info!("reviewers {key}: {}", e.message()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use std::sync::Mutex;

    use overlord_db::testdb;
    use rusqlite::params;

    use super::*;
    use crate::config::stored::QUEUE_SETTING;
    use crate::merge::slots::{NewVerdict, Verdict, record_verdict, slot_of_pr};
    use crate::notice::RecordingNotify;
    use crate::reviewer::requests::{
        Ask, MergeAsk, RequestState, assign, held_by, open_requests, pin_for, request_merge,
        take_back_from,
    };
    use crate::store::sessions::{NewSession, add_worker};
    use crate::store::stored::store_value;
    use crate::store::tickets::{NewTicket, add as add_ticket};
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use crate::tests::slot_support::{ReadySlot, ready_slot};

    const KEY: &str = "/test/workspace";
    const REPO: &str = "Les-Sherpas/overlord";
    /// The slug as the db stores it (migration step 95): a notice quoting a stored request names it so.
    const STORED: &str = "les-sherpas/overlord";
    const T0: f64 = 1_800_000_000.0;

    fn add_reviewer(db: &Db, session: &str, idle: f64, slot: &str) {
        add_reviewer_in(db, KEY, session, idle, slot);
    }

    fn add_reviewer_in(db: &Db, key: &str, session: &str, idle: f64, slot: &str) {
        db.conn()
            .execute(
                "INSERT INTO sessions (profile, workspace, instance, name, pane, created_ts, idle_ts)
                 VALUES ('reviewer', ?1, ?2, ?3, ?4, ?5, ?6)",
                params![key, slot, session, format!("pane-{slot}"), T0, idle],
            )
            .unwrap();
    }

    fn base() -> Db {
        let db = testdb();
        init_workspace(
            &db,
            KEY,
            "Lead",
            T0,
            &WorkspaceFields {
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        for name in ["Ann", "Bob"] {
            add_worker(
                &db,
                KEY,
                NewSession {
                    name,
                    ..NewSession::default()
                },
                T0,
            )
            .unwrap();
        }
        add_reviewer(&db, "Sam", T0 - 50.0, "1");
        add_reviewer(&db, "Rex", T0 - 90.0, "2");
        db
    }

    fn add_row(db: &Db, pr: i64, author: &str, pinned: Option<&str>) {
        add_row_in(db, KEY, pr, author, pinned);
    }

    fn add_row_in(db: &Db, key: &str, pr: i64, author: &str, pinned: Option<&str>) {
        let slug = format!("s{pr}");
        let head = format!("h{pr}");
        add_ticket(
            db,
            key,
            &NewTicket {
                slug: &slug,
                title: &slug,
                body: "",
                session: Some(author),
                repo: None,
                worktree: None,
                branch: None,
                opened_by: None,
            },
            T0,
        )
        .unwrap();
        ready_slot(
            db,
            key,
            &ReadySlot {
                repo: REPO,
                base: "main",
                pr,
                slug: &slug,
                session: author,
                head: &head,
            },
            T0,
        );
        request_merge(
            db,
            key,
            MergeAsk {
                slug: &slug,
                repo: REPO,
                pr,
                sha: &head,
                author: Some(author),
                pinned,
                delta_from: None,
            },
            &Ask {
                subject: format!("[{slug}] review"),
                body: format!("review {pr}"),
            },
            T0 + f64::from(i32::try_from(pr).unwrap()),
        )
        .unwrap();
    }

    fn assigned_labels(db: &Db, now: f64) -> Vec<String> {
        assign(db, KEY, now)
            .unwrap()
            .into_iter()
            .map(|a| format!("{} → {}", a.request.pr.unwrap(), a.reviewer))
            .collect()
    }

    #[test]
    fn hands_a_merge_review_to_longest_idle_and_skips_builders_and_authors() {
        let db = base();
        add_row(&db, 1, "Ann", None);
        assert_eq!(assigned_labels(&db, T0 + 10.0), vec!["1 → Rex"]);
        assert_eq!(
            slot_of_pr(&db, KEY, REPO, 1)
                .unwrap()
                .unwrap()
                .reviewer
                .as_deref(),
            Some("Rex")
        );
        assert_eq!(held_by(&db, KEY, "Rex").unwrap().unwrap().pr, Some(1));

        let db2 = base();
        db2.conn()
            .execute(
                "DELETE FROM sessions WHERE workspace=?1 AND profile='reviewer'",
                [KEY],
            )
            .unwrap();
        add_row(&db2, 1, "Ann", None);
        assert_eq!(assigned_labels(&db2, T0 + 10.0), Vec::<String>::new());
        // A name is one session: the author's own row is the longest-idle reviewer's.
        db2.conn()
            .execute(
                "UPDATE sessions SET profile='reviewer', instance='1', idle_ts=?2 WHERE workspace=?1 AND name='Ann'",
                params![KEY, T0 - 99.0],
            )
            .unwrap();
        add_reviewer(&db2, "Rex", T0 - 90.0, "2");
        assert_eq!(assigned_labels(&db2, T0 + 10.0), vec!["1 → Rex"]);
    }

    #[tokio::test]
    async fn busy_pool_waits_verdict_frees_pinned_goes_to_its_busy_reviewer_and_failed_notice_takes_back()
     {
        let db = base();
        add_row(&db, 1, "Ann", None);
        add_row(&db, 2, "Ann", None);
        add_row(&db, 3, "Ann", None);
        assert_eq!(assigned_labels(&db, T0 + 10.0), vec!["1 → Rex", "2 → Sam"]);
        let waiting: Vec<i64> = open_requests(&db, KEY)
            .unwrap()
            .into_iter()
            .filter(|r| r.state == RequestState::Waiting)
            .filter_map(|r| r.pr)
            .collect();
        assert_eq!(waiting, vec![3]);

        record_verdict(
            &db,
            KEY,
            &NewVerdict {
                severe: false,
                repo: REPO,
                pr: 2,
                sha: "h2",
                reviewer: "Sam",
                verdict: Verdict::Approved,
                note: "ok",
            },
            T0 + 30.0,
        )
        .unwrap();
        let notify = RecordingNotify::default();
        let sent = dispatch_reviews(&Mutex::new(db), KEY, &notify, T0 + 40.0)
            .await
            .unwrap();
        assert_eq!(sent, vec![format!("{STORED}#3 h3 → Sam")]);
        assert_eq!(
            *notify.sent.lock().unwrap(),
            [(
                "Sam".to_owned(),
                "[s3] review\nfrom overlord\n\nreview 3".to_owned()
            )]
        );

        // A request pinned to a busy reviewer goes to it at once, behind what it holds, and takes nobody else's turn.
        let db2 = base();
        add_row(&db2, 1, "Ann", None);
        assert_eq!(assigned_labels(&db2, T0 + 10.0), vec!["1 → Rex"]);
        add_row(&db2, 2, "Ann", Some("Rex"));
        add_row(&db2, 3, "Ann", None);
        assert_eq!(assigned_labels(&db2, T0 + 20.0), vec!["2 → Rex", "3 → Sam"]);

        // Take back goes to head.
        let db3 = base();
        db3.conn()
            .execute("DELETE FROM sessions WHERE name='Sam'", [])
            .unwrap();
        add_row(&db3, 1, "Ann", None);
        add_row(&db3, 2, "Ann", None);
        assert_eq!(assigned_labels(&db3, T0 + 10.0), vec!["1 → Rex"]);
        assert_eq!(
            take_back_from(&db3, KEY, "Rex", T0 + 20.0, "Rex's pane is gone").unwrap(),
            vec![format!("{STORED}#1 h1")]
        );
        assert_eq!(
            slot_of_pr(&db3, KEY, REPO, 1).unwrap().unwrap().reviewer,
            None
        );
        add_reviewer(&db3, "Zed", T0 + 30.0, "1");
        db3.conn()
            .execute("DELETE FROM sessions WHERE name='Rex'", [])
            .unwrap();
        assert_eq!(assigned_labels(&db3, T0 + 40.0), vec!["1 → Zed"]);

        // Send failure takes request back to head.
        let db4 = base();
        add_row(&db4, 1, "Ann", None);
        let db4 = Mutex::new(db4);
        let refusing = RecordingNotify::default();
        *refusing.refuse.lock().unwrap() = Some("rpc Rex is not running".to_owned());
        let sent_fail = dispatch_reviews(&db4, KEY, &refusing, T0 + 10.0)
            .await
            .unwrap();
        assert_eq!(sent_fail, Vec::<String>::new());
        let open = open_requests(&db4.lock().unwrap(), KEY).unwrap();
        assert_eq!(open[0].state, RequestState::Waiting);
        assert!(open[0].note.contains("rpc Rex is not running"));
    }

    #[test]
    fn a_review_for_a_head_whose_checks_are_red_waits_until_they_are_green() {
        use crate::merge::ci::{record_ci, rollup_of};

        let db = base();
        add_row(&db, 1, "Ann", None);
        add_row(&db, 2, "Bob", None);
        let red = rollup_of(&["linux-rust"], &[]);
        let slot_of = |pr: i64| {
            crate::merge::slots::slot_of_pr(&db, KEY, REPO, pr)
                .unwrap()
                .unwrap()
                .slot_no
        };
        crate::store::task_links::link_slot(&db, KEY, slot_of(1));
        record_ci(&db, KEY, slot_of(1), "h1", &red, T0).unwrap();
        // Two idle reviewers, two requests: the red head's is held back, the other is handed out.
        let handed = assign(&db, KEY, T0 + 10.0).unwrap();
        assert_eq!(handed.len(), 1);
        assert_eq!(handed[0].request.pr, Some(2));
        let waiting: Vec<_> = open_requests(&db, KEY)
            .unwrap()
            .into_iter()
            .filter(|r| r.state == RequestState::Waiting)
            .map(|r| r.pr)
            .collect();
        assert_eq!(waiting, [Some(1)]);

        // Its checks go green: the request goes out on the next round, to the reviewer left idle.
        let passed = overlord_core::github::RollupItem {
            name: Some("linux-rust".to_owned()),
            status: Some("COMPLETED".to_owned()),
            conclusion: Some("SUCCESS".to_owned()),
            ..overlord_core::github::RollupItem::default()
        };
        record_ci(&db, KEY, slot_of(1), "h1", &[passed], T0 + 20.0).unwrap();
        let handed = assign(&db, KEY, T0 + 30.0).unwrap();
        assert_eq!(handed.len(), 1);
        assert_eq!(handed[0].request.pr, Some(1));
    }

    #[test]
    fn idle_reviewers_and_reviews_held_by_their_checks_show_what_each_review_waits_on() {
        use crate::merge::ci::{record_ci, rollup_of};

        // The pool at 2026-12-18 13:23Z: every reviewer idle, every waiting review on a head whose checks run or
        // failed, one of them pinned to an idle reviewer. Nothing goes out, and the pool says why.
        let db = base();
        add_row(&db, 1, "Ann", None);
        add_row(&db, 2, "Bob", Some("Sam"));
        add_row(&db, 3, "Ann", None);
        for (pr, red, running) in [
            (1, &[][..], &["rust"][..]),
            (2, &[][..], &["rust", "web"][..]),
            (3, &["web"][..], &["rust"][..]),
        ] {
            let slot = crate::merge::slots::slot_of_pr(&db, KEY, REPO, pr)
                .unwrap()
                .unwrap()
                .slot_no;
            crate::store::task_links::link_slot(&db, KEY, slot);
            record_ci(
                &db,
                KEY,
                slot,
                &format!("h{pr}"),
                &rollup_of(red, running),
                T0,
            )
            .unwrap();
        }
        assert_eq!(assigned_labels(&db, T0 + 600.0), Vec::<String>::new());

        let view = crate::reviewer::show::pool_view(&db, KEY, T0 + 600.0).unwrap();
        assert!(view.reviewers.iter().all(|r| r.state == "idle"));
        let waits: Vec<(&str, &str, Option<i64>, i64)> = view
            .waiting
            .iter()
            .map(|w| {
                (
                    w.what.as_str(),
                    w.waits_on,
                    w.reviewer_minutes,
                    w.waited_minutes,
                )
            })
            .collect();
        assert_eq!(
            waits,
            [
                (format!("{STORED}#1 h1").as_str(), "checks-running", None, 9),
                (format!("{STORED}#2 h2").as_str(), "checks-running", None, 9),
                (format!("{STORED}#3 h3").as_str(), "checks-red", None, 9),
            ]
        );
    }

    #[test]
    fn a_review_for_a_red_head_marked_ready_over_its_checks_is_dispatched() {
        use crate::merge::ci::{record_ci, rollup_of};

        let db = base();
        add_row(&db, 1, "Ann", None);
        let slot = crate::merge::slots::slot_of_pr(&db, KEY, REPO, 1)
            .unwrap()
            .unwrap()
            .slot_no;
        crate::store::task_links::link_slot(&db, KEY, slot);
        record_ci(&db, KEY, slot, "h1", &rollup_of(&["linux-rust"], &[]), T0).unwrap();
        db.conn()
            .execute(
                "UPDATE merge_slot SET ci_override_head='h1', ci_override_checks='[\"linux-rust\"]' WHERE workspace=?1 AND slot_no=?2",
                params![KEY, slot],
            )
            .unwrap();
        let handed = assign(&db, KEY, T0 + 10.0).unwrap();
        assert_eq!(handed.len(), 1);
        assert_eq!(handed[0].request.pr, Some(1));
    }

    fn owner(db: &Db) -> Option<String> {
        pin_for(db, KEY, REPO, 1, None).unwrap()
    }

    #[test]
    fn a_live_reviewer_owns_its_pr_until_it_verdicts() {
        let db = base();
        add_row(&db, 1, "Ann", None);
        assert_eq!(assigned_labels(&db, T0 + 10.0), vec!["1 → Rex"]);
        // The next head waits for Rex, though Sam would be the idler once Rex is freed.
        assert_eq!(owner(&db).as_deref(), Some("Rex"));
        record_verdict(
            &db,
            KEY,
            &NewVerdict {
                severe: false,
                repo: REPO,
                pr: 1,
                sha: "h1",
                reviewer: "Rex",
                verdict: Verdict::Changes,
                note: "fix it",
            },
            T0 + 20.0,
        )
        .unwrap();
        assert_eq!(owner(&db), None, "a verdict ends the ownership");
    }

    #[test]
    fn a_dead_reviewer_owns_nothing_and_its_pin_holds_no_request() {
        let db = base();
        add_row(&db, 1, "Ann", None);
        assert_eq!(assigned_labels(&db, T0 + 10.0), vec!["1 → Rex"]);
        db.conn()
            .execute("UPDATE sessions SET pane=NULL WHERE name='Rex'", [])
            .unwrap();
        assert_eq!(owner(&db), None);

        let db2 = base();
        add_row(&db2, 1, "Ann", Some("Rex"));
        db2.conn()
            .execute("UPDATE sessions SET pane=NULL WHERE name='Rex'", [])
            .unwrap();
        assert_eq!(assigned_labels(&db2, T0 + 10.0), vec!["1 → Sam"]);
    }

    /// A workspace recorded after [`KEY`] (its key sorts before it), with an author, a reviewer and PR 7 waiting.
    const LATER: &str = "/test/a-later";

    fn later_workspace(db: &Db) {
        init_workspace(
            db,
            LATER,
            "Lead2",
            T0 + 5.0,
            &WorkspaceFields {
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        add_worker(
            db,
            LATER,
            NewSession {
                name: "Cy",
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
        add_reviewer_in(db, LATER, "Zed", T0 - 10.0, "1");
        add_row_in(db, LATER, 7, "Cy", None);
    }

    #[tokio::test]
    async fn dispatch_all_hands_out_every_workspaces_reviews_in_creation_order() {
        let db = base();
        add_row(&db, 1, "Ann", None);
        later_workspace(&db);
        let notify = RecordingNotify::default();
        let sent = dispatch_all(&Mutex::new(db), &notify, T0 + 10.0).await;
        assert_eq!(
            sent,
            [
                format!("{KEY}: {STORED}#1 h1 → Rex"),
                format!("{LATER}: {STORED}#7 h7 → Zed"),
            ]
        );
        assert_eq!(notify.sent.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn dispatch_all_carries_on_past_a_workspace_whose_dispatch_fails() {
        let db = base();
        add_row(&db, 1, "Ann", None);
        // A request row that no longer reads: the first workspace's dispatch fails on it.
        db.conn()
            .execute(
                "INSERT INTO review_requests (workspace, kind, slug, seq, subject, body, created_ts)
                 VALUES (?1, 'merge', 'bad', 'not a number', 's', 'b', ?2)",
                params![KEY, T0],
            )
            .unwrap();
        later_workspace(&db);
        let sent = dispatch_all(&Mutex::new(db), &RecordingNotify::default(), T0 + 10.0).await;
        assert_eq!(sent, [format!("{LATER}: {STORED}#7 h7 → Zed")]);
    }

    #[tokio::test]
    async fn dispatch_all_with_no_workspace_sends_nothing() {
        let refusing = RecordingNotify::default();
        *refusing.refuse.lock().unwrap() = Some("refused".to_owned());
        let sent = dispatch_all(&Mutex::new(testdb()), &refusing, T0).await;
        assert_eq!(sent, Vec::<String>::new());
    }

    #[test]
    fn a_pin_on_a_session_that_is_no_live_reviewer_holds_nothing_and_an_idle_reviewer_takes_it() {
        let db = base();
        add_row(&db, 1, "Ann", Some("Bob"));
        assert_eq!(assigned_labels(&db, T0 + 10.0), vec!["1 → Rex"]);
    }

    #[test]
    fn a_new_head_closes_the_older_request_and_its_reviewer_gets_the_new_one() {
        let db = base();
        add_row(&db, 1, "Ann", None);
        assert_eq!(assigned_labels(&db, T0 + 10.0), vec!["1 → Rex"]);
        let pin = pin_for(&db, KEY, REPO, 1, None).unwrap();
        assert_eq!(pin.as_deref(), Some("Rex"));
        let newer = request_merge(
            &db,
            KEY,
            MergeAsk {
                slug: "s1",
                repo: REPO,
                pr: 1,
                sha: "h1b",
                author: Some("Ann"),
                pinned: pin.as_deref(),
                delta_from: None,
            },
            &Ask {
                subject: "[s1] review".to_owned(),
                body: "review 1 again".to_owned(),
            },
            T0 + 20.0,
        )
        .unwrap();
        let old: (String, String) = db
            .conn()
            .query_row(
                "SELECT state, note FROM review_requests WHERE sha='h1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            old,
            (
                "closed".to_owned(),
                format!("superseded by request {}", newer.id)
            )
        );
        assert!(
            newer.body.contains(&format!("({STORED}#1 h1)")),
            "{}",
            newer.body
        );
        assert_eq!(assigned_labels(&db, T0 + 30.0), vec!["1 → Rex"]);
        let held: Vec<String> = held_requests(&db, KEY, "Rex")
            .unwrap()
            .into_iter()
            .filter_map(|r| r.sha)
            .collect();
        assert_eq!(held, ["h1b"]);
    }

    fn main_notices(notify: &RecordingNotify) -> Vec<String> {
        notify
            .sent
            .lock()
            .unwrap()
            .iter()
            .filter(|(to, _)| to == "Lead")
            .map(|(_, text)| text.lines().next().unwrap_or("").to_owned())
            .collect()
    }

    #[tokio::test]
    async fn a_request_waiting_past_the_queue_minutes_is_told_to_the_main_session_once() {
        let db = base();
        add_row(&db, 1, "Ann", None);
        add_row(&db, 2, "Ann", None);
        add_row(&db, 3, "Ann", None);
        let id = open_requests(&db, KEY)
            .unwrap()
            .into_iter()
            .find(|r| r.pr == Some(3))
            .unwrap()
            .id;
        let db = Mutex::new(db);
        let notify = RecordingNotify::default();
        dispatch_reviews(&db, KEY, &notify, T0 + 10.0)
            .await
            .unwrap();
        let asked_at = T0 + 3.0;
        let at_four = dispatch_reviews(&db, KEY, &notify, asked_at + 240.0)
            .await
            .unwrap();
        assert_eq!(at_four, Vec::<String>::new());
        assert_eq!(main_notices(&notify), Vec::<String>::new());

        let at_five = dispatch_reviews(&db, KEY, &notify, asked_at + 300.0)
            .await
            .unwrap();
        assert_eq!(at_five, [format!("{STORED}#3 h3: waited 5 min")]);
        assert_eq!(
            main_notices(&notify),
            [format!(
                "[review-queue] #3 review {id} has waited 5 min: no idle reviewer"
            )]
        );
        dispatch_reviews(&db, KEY, &notify, asked_at + 900.0)
            .await
            .unwrap();
        assert_eq!(main_notices(&notify).len(), 1, "told once");
    }

    #[tokio::test]
    async fn a_refused_escalation_is_retried_and_the_queue_minutes_come_from_the_setting() {
        let db = base();
        add_row(&db, 1, "Ann", None);
        add_row(&db, 2, "Ann", None);
        add_row(&db, 3, "Ann", None);
        store_value(&db, KEY, QUEUE_SETTING, "2", T0).unwrap();
        let db = Mutex::new(db);
        let quiet = RecordingNotify::default();
        dispatch_reviews(&db, KEY, &quiet, T0 + 10.0).await.unwrap();
        let refusing = RecordingNotify::default();
        *refusing.refuse.lock().unwrap() = Some("Lead is restarting".to_owned());
        let refused = dispatch_reviews(&db, KEY, &refusing, T0 + 3.0 + 120.0)
            .await
            .unwrap();
        assert_eq!(refused, Vec::<String>::new());
        let notify = RecordingNotify::default();
        let told = dispatch_reviews(&db, KEY, &notify, T0 + 3.0 + 180.0)
            .await
            .unwrap();
        assert_eq!(told, [format!("{STORED}#3 h3: waited 3 min")]);
        assert_eq!(main_notices(&notify).len(), 1);
    }

    #[test]
    fn a_pin_on_the_requests_author_is_ignored_and_another_reviewer_takes_it() {
        let db = base();
        add_row(&db, 1, "Ann", None);
        db.conn()
            .execute(
                "UPDATE review_requests SET author='Rex', pinned='Rex' WHERE pr=1",
                [],
            )
            .unwrap();
        assert_eq!(assigned_labels(&db, T0 + 10.0), vec!["1 → Sam"]);
    }

    #[test]
    fn a_reviewer_holding_two_reviews_shows_both_and_loses_both_when_taken_back() {
        let db = base();
        add_row(&db, 1, "Ann", None);
        assert_eq!(assigned_labels(&db, T0 + 10.0), vec!["1 → Rex"]);
        add_row(&db, 2, "Ann", Some("Rex"));
        assert_eq!(assigned_labels(&db, T0 + 20.0), vec!["2 → Rex"]);
        let view = crate::reviewer::show::pool_view(&db, KEY, T0 + 30.0).unwrap();
        let rex = view.reviewers.iter().find(|r| r.session == "Rex").unwrap();
        assert_eq!(
            rex.reviewing.as_deref(),
            Some(format!("{STORED}#1 h1, {STORED}#2 h2").as_str())
        );
        let back = take_back_from(&db, KEY, "Rex", T0 + 40.0, "pane gone").unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(held_requests(&db, KEY, "Rex").unwrap(), Vec::new());
    }

    #[tokio::test]
    async fn a_request_taken_back_waits_again_from_its_requeue_and_is_told_once_more() {
        let db = base();
        db.conn()
            .execute("DELETE FROM sessions WHERE name='Sam'", [])
            .unwrap();
        add_row(&db, 1, "Ann", None);
        add_row(&db, 2, "Ann", None);
        let db = Mutex::new(db);
        let notify = RecordingNotify::default();
        dispatch_reviews(&db, KEY, &notify, T0 + 10.0)
            .await
            .unwrap();
        let told = dispatch_reviews(&db, KEY, &notify, T0 + 2.0 + 300.0)
            .await
            .unwrap();
        assert_eq!(told, [format!("{STORED}#2 h2: waited 5 min")]);
        let requeued = T0 + 3600.0;
        {
            let db = db.lock().unwrap();
            take_back_from(&db, KEY, "Rex", requeued, "pane gone").unwrap();
            db.conn()
                .execute("DELETE FROM sessions WHERE name='Rex'", [])
                .unwrap();
        }
        let at_four = dispatch_reviews(&db, KEY, &notify, requeued + 299.0)
            .await
            .unwrap();
        assert_eq!(at_four, Vec::<String>::new());
        let at_five = dispatch_reviews(&db, KEY, &notify, requeued + 300.0)
            .await
            .unwrap();
        assert_eq!(at_five, [format!("{STORED}#1 h1: waited 5 min")]);
    }
}
