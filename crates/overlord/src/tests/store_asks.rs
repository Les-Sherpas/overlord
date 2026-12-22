//! The asks table: which forms and questions are kept, how each reads once settled, the answer messages, and the
//! supervisor's sink.

use std::sync::Arc;

use crate::lenses::questions::{Question, QuestionKind, render_html};
use crate::rpc::backend::AskSink;
use crate::store::asks::{
    Ask, AskKind, AskLine, AskRecord, AskState, StoreAsks, ask_of, asks_by_request,
    asks_of_session, gone_asks, gone_ticket_asks, gone_tool_asks, keep_ask, latest_question,
    pending_ask_json, pending_asks, raise_question, reopen_ask, settle_ask, tool_answer_text,
    undelivered_ask, withdraw_ask, withdraw_question,
};
use crate::store::sessions::{NewSession, add_worker, session_file_of, set_session_file};
use crate::store::tickets::{self, NewTicket};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use overlord_core::FakeClock;
use overlord_db::{Db, testdb};
use overlord_node_proto::session::Ask as RaisedAsk;
use serde_json::json;

const KEY: &str = "/test/asks";
const T0: f64 = 1_800_000_000.0;

fn world() -> Db {
    let db = testdb();
    init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
    add_worker(
        &db,
        KEY,
        NewSession {
            name: "Ann",
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    db
}

fn form<'a>(session: &'a str, pid: i64, request: &'a str) -> Ask<'a> {
    Ask {
        session,
        pid,
        request,
        html: "<p>Which <b>name</b>?</p>",
    }
}

/// Gives `Ann` a ticket to hold, the way a dispatch does.
fn hold(db: &Db, session: &str, slug: &str) {
    tickets::add(
        db,
        KEY,
        &NewTicket {
            slug,
            title: "T",
            session: Some(session),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
}

#[test]
fn every_sessions_form_is_kept_a_workers_under_the_ticket_it_holds() {
    let db = world();
    hold(&db, "Ann", "fix-it");
    keep_ask(&db, &form("Lead", 7, "r1"), T0).unwrap();
    keep_ask(&db, &form("Ann", 8, "r2"), T0).unwrap();
    let main = pending_asks(&db, &["Lead".to_owned()]).unwrap();
    assert_eq!(main.len(), 1);
    assert_eq!(
        (
            main[0].kind,
            main[0].state,
            main[0].pid,
            main[0].request.as_str(),
            main[0].slug.as_deref()
        ),
        (AskKind::Form, AskState::Pending, 7, "r1", None)
    );
    let worker = pending_asks(&db, &["Ann".to_owned()]).unwrap();
    assert_eq!(
        (worker.len(), worker[0].slug.as_deref()),
        (1, Some("fix-it"))
    );
    // A session with no ticket, or no record at all, is kept too, under no ticket.
    keep_ask(&db, &form("Nobody", 9, "r3"), T0).unwrap();
    let nobody = pending_asks(&db, &["Nobody".to_owned()]).unwrap();
    assert_eq!((nobody.len(), nobody[0].slug.as_deref()), (1, None));
}

#[test]
fn a_worker_with_two_tickets_asks_under_its_head_and_a_name_two_workspaces_hold_under_none() {
    let db = world();
    hold(&db, "Ann", "first");
    hold(&db, "Ann", "second");
    keep_ask(&db, &form("Ann", 8, "r"), T0).unwrap();
    assert_eq!(
        pending_asks(&db, &["Ann".to_owned()]).unwrap()[0]
            .slug
            .as_deref(),
        Some("first")
    );
    init_workspace(&db, "/test/asks-2", "Boss", T0, &WorkspaceFields::default()).unwrap();
    add_worker(
        &db,
        "/test/asks-2",
        NewSession {
            name: "Ann",
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    keep_ask(&db, &form("Ann", 9, "r-ambiguous"), T0).unwrap();
    let rows = pending_asks(&db, &["Ann".to_owned()]).unwrap();
    assert_eq!(rows.last().unwrap().slug, None);
}

/// A small `go` question of id `id`, titled `title`.
fn go(id: &str, title: &str) -> Question {
    Question {
        id: id.to_owned(),
        title: title.to_owned(),
        context: vec!["PR #257 is green".to_owned()],
        recommendation: Some("Ship it: the window is open.".to_owned()),
        kind: QuestionKind::Go {
            sets_going: "the release".to_owned(),
            reversal: "a revert".to_owned(),
        },
    }
}

/// `session` of `KEY` asks question `id` (title `Ship?`), not urgent.
fn ask(db: &Db, session: &str, id: &str, now: f64) -> Result<i64, overlord_core::Error> {
    raise_question(db, KEY, session, &go(id, "Ship?"), None, now)
}

/// A retired `ask` tool's form, as an older overlordd left it.
fn legacy_tool_ask(db: &Db, session: &str, call: &str, now: f64) -> i64 {
    db.conn()
        .execute(
            "INSERT INTO asks (session, pid, request, html, created_ts, kind) VALUES (?,0,?,'<p>q</p>',?,'tool')",
            rusqlite::params![session, call, now],
        )
        .unwrap();
    db.conn().last_insert_rowid()
}

#[test]
fn a_question_carries_the_askers_ticket_and_its_urgent_reason_to_the_user() {
    let db = world();
    hold(&db, "Ann", "fix-it");
    let id = raise_question(
        &db,
        KEY,
        "Ann",
        &go("ship-it", "Ship?"),
        Some("  the window closes at noon "),
        T0,
    )
    .unwrap();
    let row = ask_of(&db, id).unwrap().unwrap();
    assert_eq!(
        (
            row.slug.as_deref(),
            row.urgent.as_deref(),
            row.kind,
            row.request.as_str()
        ),
        (
            Some("fix-it"),
            Some("the window closes at noon"),
            AskKind::Question,
            "ship-it"
        )
    );
    assert_eq!(row.question(), Some(go("ship-it", "Ship?")));
    let json = pending_ask_json(&db, &["Ann".to_owned()]).unwrap();
    assert_eq!(
        (json[0].slug.as_deref(), json[0].urgent.as_deref()),
        (Some("fix-it"), Some("the window closes at noon"))
    );
    // The main session asks under no ticket, and not urgent unless it says so.
    let main = ask(&db, "Lead", "ship-it", T0).unwrap();
    let main = ask_of(&db, main).unwrap().unwrap();
    assert_eq!((main.slug, main.urgent), (None, None));
}

#[test]
fn a_session_holding_no_ticket_that_is_not_main_is_refused_and_a_blank_urgent_reason_too() {
    let db = world();
    let err = ask(&db, "Ann", "ship-it", T0).unwrap_err();
    assert!(
        err.message()
            .contains("only a ticket's session or the main session asks the user"),
        "{}",
        err.message()
    );
    hold(&db, "Ann", "fix-it");
    let err = raise_question(&db, KEY, "Ann", &go("ship-it", "Ship?"), Some("  "), T0).unwrap_err();
    assert!(
        err.message().contains("urgent needs a reason"),
        "{}",
        err.message()
    );
    assert_eq!(pending_asks(&db, &["Ann".to_owned()]).unwrap(), vec![]);
}

#[test]
fn an_asks_outcome_names_how_it_ended_for_whoever_reads_it() {
    let db = world();
    let outcome = |id| ask_of(&db, id).unwrap().unwrap().outcome();
    let form_id = |req: &str| -> Result<i64, overlord_core::Error> {
        keep_ask(&db, &form("Lead", 7, req), T0)?;
        Ok(asks_by_request(&db, req)?[0].id)
    };
    let open = form_id("open").unwrap();
    assert_eq!(outcome(open), "open");

    let answered = form_id("answered").unwrap();
    assert!(
        settle_ask(
            &db,
            answered,
            AskState::Answered,
            Some("{}"),
            Some("user"),
            T0 + 1.0
        )
        .unwrap()
    );
    assert_eq!(outcome(answered), "answered");

    let dismissed = form_id("dismissed").unwrap();
    settle_ask(
        &db,
        dismissed,
        AskState::Cancelled,
        None,
        Some("user"),
        T0 + 1.0,
    )
    .unwrap();
    assert_eq!(outcome(dismissed), "dismissed");

    let withdrawn = form_id("withdrawn").unwrap();
    withdraw_ask(&db, "Lead", 7, "withdrawn", T0 + 1.0).unwrap();
    assert_eq!(outcome(withdrawn), "withdrawn");

    let gone = form_id("gone").unwrap();
    gone_asks(&db, T0 + 1.0, Some(("Lead", 7))).unwrap();
    assert_eq!(outcome(gone), "gone");
    assert_eq!(
        outcome(open),
        "gone",
        "the child's exit takes its every pending form"
    );

    let question = ask(&db, "Lead", "dismissed-q", T0).unwrap();
    settle_ask(
        &db,
        question,
        AskState::Cancelled,
        None,
        Some("user"),
        T0 + 1.0,
    )
    .unwrap();
    assert_eq!(
        outcome(question),
        "dismissed",
        "a question is cancelled no other way"
    );
    let withdrawn_q = ask(&db, "Lead", "withdrawn-q", T0).unwrap();
    assert!(withdraw_question(&db, "Lead", "withdrawn-q", T0 + 1.0).unwrap());
    assert_eq!(outcome(withdrawn_q), "superseded");
    let tool = legacy_tool_ask(&db, "Lead", "call-9", T0);
    settle_ask(&db, tool, AskState::Cancelled, None, None, T0 + 1.0).unwrap();
    assert_eq!(
        outcome(tool),
        "dismissed",
        "a legacy tool ask reads as before"
    );
}

#[test]
fn a_settled_ask_moves_once_and_a_form_never_settles_back_to_pending() {
    let db = world();
    keep_ask(&db, &form("Lead", 7, "r"), T0).unwrap();
    let id = asks_by_request(&db, "r").unwrap()[0].id;
    let err = settle_ask(&db, id, AskState::Pending, None, None, T0).unwrap_err();
    assert!(
        err.message()
            .contains("a form settles to answered, cancelled or gone")
    );
    assert!(
        settle_ask(
            &db,
            id,
            AskState::Answered,
            Some("{\"a\":1}"),
            Some("user"),
            T0 + 5.0
        )
        .unwrap()
    );
    assert!(!settle_ask(&db, id, AskState::Cancelled, None, None, T0 + 6.0).unwrap());
    let row = ask_of(&db, id).unwrap().unwrap();
    assert_eq!(
        (
            row.state,
            row.answer.as_deref(),
            row.answered_by.as_deref(),
            row.answered_ts
        ),
        (
            AskState::Answered,
            Some("{\"a\":1}"),
            Some("user"),
            Some(T0 + 5.0)
        )
    );
    assert_eq!(ask_of(&db, id + 100).unwrap(), None);
}

#[test]
fn pending_asks_are_listed_oldest_first_a_question_with_its_id_as_call_and_its_render_as_html() {
    let db = world();
    assert_eq!(pending_ask_json(&db, &[]).unwrap(), vec![]);
    raise_question(
        &db,
        KEY,
        "Lead",
        &go("ship-it", "Ship 13.2?"),
        None,
        T0 + 2.0,
    )
    .unwrap();
    keep_ask(&db, &form("Lead", 7, "native"), T0 + 1.0).unwrap();
    legacy_tool_ask(&db, "Lead", "call-1", T0 + 3.0);
    let json = pending_ask_json(&db, &["Lead".to_owned()]).unwrap();
    assert_eq!(
        json.iter().map(|a| a.call.as_deref()).collect::<Vec<_>>(),
        [None, Some("ship-it"), Some("call-1")]
    );
    let q = go("ship-it", "Ship 13.2?");
    assert_eq!(json[1].html, render_html(&q));
    assert_eq!(json[1].question.as_ref(), Some(&q));
    assert_eq!(json[1].created.as_deref(), Some("2027-01-15T08:00:02Z"));
    assert_eq!(
        (json[0].question.as_ref(), json[0].html.as_str()),
        (None, "<p>Which <b>name</b>?</p>")
    );
    assert_eq!(
        (json[2].question.as_ref(), json[2].html.as_str()),
        (None, "<p>q</p>")
    );
}

#[test]
fn a_session_s_asks_list_the_open_ones_first_and_each_reads_as_a_record_and_a_line() {
    let db = world();
    keep_ask(&db, &form("Lead", 7, "old"), T0).unwrap();
    keep_ask(&db, &form("Lead", 7, "new"), T0 + 10.0).unwrap();
    let old = asks_by_request(&db, "old").unwrap()[0].id;
    settle_ask(
        &db,
        old,
        AskState::Answered,
        Some("{\"name\":\"x\"}"),
        Some("user"),
        T0 + 20.0,
    )
    .unwrap();
    keep_ask(&db, &form("Lead", 7, "newest"), T0 + 30.0).unwrap();
    let rows = asks_of_session(&db, "Lead", 10).unwrap();
    assert_eq!(
        rows.iter().map(|r| r.request.as_str()).collect::<Vec<_>>(),
        ["newest", "new", "old"]
    );
    assert_eq!(asks_of_session(&db, "Lead", 2).unwrap().len(), 2);

    let record = AskRecord::from(rows[2].clone());
    assert_eq!(
        (record.id.as_str(), record.outcome, record.kind),
        ("old", "answered", "form")
    );
    assert_eq!(record.answer, Some(json!({"name": "x"})));
    assert_eq!(record.answered_by.as_deref(), Some("user"));
    let line = AskLine::from(&rows[0]);
    assert_eq!(
        (line.id.as_str(), line.outcome, line.excerpt.as_str()),
        ("newest", "open", "Which name ?")
    );
}

#[test]
fn a_question_reads_as_a_record_by_its_id_and_as_a_line_by_its_title() {
    let db = world();
    let id = raise_question(&db, KEY, "Lead", &go("ship-it", "Ship 13.2 now?"), None, T0).unwrap();
    let row = ask_of(&db, id).unwrap().unwrap();
    let line = AskLine::from(&row);
    assert_eq!(
        (line.id.as_str(), line.outcome, line.excerpt.as_str()),
        ("ship-it", "open", "Ship 13.2 now?")
    );
    let record = AskRecord::from(row);
    assert_eq!(
        (record.id.as_str(), record.kind, record.outcome),
        ("ship-it", "question", "open")
    );
}

#[test]
fn an_answer_that_is_not_json_reads_as_the_text_it_is() {
    let db = world();
    let id = ask(&db, "Lead", "ship-it", T0).unwrap();
    settle_ask(
        &db,
        id,
        AskState::Answered,
        Some("plain words"),
        Some("user"),
        T0 + 1.0,
    )
    .unwrap();
    let record = AskRecord::from(ask_of(&db, id).unwrap().unwrap());
    assert_eq!(
        (record.kind, record.answer),
        ("question", Some(json!("plain words")))
    );
}

#[test]
fn an_undelivered_answer_goes_gone_and_a_reopened_question_waits_again() {
    let db = world();
    let id = ask(&db, "Lead", "ship-it", T0).unwrap();
    settle_ask(
        &db,
        id,
        AskState::Answered,
        Some("{}"),
        Some("user"),
        T0 + 1.0,
    )
    .unwrap();
    reopen_ask(&db, id, T0 + 1.0).unwrap();
    let row = ask_of(&db, id).unwrap().unwrap();
    assert_eq!(
        (row.state, row.answer, row.answered_by, row.answered_ts),
        (AskState::Pending, None, None, None)
    );
    settle_ask(
        &db,
        id,
        AskState::Answered,
        Some("{}"),
        Some("user"),
        T0 + 2.0,
    )
    .unwrap();
    undelivered_ask(&db, id, T0 + 3.0).unwrap();
    let row = ask_of(&db, id).unwrap().unwrap();
    assert_eq!(
        (row.state, row.answer, row.answered_ts),
        (AskState::Gone, None, Some(T0 + 3.0))
    );
}

/// A session holds one open card per logical question id: a revision supersedes its answer id, and
/// another id is another question beside it, superseding nothing; another session's question of the same id is its own.
#[test]
fn revising_a_question_retires_its_answer_id_and_other_questions_coexist() {
    let db = world();
    init_workspace(&db, "/test/other", "Other", T0, &WorkspaceFields::default()).unwrap();
    let theirs = raise_question(
        &db,
        "/test/other",
        "Other",
        &go("ship-it", "Ship?"),
        None,
        T0,
    )
    .unwrap();
    keep_ask(&db, &form("Lead", 7, "native"), T0).unwrap();
    let first = ask(&db, "Lead", "ship-it", T0).unwrap();
    let other = ask(&db, "Lead", "pick-name", T0 + 1.0).unwrap();
    let revised = raise_question(
        &db,
        KEY,
        "Lead",
        &go("ship-it", "Ship 13.2.1?"),
        Some("the window closes"),
        T0 + 2.0,
    )
    .unwrap();
    assert_ne!(revised, first);
    assert_ne!(other, first);
    assert_eq!(
        ask_of(&db, first).unwrap().unwrap().state,
        AskState::Superseded
    );
    let row = ask_of(&db, revised).unwrap().unwrap();
    assert_eq!(
        (
            row.state,
            row.question().map(|q| q.title),
            row.urgent.as_deref(),
            row.created_ts
        ),
        (
            AskState::Pending,
            Some("Ship 13.2.1?".to_owned()),
            Some("the window closes"),
            T0
        )
    );
    assert_eq!(
        pending_asks(&db, &["Lead".to_owned()])
            .unwrap()
            .iter()
            .map(|r| r.request.as_str())
            .collect::<Vec<_>>(),
        ["native", "ship-it", "pick-name"]
    );
    assert_ne!(theirs, first);
    assert_eq!(
        ask_of(&db, theirs)
            .unwrap()
            .unwrap()
            .question()
            .map(|q| q.title),
        Some("Ship?".to_owned())
    );
}

/// A settled question asked again opens a new row; an answer to the older one that never reached its session then
/// leaves it superseded, so the session still holds one open question of that id. Another id's newer question is no
/// newer ask of its own.
#[test]
fn a_settled_question_asked_again_is_a_new_row_and_a_lost_answer_to_the_older_one_is_superseded() {
    let db = world();
    let first = ask(&db, "Lead", "ship-it", T0).unwrap();
    let other = ask(&db, "Lead", "pick-name", T0).unwrap();
    settle_ask(
        &db,
        first,
        AskState::Answered,
        Some("{}"),
        Some("user"),
        T0 + 1.0,
    )
    .unwrap();
    settle_ask(
        &db,
        other,
        AskState::Answered,
        Some("{}"),
        Some("user"),
        T0 + 1.0,
    )
    .unwrap();
    let second = ask(&db, "Lead", "ship-it", T0 + 2.0).unwrap();
    assert_ne!(second, first);
    assert_eq!(
        latest_question(&db, "Lead", "ship-it")
            .unwrap()
            .map(|r| r.id),
        Some(second)
    );
    reopen_ask(&db, first, T0 + 3.0).unwrap();
    let row = ask_of(&db, first).unwrap().unwrap();
    assert_eq!(
        (row.state, row.answer, row.answered_by),
        (AskState::Superseded, None, None)
    );
    reopen_ask(&db, other, T0 + 3.0).unwrap();
    assert_eq!(
        ask_of(&db, other).unwrap().unwrap().state,
        AskState::Pending,
        "a question of another id is no newer ask of its own"
    );
    assert_eq!(
        pending_asks(&db, &["Lead".to_owned()])
            .unwrap()
            .iter()
            .map(|r| r.id)
            .collect::<Vec<_>>(),
        [other, second]
    );
}

#[test]
fn a_handoff_records_failed_superseded_delivery_and_preserves_a_confirmed_answer_on_restart() {
    use crate::store::asks::{
        claim_user_answer, handoff_answer_sent, handoff_end_since, pending_handoff,
        raise_handoff_question,
    };

    let db = world();
    hold(&db, "Ann", "fix-it");
    let q = go("ship-it", "Ship?");
    let failed = raise_handoff_question(&db, KEY, "Lead", &q, None, "fix-it", T0).unwrap();
    assert_eq!(
        claim_user_answer(
            &db,
            &ask_of(&db, failed).unwrap().unwrap(),
            AskState::Cancelled,
            None,
            "user",
            T0 + 1.0
        )
        .unwrap(),
        Some(true)
    );
    ask(&db, "Lead", "ship-it", T0 + 2.0).unwrap();
    reopen_ask(&db, failed, T0 + 3.0).unwrap();
    let end = handoff_end_since(&db, KEY, "fix-it", T0 + 1.0).unwrap();
    assert_eq!((end.answer_at, end.abandoned_at), (None, Some(T0 + 3.0)));

    let id = raise_handoff_question(&db, KEY, "Lead", &q, None, "fix-it", T0 + 4.0).unwrap();
    assert_eq!(
        claim_user_answer(
            &db,
            &ask_of(&db, id).unwrap().unwrap(),
            AskState::Cancelled,
            None,
            "user",
            T0 + 5.0
        )
        .unwrap(),
        Some(true)
    );
    assert!(handoff_answer_sent(&db, id, T0 + 6.0).unwrap());
    gone_asks(&db, T0 + 7.0, None).unwrap();
    assert_eq!(ask_of(&db, id).unwrap().unwrap().state, AskState::Cancelled);
    assert!(!pending_handoff(&db, KEY, "fix-it").unwrap());
    let end = handoff_end_since(&db, KEY, "fix-it", T0 + 6.5).unwrap();
    assert_eq!(
        end.answer_at, None,
        "Main's receipt is not a worker wake receipt"
    );
    let failure = db
        .conn()
        .query_row(
            "SELECT failed_at FROM unconfirmed_handoff_wakes WHERE ask_id=?",
            [id],
            |r| r.get::<_, f64>(0),
        )
        .unwrap();
    assert_eq!(failure, T0 + 7.0);
}

#[test]
fn a_validated_answer_cannot_claim_a_revised_handoff() {
    use crate::store::asks::{claim_user_answer, pending_handoff, raise_handoff_question};

    let db = world();
    hold(&db, "Ann", "fix-it");
    let original = go("result", "Publish the original?");
    let id = raise_handoff_question(&db, KEY, "Lead", &original, None, "fix-it", T0).unwrap();
    let observed = ask_of(&db, id).unwrap().unwrap();
    crate::lenses::questions::answer_text(&observed.question().unwrap(), None).unwrap();

    let revised = go("result", "Publish the replacement?");
    let replacement =
        raise_handoff_question(&db, KEY, "Lead", &revised, None, "fix-it", T0 + 1.0).unwrap();
    let stale =
        claim_user_answer(&db, &observed, AskState::Cancelled, None, "user", T0 + 2.0).unwrap();
    assert_eq!(stale, None);
    assert_eq!(
        ask_of(&db, id).unwrap().unwrap().state,
        AskState::Superseded
    );
    assert!(pending_handoff(&db, KEY, "fix-it").unwrap());

    let latest = ask_of(&db, replacement).unwrap().unwrap();
    assert_eq!(
        claim_user_answer(&db, &latest, AskState::Cancelled, None, "user", T0 + 3.0).unwrap(),
        Some(true)
    );
    reopen_ask(&db, replacement, T0 + 4.0).unwrap();
    assert_eq!(
        claim_user_answer(&db, &latest, AskState::Cancelled, None, "user", T0 + 5.0).unwrap(),
        None,
        "an answer validated before a different claim cannot win after that claim reopens"
    );
}

#[test]
fn a_claimed_handoff_does_not_cover_wake_or_delay_a_successor_assignment() {
    use crate::store::asks::{
        HandoffWake, claim_user_answer, finish_handoff_dispatch, handoff_answer_sent,
        handoff_end_since, handoff_holder, pending_handoff, raise_handoff_question,
    };

    let db = world();
    hold(&db, "Ann", "fix-it");
    add_worker(
        &db,
        KEY,
        NewSession {
            name: "Bob",
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    let id = raise_handoff_question(
        &db,
        KEY,
        "Lead",
        &go("result", "Result?"),
        None,
        "fix-it",
        T0,
    )
    .unwrap();
    claim_user_answer(
        &db,
        &ask_of(&db, id).unwrap().unwrap(),
        AskState::Cancelled,
        None,
        "user",
        T0 + 1.0,
    )
    .unwrap();
    assert!(pending_handoff(&db, KEY, "fix-it").unwrap());

    tickets::assign(&db, KEY, "fix-it", "Bob", T0 + 2.0).unwrap();
    assert!(!pending_handoff(&db, KEY, "fix-it").unwrap());
    assert!(handoff_answer_sent(&db, id, T0 + 3.0).unwrap());
    assert_eq!(handoff_holder(&db, id).unwrap(), None);
    finish_handoff_dispatch(&db, id, HandoffWake::Unconfirmed, T0 + 4.0).unwrap();
    assert!(!tickets::needs_handoff_close(&db, KEY, "fix-it").unwrap());
    assert_eq!(
        handoff_end_since(&db, KEY, "fix-it", T0).unwrap().latest_at,
        None
    );
}

#[test]
fn deleting_a_handoff_ticket_preserves_another_workspaces_legacy_question() {
    let db = world();
    hold(&db, "Ann", "fix-it");
    let own = raise_question(&db, KEY, "Ann", &go("result", "Result?"), None, T0).unwrap();
    let other = "/test/other";
    init_workspace(&db, other, "Other", T0, &WorkspaceFields::default()).unwrap();
    add_worker(
        &db,
        other,
        NewSession {
            name: "Ann",
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    tickets::add(
        &db,
        other,
        &NewTicket {
            slug: "fix-it",
            title: "Other fix",
            session: Some("Ann"),
            ..NewTicket::default()
        },
        T0,
    )
    .unwrap();
    let handoff = crate::store::asks::raise_handoff_question(
        &db,
        other,
        "Other",
        &go("other-result", "Result?"),
        None,
        "fix-it",
        T0,
    )
    .unwrap();
    tickets::remove_deallocating(&db, other, "fix-it", T0 + 1.0).unwrap();
    assert_eq!(ask_of(&db, handoff).unwrap().unwrap().state, AskState::Gone);
    assert_eq!(ask_of(&db, own).unwrap().unwrap().state, AskState::Pending);
}

#[test]
fn withdrawing_a_question_closes_the_open_one_as_superseded_and_answers_false_when_none_is_open() {
    let db = world();
    let id = ask(&db, "Lead", "ship-it", T0).unwrap();
    let kept = ask(&db, "Lead", "pick-name", T0).unwrap();
    assert!(withdraw_question(&db, "Lead", "ship-it", T0 + 1.0).unwrap());
    let row = ask_of(&db, id).unwrap().unwrap();
    assert_eq!(
        (row.state, row.answered_ts, row.outcome()),
        (AskState::Superseded, Some(T0 + 1.0), "superseded")
    );
    assert!(
        !settle_ask(
            &db,
            id,
            AskState::Answered,
            Some("{}"),
            Some("user"),
            T0 + 2.0
        )
        .unwrap(),
        "a withdrawn question takes no answer"
    );
    assert!(!withdraw_question(&db, "Lead", "ship-it", T0 + 3.0).unwrap());
    assert!(!withdraw_question(&db, "Lead", "never-asked", T0 + 3.0).unwrap());
    assert!(
        !withdraw_question(&db, "Ann", "pick-name", T0 + 3.0).unwrap(),
        "only its asker withdraws it"
    );
    assert_eq!(ask_of(&db, kept).unwrap().unwrap().state, AskState::Pending);
}

#[test]
fn a_moved_main_session_leaves_its_questions_gone_and_a_restart_every_form_but_not_questions() {
    let db = world();
    let question = ask(&db, "Lead", "ship-it", T0).unwrap();
    let tool = legacy_tool_ask(&db, "Lead", "call-1", T0);
    keep_ask(&db, &form("Lead", 7, "native"), T0).unwrap();
    gone_asks(&db, T0 + 1.0, None).unwrap();
    assert_eq!(
        ask_of(&db, question).unwrap().unwrap().state,
        AskState::Pending
    );
    assert_eq!(ask_of(&db, tool).unwrap().unwrap().state, AskState::Pending);
    assert_eq!(
        asks_by_request(&db, "native").unwrap()[0].state,
        AskState::Gone
    );
    gone_tool_asks(&db, "Lead").unwrap();
    assert_eq!(
        ask_of(&db, question).unwrap().unwrap().state,
        AskState::Gone
    );
    assert_eq!(ask_of(&db, tool).unwrap().unwrap().state, AskState::Gone);
}

#[test]
fn main_rename_retires_only_the_previous_conversations_pending_asks() {
    let db = world();
    set_session_file(&db, KEY, "Lead", Some("/test/lead.jsonl")).unwrap();
    let question = ask(&db, "Lead", "ship-it", T0).unwrap();
    let tool = legacy_tool_ask(&db, "Lead", "call-1", T0);
    let answered = ask(&db, "Lead", "pick-name", T0).unwrap();
    settle_ask(
        &db,
        answered,
        AskState::Answered,
        Some("{}"),
        Some("user"),
        T0 + 1.0,
    )
    .unwrap();
    let history = ask_of(&db, answered).unwrap().unwrap();
    keep_ask(&db, &form("Lead", 7, "native"), T0).unwrap();
    hold(&db, "Ann", "fix-it");
    let worker = ask(&db, "Ann", "ship-it", T0).unwrap();

    init_workspace(&db, KEY, "Lead", T0 + 2.0, &WorkspaceFields::default()).unwrap();
    for id in [question, tool] {
        assert_eq!(ask_of(&db, id).unwrap().unwrap().state, AskState::Pending);
    }
    assert_eq!(
        session_file_of(&db, KEY, "Lead").unwrap().as_deref(),
        Some("/test/lead.jsonl")
    );

    init_workspace(&db, KEY, "Next", T0 + 3.0, &WorkspaceFields::default()).unwrap();
    assert_eq!(session_file_of(&db, KEY, "Next").unwrap(), None);
    for id in [question, tool] {
        assert_eq!(ask_of(&db, id).unwrap().unwrap().state, AskState::Gone);
    }
    let row = ask_of(&db, answered).unwrap().unwrap();
    assert_eq!(
        (row.state, row.answer, row.answered_by, row.answered_ts),
        (
            history.state,
            history.answer,
            history.answered_by,
            history.answered_ts
        )
    );
    assert_eq!(
        ask_of(&db, worker).unwrap().unwrap().state,
        AskState::Pending
    );
    assert_eq!(
        asks_by_request(&db, "native").unwrap()[0].state,
        AskState::Pending
    );
}

#[test]
fn main_rename_preserves_asks_with_an_ambiguous_legacy_session_name() {
    let db = world();
    let other = "/test/other-asks";
    init_workspace(&db, other, "Lead", T0, &WorkspaceFields::default()).unwrap();
    let question = raise_question(&db, other, "Lead", &go("ship-it", "Ship?"), None, T0).unwrap();

    init_workspace(&db, KEY, "Next", T0 + 1.0, &WorkspaceFields::default()).unwrap();

    assert_eq!(
        ask_of(&db, question).unwrap().unwrap().state,
        AskState::Pending
    );
}

#[test]
fn the_answer_message_opens_with_the_calls_marker_and_a_dismissal_says_so() {
    assert_eq!(
        tool_answer_text("call-1", None, ""),
        "[ask call-1] the user dismissed your ask without answering it. Don't ask it again unless something changed."
    );
    let data = json!({"name": "x"});
    assert_eq!(
        tool_answer_text("call-1", Some(&data), "  "),
        "[ask call-1] the user answered your ask:\n\n```json\n{\n  \"name\": \"x\"\n}\n```"
    );
    assert_eq!(
        tool_answer_text("call-1", Some(&data), "Name: x\n"),
        "[ask call-1] the user answered your ask:\nName: x\n\n```json\n{\n  \"name\": \"x\"\n}\n```"
    );
}

#[test]
fn the_supervisors_sink_keeps_every_form_withdraws_it_and_loses_it_with_its_child() {
    let dir = tempfile::tempdir().unwrap();
    let db_file = dir.path().join("asks.db");
    let env = overlord_core::Env::empty();
    let db = Db::open(&db_file, &env).unwrap();
    init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
    add_worker(
        &db,
        KEY,
        NewSession {
            name: "Ann",
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    let clock = Arc::new(FakeClock::new(T0 + 60.0));
    let sink = StoreAsks::new(db, clock);
    let ask = |session: &str, request: &str| RaisedAsk {
        session: session.to_owned(),
        pid: 11,
        request: request.to_owned(),
        html: "<p>q</p>".to_owned(),
    };
    assert_eq!(sink.raised(&ask("Lead", "a")).unwrap(), None);
    assert_eq!(sink.raised(&ask("Lead", "b")).unwrap(), None);
    assert_eq!(sink.raised(&ask("Ann", "c")).unwrap(), None);

    sink.withdrawn("Lead", 11, "a");
    sink.gone(Some(("Lead", 11)));
    let db = Db::open(&db_file, &env).unwrap();
    let state = |req: &str| {
        let row = &asks_by_request(&db, req).unwrap()[0];
        (row.state, row.answered_ts)
    };
    assert_eq!(state("a"), (AskState::Cancelled, Some(T0 + 60.0)));
    assert_eq!(state("b"), (AskState::Gone, Some(T0 + 60.0)));
    assert_eq!(state("c").0, AskState::Pending);
}

/// A session's question is raised in its own workspace: another workspace's main session asks there, never here.
#[test]
fn a_question_is_raised_in_the_askers_own_workspace() {
    let db = world();
    init_workspace(&db, "/test/other", "Other", T0, &WorkspaceFields::default()).unwrap();
    let refused = ask(&db, "Other", "ship-it", T0).unwrap_err();
    assert!(
        refused
            .message()
            .starts_with("only a ticket's session or the main session asks the user"),
        "{}",
        refused.message()
    );
    assert!(
        raise_question(
            &db,
            "/test/other",
            "Other",
            &go("ship-it", "Ship?"),
            None,
            T0
        )
        .is_ok()
    );
}

/// A worker's pending question goes with its ticket: once the ticket closes, no answer reaches anyone working on it.
#[test]
fn a_workers_pending_question_is_gone_once_its_ticket_closes() {
    let db = world();
    hold(&db, "Ann", "fix-it");
    let id = ask(&db, "Ann", "ship-it", T0).unwrap();
    // Handed to another session before it closes: the question its earlier holder raised for it goes all the same.
    add_worker(
        &db,
        KEY,
        NewSession {
            name: "Bob",
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    tickets::assign(&db, KEY, "fix-it", "Bob", T0 + 1.0).unwrap();
    let lead = ask(&db, "Lead", "ship-it", T0).unwrap();
    tickets::close(&db, KEY, "fix-it", "Lead", "done", T0 + 5.0).unwrap();
    assert_eq!(ask_of(&db, id).unwrap().unwrap().state, AskState::Gone);
    assert_eq!(ask_of(&db, lead).unwrap().unwrap().state, AskState::Pending);
    // Another workspace's ticket of the same slug takes nothing here.
    hold(&db, "Ann", "again");
    let again = ask(&db, "Ann", "pick-name", T0 + 6.0).unwrap();
    gone_ticket_asks(&db, "/test/elsewhere", "again").unwrap();
    assert_eq!(
        ask_of(&db, again).unwrap().unwrap().state,
        AskState::Pending
    );
}
