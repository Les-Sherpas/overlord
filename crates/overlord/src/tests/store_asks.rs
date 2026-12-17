//! The asks table: which forms are kept, how each reads once settled, the answer messages, and the supervisor's sink.

use std::sync::Arc;

use crate::rpc::backend::AskSink;
use crate::store::asks::{
    Ask, AskKind, AskLine, AskRecord, AskState, MAX_TOOL_FORM, StoreAsks, ask_of, asks_by_request,
    asks_of_session, card_answer_text, gone_asks, gone_tool_asks, keep_ask, pending_ask_json,
    pending_asks, raise_card, raise_tool_ask, reopen_ask, settle_ask, tool_answer_text,
    undelivered_ask, withdraw_ask,
};
use crate::store::sessions::{NewSession, add_worker};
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

#[test]
fn a_tool_ask_carries_the_askers_ticket_and_its_urgent_reason_to_the_user() {
    let db = world();
    hold(&db, "Ann", "fix-it");
    let id = raise_tool_ask(
        &db,
        KEY,
        "Ann",
        "toolu_w",
        "<p>q</p>",
        Some("  the window closes at noon "),
        T0,
    )
    .unwrap();
    let row = ask_of(&db, id).unwrap().unwrap();
    assert_eq!(
        (row.slug.as_deref(), row.urgent.as_deref(), row.kind),
        (
            Some("fix-it"),
            Some("the window closes at noon"),
            AskKind::Tool
        )
    );
    let json = pending_ask_json(&db, &["Ann".to_owned()]).unwrap();
    assert_eq!(
        (json[0].slug.as_deref(), json[0].urgent.as_deref()),
        (Some("fix-it"), Some("the window closes at noon"))
    );
    // The main session asks under no ticket, and not urgent unless it says so.
    let main = raise_tool_ask(&db, KEY, "Lead", "toolu_m", "<p>q</p>", None, T0).unwrap();
    let main = ask_of(&db, main).unwrap().unwrap();
    assert_eq!((main.slug, main.urgent), (None, None));
}

#[test]
fn a_session_holding_no_ticket_that_is_not_main_is_refused_and_a_blank_urgent_reason_too() {
    let db = world();
    let err = raise_tool_ask(&db, KEY, "Ann", "toolu_x", "<p>q</p>", None, T0).unwrap_err();
    assert!(
        err.message()
            .contains("only a ticket's session or the main session asks the user"),
        "{}",
        err.message()
    );
    hold(&db, "Ann", "fix-it");
    let err = raise_tool_ask(&db, KEY, "Ann", "toolu_x", "<p>q</p>", Some("  "), T0).unwrap_err();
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

    let tool = raise_tool_ask(&db, KEY, "Lead", "call-9", "<p>q</p>", None, T0).unwrap();
    settle_ask(&db, tool, AskState::Cancelled, None, None, T0 + 1.0).unwrap();
    assert_eq!(
        outcome(tool),
        "dismissed",
        "a tool ask is cancelled no other way"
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
fn a_tool_ask_is_kept_once_per_call_and_refused_for_anyone_but_a_main_session() {
    let db = world();
    let first = raise_tool_ask(&db, KEY, "Lead", "call-1", "<p>q</p>", None, T0).unwrap();
    assert_eq!(
        raise_tool_ask(&db, KEY, "Lead", "call-1", "<p>q</p>", None, T0 + 1.0).unwrap(),
        first
    );
    assert_ne!(
        raise_tool_ask(&db, KEY, "Lead", "call-2", "<p>q</p>", None, T0).unwrap(),
        first
    );
    let err = raise_tool_ask(&db, KEY, "Ann", "call-3", "<p>q</p>", None, T0).unwrap_err();
    assert!(
        err.message()
            .contains("only a ticket's session or the main session asks the user"),
        "{}",
        err.message()
    );
    let err = raise_tool_ask(&db, KEY, "Lead", "  ", "<p>q</p>", None, T0).unwrap_err();
    assert_eq!(err.message(), "the ask names no tool call");
    let big = "x".repeat(MAX_TOOL_FORM + 1);
    let err = raise_tool_ask(&db, KEY, "Lead", "call-4", &big, None, T0).unwrap_err();
    assert_eq!(
        err.message(),
        format!("the form is over {MAX_TOOL_FORM} bytes")
    );
}

#[test]
fn pending_forms_are_listed_oldest_first_with_the_call_of_a_tool_ask() {
    let db = world();
    assert_eq!(pending_ask_json(&db, &[]).unwrap(), vec![]);
    raise_tool_ask(&db, KEY, "Lead", "call-1", "<p>tool</p>", None, T0 + 2.0).unwrap();
    keep_ask(&db, &form("Lead", 7, "native"), T0 + 1.0).unwrap();
    let json = pending_ask_json(&db, &["Lead".to_owned()]).unwrap();
    assert_eq!(
        json.iter().map(|a| a.call.as_deref()).collect::<Vec<_>>(),
        [None, Some("call-1")]
    );
    assert_eq!(json[1].html, "<p>tool</p>");
    assert_eq!(json[1].created.as_deref(), Some("2027-01-15T08:00:02Z"));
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
fn an_answer_that_is_not_json_reads_as_the_text_it_is() {
    let db = world();
    let id = raise_tool_ask(&db, KEY, "Lead", "call-1", "<p>q</p>", None, T0).unwrap();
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
        ("tool", Some(json!("plain words")))
    );
}

#[test]
fn an_undelivered_answer_goes_gone_and_a_reopened_tool_ask_waits_again() {
    let db = world();
    let id = raise_tool_ask(&db, KEY, "Lead", "call-1", "<p>q</p>", None, T0).unwrap();
    settle_ask(
        &db,
        id,
        AskState::Answered,
        Some("{}"),
        Some("user"),
        T0 + 1.0,
    )
    .unwrap();
    reopen_ask(&db, id).unwrap();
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

/// A session holds one open `tool` ask, its newest: a second ask supersedes the first, which no answer settles any more;
/// a retried call supersedes nothing, and another session's asks and a native form are untouched.
#[test]
fn a_newer_tool_ask_supersedes_the_open_one_of_its_session_alone() {
    let db = world();
    init_workspace(&db, "/test/other", "Other", T0, &WorkspaceFields::default()).unwrap();
    let theirs =
        raise_tool_ask(&db, "/test/other", "Other", "call-o", "<p>q</p>", None, T0).unwrap();
    keep_ask(&db, &form("Lead", 7, "native"), T0).unwrap();
    let first = raise_tool_ask(&db, KEY, "Lead", "call-1", "<p>q</p>", None, T0).unwrap();
    let second = raise_tool_ask(&db, KEY, "Lead", "call-2", "<p>q</p>", None, T0 + 5.0).unwrap();
    assert_eq!(
        raise_tool_ask(&db, KEY, "Lead", "call-1", "<p>q</p>", None, T0 + 6.0).unwrap(),
        first,
        "a retry keeps its row"
    );
    let row = ask_of(&db, first).unwrap().unwrap();
    assert_eq!(
        (row.state, row.answered_ts, row.outcome()),
        (AskState::Superseded, Some(T0 + 5.0), "superseded")
    );
    assert_eq!(
        ask_of(&db, second).unwrap().unwrap().state,
        AskState::Pending
    );
    assert!(
        !settle_ask(
            &db,
            first,
            AskState::Answered,
            Some("{}"),
            Some("user"),
            T0 + 7.0
        )
        .unwrap(),
        "a superseded ask takes no answer"
    );
    assert_eq!(
        ask_of(&db, first).unwrap().unwrap().state,
        AskState::Superseded
    );
    assert_eq!(
        ask_of(&db, theirs).unwrap().unwrap().state,
        AskState::Pending
    );
    assert_eq!(
        asks_by_request(&db, "native").unwrap()[0].state,
        AskState::Pending
    );
    assert_eq!(
        AskLine::from(&ask_of(&db, first).unwrap().unwrap()).outcome,
        "superseded"
    );
}

/// An answer that never reached the main session reopens its ask, unless a newer ask came meanwhile: then it is
/// superseded, so the session still holds one open ask.
#[test]
fn a_lost_answer_to_an_ask_a_newer_one_followed_leaves_it_superseded() {
    let db = world();
    let first = raise_tool_ask(&db, KEY, "Lead", "call-1", "<p>q</p>", None, T0).unwrap();
    settle_ask(
        &db,
        first,
        AskState::Answered,
        Some("{}"),
        Some("user"),
        T0 + 1.0,
    )
    .unwrap();
    let second = raise_tool_ask(&db, KEY, "Lead", "call-2", "<p>q</p>", None, T0 + 2.0).unwrap();
    reopen_ask(&db, first).unwrap();
    let row = ask_of(&db, first).unwrap().unwrap();
    assert_eq!(
        (row.state, row.answer, row.answered_by),
        (AskState::Superseded, None, None)
    );
    assert_eq!(
        pending_asks(&db, &["Lead".to_owned()])
            .unwrap()
            .iter()
            .map(|r| r.id)
            .collect::<Vec<_>>(),
        [second]
    );
}

#[test]
fn a_moved_main_session_leaves_its_tool_asks_gone_and_a_restart_every_form_but_not_tool_asks() {
    let db = world();
    let tool = raise_tool_ask(&db, KEY, "Lead", "call-1", "<p>q</p>", None, T0).unwrap();
    keep_ask(&db, &form("Lead", 7, "native"), T0).unwrap();
    gone_asks(&db, T0 + 1.0, None).unwrap();
    assert_eq!(ask_of(&db, tool).unwrap().unwrap().state, AskState::Pending);
    assert_eq!(
        asks_by_request(&db, "native").unwrap()[0].state,
        AskState::Gone
    );
    gone_tool_asks(&db, "Lead").unwrap();
    assert_eq!(ask_of(&db, tool).unwrap().unwrap().state, AskState::Gone);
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

fn card_args(id: &str, title: &str, actions: bool) -> serde_json::Map<String, serde_json::Value> {
    let mut args = json!({"id": id, "title": title, "body": "<p>Look</p>"});
    if actions {
        args["actions"] = json!([
            {"id": "ship", "label": "Ship it", "default": true},
            {"id": "wait", "label": "Wait"}
        ]);
    }
    args.as_object().cloned().unwrap()
}

#[test]
fn the_main_sessions_card_with_buttons_is_kept_as_a_card_ask_and_lists_like_any_ask() {
    let db = world();
    let raised = raise_card(
        &db,
        "Lead",
        "call-1",
        &card_args("tasks", "Tasks v1", true),
        T0,
    )
    .unwrap();
    let id = raised.id.unwrap();
    let row = ask_of(&db, id).unwrap().unwrap();
    assert_eq!(
        (row.kind, row.state, row.request.as_str()),
        (AskKind::Card, AskState::Pending, "call-1")
    );
    assert_eq!(row.action_card(), Some(raised.card.clone()));
    let pending = pending_ask_json(&db, &["Lead".to_owned()]).unwrap();
    assert_eq!(pending[0].call.as_deref(), Some("call-1"));
    assert_eq!(
        pending[0].card.as_ref().map(|c| c.id.as_str()),
        Some("tasks")
    );
    assert!(
        pending[0]
            .html
            .contains("name=\"action\" value=\"ship\" checked"),
        "{}",
        pending[0].html
    );
    let record = AskRecord::from(row.clone());
    assert_eq!((record.kind, record.outcome), ("card", "open"));
    assert_eq!(AskLine::from(&row).excerpt, "Tasks v1");
    assert_eq!(
        raise_card(
            &db,
            "Lead",
            "call-1",
            &card_args("tasks", "Tasks v1", true),
            T0 + 1.0
        )
        .unwrap()
        .id,
        Some(id),
        "a retried call keeps its row"
    );
}

#[test]
fn a_card_raised_again_with_its_id_is_revised_in_place_and_other_ids_open_beside_it() {
    let db = world();
    let first = raise_card(
        &db,
        "Lead",
        "call-1",
        &card_args("tasks", "Tasks v1", true),
        T0,
    )
    .unwrap()
    .id;
    let other = raise_card(
        &db,
        "Lead",
        "call-2",
        &card_args("notes", "Notes", true),
        T0 + 1.0,
    )
    .unwrap()
    .id;
    let revised = raise_card(
        &db,
        "Lead",
        "call-3",
        &card_args("tasks", "Tasks v2", true),
        T0 + 2.0,
    )
    .unwrap()
    .id;
    assert_eq!(revised, first);
    assert_ne!(other, first);
    let open = pending_asks(&db, &["Lead".to_owned()]).unwrap();
    let titles: Vec<(String, String)> = open
        .iter()
        .map(|a| (a.request.clone(), a.action_card().unwrap().title))
        .collect();
    assert_eq!(
        titles,
        [
            ("call-3".to_owned(), "Tasks v2".to_owned()),
            ("call-2".to_owned(), "Notes".to_owned())
        ]
    );
    // A tool ask beside the cards supersedes none of them.
    raise_tool_ask(&db, KEY, "Lead", "call-4", "<p>q</p>", None, T0 + 3.0).unwrap();
    assert_eq!(pending_asks(&db, &["Lead".to_owned()]).unwrap().len(), 3);
    // A display-only revision closes the open card of its id: nothing to answer any more.
    let shown = raise_card(
        &db,
        "Lead",
        "call-5",
        &card_args("tasks", "Tasks shipped", false),
        T0 + 4.0,
    )
    .unwrap();
    assert_eq!(shown.id, None);
    assert_eq!(
        ask_of(&db, first.unwrap()).unwrap().unwrap().state,
        AskState::Superseded
    );
}

#[test]
fn a_worker_shows_display_only_cards_and_is_refused_buttons() {
    let db = world();
    let shown = raise_card(
        &db,
        "Ann",
        "call-1",
        &card_args("tasks", "Tasks", false),
        T0,
    )
    .unwrap();
    assert_eq!((shown.id, shown.card.title.as_str()), (None, "Tasks"));
    let refused = raise_card(&db, "Ann", "call-2", &card_args("tasks", "Tasks", true), T0)
        .unwrap_err()
        .message()
        .to_owned();
    assert!(
        refused.contains("only the main session asks Loup; mail your question to it"),
        "{refused}"
    );
    assert_eq!(
        pending_asks(&db, &["Ann".to_owned(), "Lead".to_owned()]).unwrap(),
        vec![]
    );
    let bad = raise_card(&db, "Lead", "call-3", &card_args("Bad Id", "t", true), T0)
        .unwrap_err()
        .message()
        .to_owned();
    assert!(
        bad.starts_with("the card is not shown: the id \"Bad Id\" is not kebab-case"),
        "{bad}"
    );
}

#[test]
fn a_cards_answer_names_the_button_the_note_and_a_dismissal_and_refuses_an_unknown_button() {
    let db = world();
    let raised = raise_card(
        &db,
        "Lead",
        "call-1",
        &card_args("tasks", "Tasks v1", true),
        T0,
    )
    .unwrap();
    let card = raised.card;
    let chose = |data: serde_json::Value| card_answer_text("call-1", &card, data.as_object());
    assert_eq!(
        chose(json!({"action": "ship"})).unwrap(),
        "[ask call-1] Card \"Tasks v1\": the user chose \"Ship it\" (ship)."
    );
    assert_eq!(
        chose(json!({"action": "wait", "note": "  after lunch  "})).unwrap(),
        "[ask call-1] Card \"Tasks v1\": the user chose \"Wait\" (wait).\nTheir note: after lunch"
    );
    assert_eq!(
        card_answer_text("call-1", &card, None).unwrap(),
        "[ask call-1] the user dismissed your card \"Tasks v1\" without choosing. Don't raise it again unless something changed."
    );
    assert!(chose(json!({"action": "drop"})).is_err());
    assert!(chose(json!({"action": "ship", "note": "x".repeat(4_001)})).is_err());
    let id = raised.id.unwrap();
    settle_ask(&db, id, AskState::Cancelled, None, Some("user"), T0 + 1.0).unwrap();
    assert_eq!(ask_of(&db, id).unwrap().unwrap().outcome(), "dismissed");
}

#[test]
fn a_card_whose_click_never_reached_the_main_session_is_open_again() {
    let db = world();
    let id = raise_card(
        &db,
        "Lead",
        "call-1",
        &card_args("tasks", "Tasks", true),
        T0,
    )
    .unwrap()
    .id
    .unwrap();
    raise_card(
        &db,
        "Lead",
        "call-2",
        &card_args("notes", "Notes", true),
        T0 + 1.0,
    )
    .unwrap();
    settle_ask(
        &db,
        id,
        AskState::Answered,
        Some(r#"{"action":"ship"}"#),
        Some("user"),
        T0 + 2.0,
    )
    .unwrap();
    reopen_ask(&db, id).unwrap();
    let row = ask_of(&db, id).unwrap().unwrap();
    assert_eq!(
        (row.state, row.answer),
        (AskState::Pending, None),
        "a card of another id is no newer card of its own"
    );
    gone_tool_asks(&db, "Lead").unwrap();
    assert_eq!(pending_asks(&db, &["Lead".to_owned()]).unwrap(), vec![]);
}

/// A session's tool ask is raised in its own workspace: another workspace's main session asks there, never here.
#[test]
fn a_tool_ask_is_raised_in_the_askers_own_workspace() {
    let db = world();
    init_workspace(&db, "/test/other", "Other", T0, &WorkspaceFields::default()).unwrap();
    let refused = raise_tool_ask(&db, KEY, "Other", "call-o", "<p>q</p>", None, T0).unwrap_err();
    assert!(
        refused
            .message()
            .starts_with("only a ticket's session or the main session asks the user"),
        "{}",
        refused.message()
    );
    assert!(raise_tool_ask(&db, "/test/other", "Other", "call-o", "<p>q</p>", None, T0).is_ok());
}

/// A worker's pending tool ask goes with its ticket: once the ticket closes, no answer reaches anyone working on it.
#[test]
fn a_workers_pending_tool_ask_is_gone_once_its_ticket_closes() {
    let db = world();
    hold(&db, "Ann", "fix-it");
    let id = raise_tool_ask(&db, KEY, "Ann", "call-a", "<p>q</p>", None, T0).unwrap();
    // Handed to another session before it closes: the ask its earlier holder raised for it goes all the same.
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
    let lead = raise_tool_ask(&db, KEY, "Lead", "call-l", "<p>q</p>", None, T0).unwrap();
    tickets::close(&db, KEY, "fix-it", "Lead", "done", T0 + 5.0).unwrap();
    assert_eq!(ask_of(&db, id).unwrap().unwrap().state, AskState::Gone);
    assert_eq!(ask_of(&db, lead).unwrap().unwrap().state, AskState::Pending);
}
