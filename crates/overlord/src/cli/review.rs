//! `overlord review verdict`, a reviewer's verdict on one head of a pull request, which a merge slot's call needs.
//! A verdict on a requested ticket's head is told to the orchestrator. `overlord review condition` is the verdict on a
//! proposed custom condition: it accepts or rejects the stored probe, and the idleness engine reacts to its state.

use overlord_core::Error;
use overlord_core::json::{js_trim, repr};
use overlord_db::Db;

use super::{Ctx, Handler, Keyed, Output, Registry};
use crate::caller::{Gate, require_main, require_session};
use crate::merge::slots::{
    NewVerdict, Review, Slot, SlotState, Verdict, record_verdict, reviewed_slot_of_pr, slot_of_pr,
    tell_orchestrator, tell_worker,
};
use crate::notice::RpcNotify;
use crate::reviewer::requests::{
    RequestKind, describe_request, fall_back_to_full, held_requests, open_merge_request, settle,
};
use crate::store::blockers::{ProbeState, probe, review_probe};
use crate::store::sessions::main_name;
use crate::store::tickets::{ticket_held_by, ticket_pr_of, ticket_slug_of};

fn is_full_sha(sha: &str) -> bool {
    crate::sha::is_sha40(sha)
}

fn reviewer_for(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    id: Option<&str>,
) -> Result<(Option<String>, Option<String>), Error> {
    if let Some(t) = reviewed_slot_of_pr(db, key, repo, pr)? {
        return Ok((t.reviewer, Some(t.slug)));
    }
    if let Some(id) = id {
        let slug = ticket_slug_of(db, key, id)?;
        let mine = ticket_pr_of(db, key, &slug)?;
        if crate::store::task_links::owner(db, key, repo, pr)?.is_some_and(|owner| owner == slug) {
            return Ok((None, Some(slug)));
        }
        match mine {
            Some((mine_repo, mine_pr)) if mine_repo.eq_ignore_ascii_case(repo) && mine_pr == pr => {
                // Light model has no coordinator column, so an unqueued PR has no pre-assigned reviewer.
                return Ok((None, Some(slug)));
            }
            Some((mine_repo, mine_pr)) => {
                return Err(Error::refused(format!(
                    "ticket {id} closes {mine_repo}#{mine_pr}, not {repo}#{pr}"
                )));
            }
            None => {
                return Err(Error::refused(format!(
                    "ticket {id} closes no pull request overlordd has read, not {repo}#{pr}"
                )));
            }
        }
    }
    Ok((None, None))
}

/// The flags of `review verdict` that say what it does, as given.
#[derive(Debug, Clone, Copy)]
struct VerdictFlags<'a> {
    approve: bool,
    changes: bool,
    severe: bool,
    sha: &'a str,
    note: &'a str,
    /// `--full-review`, trimmed.
    full_review: Option<&'a str>,
}

/// What `review verdict` was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Choice {
    /// Turn the delta review of the head into a full one, for this reason.
    FullReview { why: String },
    /// Record this verdict on the head; `severe` only with `changes`.
    Record { verdict: Verdict, severe: bool },
}

impl VerdictFlags<'_> {
    /// The one thing these flags ask for, refused naming the first combination that asks for none: `--full-review`
    /// with a verdict flag or without a reason, neither or both of `--approve` and `--changes`, `--severe` without
    /// `--changes`, a head that is no full sha, `--changes` without a note.
    fn choice(&self) -> Result<Choice, Error> {
        if let Some(why) = self.full_review {
            if self.approve || self.changes || self.severe {
                return Err(Error::refused(
                    "--full-review goes alone: it turns the delta review into a full one; record the verdict after it",
                ));
            }
            if why.is_empty() {
                return Err(Error::refused(
                    "--full-review names why the change goes beyond the approved intent",
                ));
            }
            return Ok(Choice::FullReview {
                why: why.to_owned(),
            });
        }
        if self.approve == self.changes {
            return Err(Error::refused("one of --approve or --changes"));
        }
        if self.severe && !self.changes {
            return Err(Error::refused(
                "--severe goes with --changes: it marks findings a revert must undo",
            ));
        }
        if !is_full_sha(self.sha) {
            return Err(Error::refused(format!(
                "--sha takes the full 40-hex head, not {}",
                repr(self.sha)
            )));
        }
        if self.changes && js_trim(self.note).is_empty() {
            return Err(Error::refused(
                "--changes needs --note: the findings the session will fix",
            ));
        }
        Ok(Choice::Record {
            verdict: if self.approve {
                Verdict::Approved
            } else {
                Verdict::Changes
            },
            severe: self.severe,
        })
    }
}

async fn verdict(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let repo = ctx.required("repo")?.to_owned();
    let pr = ctx.required_int("pr")?;
    let sha = ctx.required("sha")?.to_owned();
    let note = ctx.args.str("note").unwrap_or("").to_owned();
    let id = ctx.args.str("id").map(str::to_owned);
    let full_review = ctx.args.str("full-review").map(js_trim);
    let flags = VerdictFlags {
        approve: ctx.args.flag("approve"),
        changes: ctx.args.flag("changes"),
        severe: ctx.args.flag("severe"),
        sha: &sha,
        note: &note,
        full_review,
    };
    let (verdict, severe) = match flags.choice()? {
        Choice::FullReview { why } => return fall_back(&k, &repo, pr, &sha, &why, ctx.now),
        Choice::Record { verdict, severe } => (verdict, severe),
    };

    let (caller, main_session, slug) = verdict_author(&k, &repo, pr, &sha, id.as_deref())?;
    let (out, ticket) = {
        let db = k.db();
        if let Some(slug) = slug.as_deref()
            && caller != main_session
            && ticket_held_by(&db, &k.key, slug, &caller)?
        {
            return Err(Error::refused(format!(
                "{caller} holds {slug}: a session never reviews its own pull request"
            )));
        }
        let out = record_verdict(
            &db,
            &k.key,
            &NewVerdict {
                repo: &repo,
                pr,
                sha: &sha,
                reviewer: &caller,
                verdict,
                note: &note,
                severe,
            },
            ctx.now,
        )?;
        let ticket = slot_of_pr(&db, &k.key, &repo, pr)?.filter(|t| {
            matches!(t.state, SlotState::Preparing | SlotState::Ready) && t.head_sha == sha
        });
        (out, ticket)
    };
    if let Some(t) = ticket {
        tell_verdict(&k, &notify, &t, &caller, &sha, &out).await;
    }
    // Best effort: overlordd's tick dispatches anyway.
    if let Err(e) =
        crate::reviewer::dispatch::dispatch_reviews(&k.db, &k.key, &notify, ctx.now).await
    {
        tracing::info!("review verdict: dispatch: {}", e.message());
    }
    serde_json::to_value(out)
        .map(Output::Json)
        .map_err(Error::internal)
}

/// Who records this verdict: the calling session when it is this PR's reviewer or the main session, proven as such.
/// Returns the caller, the main session's name and the reviewed ticket's slug, if any.
fn verdict_author(
    k: &Keyed,
    repo: &str,
    pr: i64,
    sha: &str,
    id: Option<&str>,
) -> Result<(String, String, Option<String>), Error> {
    let (main_session, reviewer, slug, request) = {
        let db = k.db();
        let main = main_name(&db, &k.key)?;
        let (reviewer, slug) = reviewer_for(&db, &k.key, repo, pr, id)?;
        let request = open_merge_request(&db, &k.key, repo, pr, sha)?;
        (main, reviewer, slug, request)
    };
    let who = match &reviewer {
        None => format!("only {main_session} records it while no reviewer is assigned"),
        Some(r) => format!("only {r}, this PR's reviewer, or {main_session} records it"),
    };
    if k.caller.claimed_session().is_none() {
        return Err(Error::refused(format!("no session identity here: {who}")));
    }
    let gate = Gate {
        does: "records a verdict",
        instead: "only this PR's reviewer or the main session records it",
    };
    let mut caller = require_session(&k.db, &k.key, &gate, &k.caller)?;
    if caller == main_session {
        caller = require_main(&k.db, &k.key, &gate, &k.caller)?;
    }
    if Some(caller.as_str()) != reviewer.as_deref() && caller != main_session {
        // The review was taken back from it (stuck, or relaunched mid-review) and requeued: one verdict per head, the
        // holder's, so this late one is dropped.
        if let Some(r) = request.filter(|r| r.passed_over.contains(&caller)) {
            let now = match &r.reviewer {
                Some(next) => format!("{next} holds it now"),
                None => "it waits for another reviewer".to_owned(),
            };
            return Err(Error::refused(format!(
                "your review of {} was taken back from you and {now}: your verdict is dropped; end your turn",
                describe_request(&r)
            )));
        }
        return Err(Error::refused(format!("{who} (you are {caller})")));
    }
    Ok((caller, main_session, slug))
}

/// A verdict on the head a ticket waits with is the orchestrator's cue; changes are its session's work too. Best
/// effort: the verdict is recorded, and `merge status` shows it.
async fn tell_verdict(
    k: &Keyed,
    notify: &RpcNotify,
    t: &Slot,
    caller: &str,
    sha: &str,
    out: &Review,
) {
    let body = format!(
        "{caller}'s verdict on `{}` {}: **{}**.\n\n{}",
        t.name(),
        crate::sha::short(sha),
        out.verdict.as_str(),
        out.note
    );
    if let Err(e) = tell_orchestrator(&k.db, notify, t, Some(caller), &body).await {
        tracing::info!("review verdict: orchestrator: {}", e.message());
    }
    if out.verdict == Verdict::Changes {
        let fix = format!(
            "{body}\n\nFix them, get your gate green, push and `merge_update` the slot with its new `head`: \
             overlord marks it ready once the new head is approved and every check on it is green."
        );
        if let Err(e) = tell_worker(&k.db, notify, t, Some(caller), &fix).await {
            tracing::info!("review verdict: session: {}", e.message());
        }
    }
}

/// `--full-review`: the delta review of `sha` its caller holds becomes a full review; the reply says what to review now.
fn fall_back(
    k: &Keyed,
    repo: &str,
    pr: i64,
    sha: &str,
    why: &str,
    now: f64,
) -> Result<Output, Error> {
    let gate = Gate {
        does: "turns a delta review into a full one",
        instead: "only the reviewer holding the review does",
    };
    let caller = require_session(&k.db, &k.key, &gate, &k.caller)?;
    let db = k.db();
    let request = fall_back_to_full(&db, &k.key, (repo, pr, sha), &caller, why, now)?;
    Ok(Output::Json(serde_json::json!({
        "request": request.id,
        "full_review": why,
        "next": format!(
            "Review the whole diff of {repo}#{pr} {} against its base, then call `review_verdict` with `repo` `{repo}`, \
             `pr` {pr}, `sha` `{sha}`, and `approve: true` with `note` what you checked, or `changes: true` with \
             `note` the findings. It is recorded as a full review.",
            crate::sha::short(sha)
        ),
    })))
}

/// `review condition`: accept or reject the pending custom condition `name`. The caller is the pool reviewer holding its
/// review, or the main session; the probe's new state closes the review and frees the reviewer.
async fn condition(mut ctx: Ctx) -> Result<Output, Error> {
    let k = Keyed::of(&mut ctx)?;
    let notify = RpcNotify::new(ctx.rpc()?);
    let name = ctx.required("name")?.to_owned();
    let accept = ctx.args.flag("accept");
    let reject = ctx.args.flag("reject");
    let reasons = ctx.args.str("reasons").unwrap_or("").to_owned();
    let main_session = main_name(&k.db(), &k.key)?;
    if k.caller.claimed_session().is_none() {
        return Err(Error::refused(format!(
            "no session identity here: only the reviewer holding the review, or {main_session}, records it"
        )));
    }
    let gate = Gate {
        does: "records a verdict on a condition",
        instead: "only the reviewer holding its review or the main session records it",
    };
    let mut caller = require_session(&k.db, &k.key, &gate, &k.caller)?;
    if caller == main_session {
        caller = require_main(&k.db, &k.key, &gate, &k.caller)?;
    }
    let out = record_condition(
        &k.db(),
        &k.key,
        &ConditionVerdict {
            caller: &caller,
            main_session: &main_session,
            name: &name,
            accept,
            reject,
            reasons: &reasons,
        },
        ctx.now,
    )?;
    // Best effort: overlordd's tick dispatches anyway.
    if let Err(e) =
        crate::reviewer::dispatch::dispatch_reviews(&k.db, &k.key, &notify, ctx.now).await
    {
        tracing::info!("review condition: dispatch: {}", e.message());
    }
    Ok(Output::Json(out))
}

/// What `review condition` was asked, with who asks.
struct ConditionVerdict<'a> {
    caller: &'a str,
    main_session: &'a str,
    name: &'a str,
    accept: bool,
    reject: bool,
    reasons: &'a str,
}

/// Record the verdict on a pending custom condition and settle its review request. Refused unless exactly one of
/// accept and reject is given, reasons come with a reject, the caller holds the review (or is the main session), and the
/// condition exists and is still pending.
fn record_condition(
    db: &Db,
    key: &str,
    v: &ConditionVerdict<'_>,
    now: f64,
) -> Result<serde_json::Value, Error> {
    if v.accept == v.reject {
        return Err(Error::refused("one of --accept or --reject"));
    }
    let reasons = js_trim(v.reasons);
    if v.reject && reasons.is_empty() {
        return Err(Error::refused(
            "--reject needs --reasons: say in plain words what to change, naming the line and the fix",
        ));
    }
    let Some(row) = probe(db, key, v.name)? else {
        return Err(Error::refused(format!(
            "no custom condition named {}",
            repr(v.name)
        )));
    };
    if row.state != ProbeState::Pending {
        let by = db
            .conn()
            .query_row(
                "SELECT reviewed_by FROM probes WHERE workspace=?1 AND name=?2",
                rusqlite::params![key, v.name],
                |r| r.get::<_, Option<String>>(0),
            )
            .ok()
            .flatten()
            .unwrap_or_else(|| "someone".to_owned());
        return Err(Error::refused(format!(
            "{} is already {} by {by}",
            v.name,
            row.state.as_str()
        )));
    }
    if v.caller != v.main_session {
        let holds = held_requests(db, key, v.caller)?
            .iter()
            .any(|r| r.kind == RequestKind::Condition && r.probe.as_deref() == Some(v.name));
        if !holds {
            return Err(Error::refused(format!(
                "{} does not hold the review of condition {}: only its reviewer, or {}, records the verdict",
                v.caller, v.name, v.main_session
            )));
        }
    }
    let by = v.caller;
    let recorded = db.atomically(|| -> Result<bool, Error> {
        review_probe(
            db,
            key,
            v.name,
            v.accept,
            v.reject.then_some(reasons),
            by,
            now,
        )
    })?;
    if !recorded {
        return Err(Error::refused(format!("{} is no longer pending", v.name)));
    }
    settle(db, key, now)?;
    let state = if v.accept { "accepted" } else { "rejected" };
    Ok(serde_json::json!({ "name": v.name, "state": state }))
}

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("review verdict", Handler::async_fn(verdict))?;
    registry.set("review condition", Handler::async_fn(condition))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use super::*;

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    fn flags(approve: bool, changes: bool, severe: bool, note: &str) -> VerdictFlags<'_> {
        VerdictFlags {
            approve,
            changes,
            severe,
            sha: SHA,
            note,
            full_review: None,
        }
    }

    fn refusal(f: VerdictFlags<'_>) -> String {
        f.choice().unwrap_err().message().to_owned()
    }

    #[test]
    fn the_flags_choose_one_verdict_or_a_full_review() {
        assert_eq!(
            flags(true, false, false, "").choice().unwrap(),
            Choice::Record {
                verdict: Verdict::Approved,
                severe: false
            }
        );
        assert_eq!(
            flags(false, true, true, "a finding").choice().unwrap(),
            Choice::Record {
                verdict: Verdict::Changes,
                severe: true
            }
        );
        // A full review asks for no full sha: it names the head the delta review was held for.
        let full = VerdictFlags {
            sha: "abc",
            full_review: Some("it rewrites the intent"),
            ..flags(false, false, false, "")
        };
        assert_eq!(
            full.choice().unwrap(),
            Choice::FullReview {
                why: "it rewrites the intent".to_owned()
            }
        );
    }

    #[test]
    fn each_combination_that_asks_for_nothing_is_refused_by_the_first_rule_it_breaks() {
        let alone = VerdictFlags {
            full_review: Some("why"),
            ..flags(true, false, false, "")
        };
        assert!(refusal(alone).starts_with("--full-review goes alone"));
        let silent = VerdictFlags {
            full_review: Some(""),
            ..flags(false, false, false, "")
        };
        assert!(refusal(silent).starts_with("--full-review names why"));
        assert_eq!(
            refusal(flags(true, true, false, "n")),
            "one of --approve or --changes"
        );
        assert_eq!(
            refusal(flags(false, false, false, "")),
            "one of --approve or --changes"
        );
        assert!(refusal(flags(true, false, true, "")).starts_with("--severe goes with --changes"));
        let short = VerdictFlags {
            sha: "abc1234",
            ..flags(true, false, false, "")
        };
        assert!(refusal(short).starts_with("--sha takes the full 40-hex head"));
        assert!(refusal(flags(false, true, false, "  ")).starts_with("--changes needs --note"));
    }

    mod condition {
        use super::super::{ConditionVerdict, record_condition};
        use crate::reviewer::requests::{
            RequestState, assign, held_by, idle_reviewers, open_requests, request_by_id,
            request_condition,
        };
        use crate::store::blockers::{NewProbe, ProbeRow, probe, put_probe};
        use crate::store::workspaces::{WorkspaceFields, init_workspace};
        use overlord_db::{Db, testdb};
        use rusqlite::params;

        const KEY: &str = "/test/review-condition";
        const T0: f64 = 1_800_000_000.0;

        fn reviewer(db: &Db, name: &str, slot: &str) {
            db.conn()
                .execute(
                    "INSERT INTO sessions (profile, workspace, instance, name, pane, created_ts, idle_ts)
                     VALUES ('reviewer', ?1, ?2, ?3, ?4, ?5, ?5)",
                    params![KEY, slot, name, format!("pane-{slot}"), T0 - 60.0],
                )
                .unwrap();
        }

        fn pool() -> Db {
            let db = testdb();
            init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
            reviewer(&db, "Rex", "1");
            db
        }

        fn proposed(db: &Db, name: &str) -> ProbeRow {
            put_probe(
                db,
                KEY,
                &NewProbe {
                    name,
                    title: "A file exists",
                    description: "Holds when the file exists",
                    script: "#!/bin/sh\novl_get tickets/x\n",
                    params: &["file".to_owned()],
                },
                "Ann",
                T0,
            )
            .unwrap();
            probe(db, KEY, name).unwrap().unwrap()
        }

        fn verdict<'a>(
            caller: &'a str,
            name: &'a str,
            accept: bool,
            reject: bool,
            reasons: &'a str,
        ) -> ConditionVerdict<'a> {
            ConditionVerdict {
                caller,
                main_session: "Lead",
                name,
                accept,
                reject,
                reasons,
            }
        }

        fn refusal(db: &Db, v: &ConditionVerdict<'_>) -> String {
            record_condition(db, KEY, v, T0 + 10.0)
                .unwrap_err()
                .message()
                .to_owned()
        }

        #[test]
        fn a_condition_request_is_idempotent_and_goes_to_an_idle_reviewer_that_is_not_its_proposer()
        {
            let db = pool();
            reviewer(&db, "Zed", "2");
            let p = proposed(&db, "file-exists");
            let a = request_condition(&db, KEY, &p, "Rex", T0).unwrap();
            let b = request_condition(&db, KEY, &p, "Rex", T0 + 5.0).unwrap();
            assert_eq!(a.id, b.id);
            assert_eq!(open_requests(&db, KEY).unwrap().len(), 1);
            assert_eq!(a.subject, "Condition file-exists: A file exists");
            for needle in [
                "```",
                "Read-only",
                "Idempotent",
                "Bounded",
                "No secrets",
                "Public API only",
                "review_condition",
                "COND_FILE",
                "Holds when the file exists",
            ] {
                assert!(a.body.contains(needle), "{needle} in {}", a.body);
            }
            let made = assign(&db, KEY, T0 + 1.0).unwrap();
            assert_eq!(made.len(), 1);
            assert_eq!(
                made[0].reviewer, "Zed",
                "the proposer Rex never reviews its own"
            );
            assert_eq!(held_by(&db, KEY, "Zed").unwrap().unwrap().id, a.id);
        }

        #[test]
        fn accepting_closes_the_request_and_frees_the_reviewer() {
            let db = pool();
            let p = proposed(&db, "file-exists");
            let r = request_condition(&db, KEY, &p, "Ann", T0).unwrap();
            assign(&db, KEY, T0 + 1.0).unwrap();
            assert_eq!(idle_reviewers(&db, KEY).unwrap().len(), 0);
            let out = record_condition(
                &db,
                KEY,
                &verdict("Rex", "file-exists", true, false, ""),
                T0 + 2.0,
            )
            .unwrap();
            assert_eq!(
                out,
                serde_json::json!({"name": "file-exists", "state": "accepted"})
            );
            let closed = request_by_id(&db, r.id).unwrap().unwrap();
            assert_eq!(closed.state, RequestState::Closed);
            assert_eq!(closed.note, "accepted by Rex");
            assert!(!closed.drop_due);
            assert_eq!(idle_reviewers(&db, KEY).unwrap().len(), 1);
        }

        #[test]
        fn rejecting_stores_its_reasons_and_closes_the_request() {
            let db = pool();
            let p = proposed(&db, "file-exists");
            let r = request_condition(&db, KEY, &p, "Ann", T0).unwrap();
            assign(&db, KEY, T0 + 1.0).unwrap();
            let out = record_condition(
                &db,
                KEY,
                &verdict(
                    "Rex",
                    "file-exists",
                    false,
                    true,
                    " line 2 writes /tmp/x: drop it ",
                ),
                T0 + 2.0,
            )
            .unwrap();
            assert_eq!(out["state"], "rejected");
            let stored = probe(&db, KEY, "file-exists").unwrap().unwrap();
            assert_eq!(
                stored.reasons.as_deref(),
                Some("line 2 writes /tmp/x: drop it")
            );
            assert_eq!(
                request_by_id(&db, r.id).unwrap().unwrap().note,
                "rejected by Rex"
            );
        }

        #[test]
        fn a_request_whose_condition_was_removed_closes_silently() {
            let db = pool();
            let p = proposed(&db, "file-exists");
            let r = request_condition(&db, KEY, &p, "Ann", T0).unwrap();
            assign(&db, KEY, T0 + 1.0).unwrap();
            db.conn()
                .execute("DELETE FROM probes WHERE workspace=?1", [KEY])
                .unwrap();
            crate::reviewer::requests::settle(&db, KEY, T0 + 2.0).unwrap();
            let closed = request_by_id(&db, r.id).unwrap().unwrap();
            assert_eq!(closed.note, "the condition was removed");
            assert!(!closed.drop_due);
        }

        #[test]
        fn the_verb_refuses_what_asks_for_nothing_or_for_what_cannot_be_recorded() {
            let db = pool();
            let p = proposed(&db, "file-exists");
            request_condition(&db, KEY, &p, "Ann", T0).unwrap();
            assign(&db, KEY, T0 + 1.0).unwrap();
            assert_eq!(
                refusal(&db, &verdict("Rex", "file-exists", true, true, "x")),
                "one of --accept or --reject"
            );
            assert_eq!(
                refusal(&db, &verdict("Rex", "file-exists", false, false, "")),
                "one of --accept or --reject"
            );
            assert!(
                refusal(&db, &verdict("Rex", "file-exists", false, true, "  "))
                    .starts_with("--reject needs --reasons")
            );
            assert!(
                refusal(&db, &verdict("Rex", "nope", true, false, ""))
                    .starts_with("no custom condition named")
            );
            // Nothing above recorded anything.
            assert_eq!(
                probe(&db, KEY, "file-exists")
                    .unwrap()
                    .unwrap()
                    .state
                    .as_str(),
                "pending"
            );
            record_condition(
                &db,
                KEY,
                &verdict("Rex", "file-exists", true, false, ""),
                T0 + 2.0,
            )
            .unwrap();
            assert_eq!(
                refusal(&db, &verdict("Rex", "file-exists", true, false, "")),
                "file-exists is already accepted by Rex"
            );
        }

        #[test]
        fn only_the_reviewer_holding_the_review_or_the_main_session_records_it() {
            let db = pool();
            reviewer(&db, "Zed", "2");
            let p = proposed(&db, "file-exists");
            request_condition(&db, KEY, &p, "Ann", T0).unwrap();
            let made = assign(&db, KEY, T0 + 1.0).unwrap();
            let other = if made[0].reviewer == "Rex" {
                "Zed"
            } else {
                "Rex"
            };
            assert!(
                refusal(&db, &verdict(other, "file-exists", true, false, ""))
                    .contains("does not hold the review")
            );
            assert!(
                refusal(&db, &verdict("Ann", "file-exists", true, false, ""))
                    .contains("does not hold the review")
            );
            let out = record_condition(
                &db,
                KEY,
                &verdict("Lead", "file-exists", true, false, ""),
                T0 + 2.0,
            )
            .unwrap();
            assert_eq!(out["state"], "accepted");
        }
    }
}
