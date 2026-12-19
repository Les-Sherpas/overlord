//! Pins and `overlord id`: the TS `keepSourcePin` cases, the pin store's rules the TS CLI suite reaches through
//! `overlord pin`, and the which-id cases with their subject rows inserted directly (their writer is layer 10's) and
//! their pins added through the store; ids come from the workspace's sequence as TS's do. A to-do's id is Vigie's to
//! name (`vigie_ids`), and a pin's `todo:<id>` condition is checked and ended through Vigie (`vigie_pins`).

use std::collections::HashMap;

use crate::pins::{
    Due, KeptAction, PinChange, PinEnd, PinInput, PinKind, PrRead, Store, TodoReads, Until,
    UntilKind, end_due_with, parse_span, parse_until, pr_reads_due,
};
use crate::swarm::which_id::{IdKind, which_id};
use overlord_core::Error;
use overlord_core::levels::Level;
use overlord_db::ids::next_id;
use overlord_db::{Db, testdb};

const KEY: &str = "/test/r";
const T0: f64 = 1_800_000_000.0;
const SOURCE: &str = "upgrade";

fn world() -> Db {
    let db = testdb();
    db.conn()
        .execute(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?1, ?2, ?3)",
            rusqlite::params![KEY, T0, T0],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO sessions (workspace, name, profile, main, created_ts) VALUES (?1, 'Q', 'lead', 1, ?2)",
            rusqlite::params![KEY, T0],
        )
        .unwrap();
    db
}

fn want(text: &str, cmd: &str) -> PinInput {
    PinInput {
        title: text.into(),
        text: String::new(),
        links: Vec::new(),
        cmd: Some(cmd.into()),
        level: Level::Low,
        until: None,
        expires_in: None,
        doc: None,
    }
}

fn refusal<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    let e = result.unwrap_err();
    assert!(e.is_refusal(), "{e:?}");
    e.message().to_owned()
}

#[test]
fn keep_source_pin_adds_leaves_unchanged_edits_then_closes() {
    let db = world();
    let pins = Store::new(&db, KEY);
    let act = |now: f64, w: Option<&PinInput>| pins.keep_source_pin(SOURCE, now, w).unwrap().action;
    assert_eq!(act(T0, Some(&want("worth it", "a"))), KeptAction::Added);
    assert_eq!(
        act(T0 + 5.0, Some(&want("worth it", "a"))),
        KeptAction::Unchanged
    );
    assert_eq!(
        act(T0 + 10.0, Some(&want("worth it, 3 merges", "a"))),
        KeptAction::Edited
    );
    let open = pins.list(false).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].title, "worth it, 3 merges");
    assert_eq!(act(T0 + 20.0, None), KeptAction::Done);
    assert_eq!(pins.list(false).unwrap().len(), 0);
    assert_eq!(act(T0 + 30.0, None), KeptAction::None);
    assert_eq!(KeptAction::None.name(), "none");
}

#[test]
fn keep_source_pin_holds_one_open_pin_per_source_the_index_refusing_a_second() {
    let db = world();
    Store::new(&db, KEY)
        .keep_source_pin(SOURCE, T0, Some(&want("worth it", "a")))
        .unwrap();
    let second = db.conn().execute(
        "INSERT INTO pins (workspace, id, text, links, cmd, level, created_ts, updated_ts, source) VALUES (?, 'zz', 'x', '[]', NULL, 'LOW', ?, ?, ?)",
        rusqlite::params![KEY, T0, T0, SOURCE],
    );
    assert!(second.is_err());
}

#[test]
fn keep_source_pin_keeps_a_dismissed_advice_dismissed_until_it_changes() {
    let db = world();
    let pins = Store::new(&db, KEY);
    pins.keep_source_pin(SOURCE, T0, Some(&want("worth it", "a")))
        .unwrap();
    let open = pins.list(false).unwrap();
    pins.done(&open[0].id, T0 + 1.0).unwrap();
    let again = pins
        .keep_source_pin(SOURCE, T0 + 2.0, Some(&want("worth it", "a")))
        .unwrap();
    assert_eq!(
        (again.action, again.id.as_deref()),
        (KeptAction::Dismissed, Some(open[0].id.as_str()))
    );
    assert_eq!(pins.list(false).unwrap().len(), 0);
    let changed = pins
        .keep_source_pin(SOURCE, T0 + 3.0, Some(&want("worth it, 4 merges", "a")))
        .unwrap();
    assert_eq!(changed.action, KeptAction::Added);
    assert_eq!(pins.list(false).unwrap().len(), 1);
}

#[test]
fn the_mains_pin_add_leaves_source_null_so_it_never_takes_the_jobs_slot() {
    let db = world();
    let pins = Store::new(&db, KEY);
    pins.add(T0, &want("hers", "b")).unwrap();
    assert_eq!(
        pins.keep_source_pin(SOURCE, T0, Some(&want("worth it", "a")))
            .unwrap()
            .action,
        KeptAction::Added
    );
    assert_eq!(pins.list(false).unwrap().len(), 2);
    let nulls: i64 = db
        .conn()
        .query_row("SELECT COUNT(*) FROM pins WHERE source IS NULL", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(nulls, 1);
}

#[test]
fn a_pin_is_one_checked_line_with_http_links() {
    let db = world();
    let pins = Store::new(&db, KEY);
    let added = pins
        .add(
            T0,
            &PinInput {
                title: "  Jitsi room for Thursday ".into(),
                text: String::new(),
                links: vec![
                    "https://meet.jit.si/thursday".into(),
                    "http://docs.example/agenda".into(),
                ],
                cmd: Some("just jitsi-rotate".into()),
                level: Level::High,
                until: None,
                expires_in: None,
                doc: None,
            },
        )
        .unwrap();
    assert_eq!(
        serde_json::to_value(&added).unwrap(),
        serde_json::json!({
            "cmd": "just jitsi-rotate", "created": "2027-01-15T08:00:00Z", "done": null,
            "expires": "2027-01-16T08:00:00Z", "id": "B", "kind": "note",
            "level": "HIGH", "links": ["https://meet.jit.si/thursday", "http://docs.example/agenda"], "path": null,
            "source": null,
            "text": "", "title": "Jitsi room for Thursday", "until": null, "updated": "2027-01-15T08:00:00Z"
        })
    );
    let stored: String = db
        .conn()
        .query_row("SELECT links FROM pins WHERE id='B'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        stored,
        r#"["https://meet.jit.si/thursday","http://docs.example/agenda"]"#
    );
    let bad = |input: PinInput| refusal(pins.add(T0, &input));
    assert_eq!(
        bad(want(" ", "a")),
        "--title is required: one line of plain text, at most 80 characters"
    );
    assert_eq!(
        bad(want("two\nlines", "a")),
        "--title is one line: no newline; put the rest in --text"
    );
    // 80 UTF-16 units pass as a title; one more is refused.
    pins.add(T0, &want(&"x".repeat(80), "a")).unwrap();
    assert_eq!(
        bad(want(&"x".repeat(81), "a")),
        "--title is 81 characters, 80 at most; put the rest in --text"
    );
    assert_eq!(bad(want("ok", "a\rb")), "--cmd is one line: no newline");
    // A 1200 UTF-16 unit body passes; one more is refused, a character past the BMP counting two.
    let body = |text: String| PinInput {
        text,
        ..want("ok", "a")
    };
    pins.add(T0, &body("x".repeat(1200))).unwrap();
    assert_eq!(
        bad(body(format!("{}🔥", "x".repeat(1199)))),
        "--text is 1201 characters, 1200 at most for a note"
    );
    for link in ["meet.jit.si", "https://", "ftp://x", "https://a b"] {
        assert_eq!(
            bad(PinInput {
                links: vec![link.into()],
                ..want("ok", "a")
            }),
            format!("--link '{link}' is not an http(s) URL")
        );
    }
}

#[test]
fn a_note_body_is_optional_multi_line_markdown_and_a_document_has_a_one_line_title_only() {
    let db = world();
    let pins = Store::new(&db, KEY);
    let added = pins
        .add(
            T0,
            &PinInput {
                text: "  - why: the window closes\r\n- after: it ships\r\n".into(),
                ..want("Say go", "a")
            },
        )
        .unwrap();
    assert_eq!(added.title, "Say go");
    assert_eq!(added.text, "- why: the window closes\n- after: it ships");
    let edited = pins
        .edit(
            &added.id,
            T0 + 1.0,
            &PinChange {
                text: Some("**Go**\n\n1. run it\n2. wait".into()),
                ..PinChange::default()
            },
        )
        .unwrap();
    assert_eq!(edited.text, "**Go**\n\n1. run it\n2. wait");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("r.md");
    std::fs::write(&path, "# R").unwrap();
    let doc = |title: &str| PinInput {
        doc: Some(path.to_string_lossy().into_owned()),
        cmd: None,
        ..want(title, "a")
    };
    assert_eq!(
        refusal(pins.add(T0, &doc("two\nlines"))),
        "--title is one line: no newline; put the rest in --text"
    );
    assert_eq!(
        refusal(pins.add(
            T0,
            &PinInput {
                text: "a body".into(),
                ..doc("Review")
            }
        )),
        "a document has a title only: no --text"
    );
    let title = pins.add(T0, &doc("Review")).unwrap();
    assert_eq!((title.title.as_str(), title.text.as_str()), ("Review", ""));
    assert_eq!(
        refusal(pins.edit(
            &title.id,
            T0 + 1.0,
            &PinChange {
                title: Some("Re\nview".into()),
                ..PinChange::default()
            }
        )),
        "--title is one line: no newline; put the rest in --text"
    );
    assert_eq!(
        refusal(pins.edit(
            &title.id,
            T0 + 1.0,
            &PinChange {
                text: Some("a body".into()),
                ..PinChange::default()
            }
        )),
        "a document has a title only: no --text"
    );
}

#[test]
fn edit_and_done_rewrite_open_pins_only() {
    let db = world();
    let pins = Store::new(&db, KEY);
    let id = pins.add(T0, &want("first", "a")).unwrap().id;
    let edited = pins
        .edit(
            &id,
            T0 + 5.0,
            &PinChange {
                cmd: Some(None),
                links: Some(vec!["https://x.example".into()]),
                ..PinChange::default()
            },
        )
        .unwrap();
    assert_eq!(
        (
            edited.cmd,
            edited.links,
            edited.title.as_str(),
            edited.updated.as_deref()
        ),
        (
            None,
            vec!["https://x.example".to_owned()],
            "first",
            Some("2027-01-15T08:00:05Z")
        )
    );
    let level = pins
        .edit(
            &id,
            T0 + 6.0,
            &PinChange {
                level: Some(Level::Critical),
                title: Some("second".into()),
                ..PinChange::default()
            },
        )
        .unwrap();
    assert_eq!(
        (level.level, level.title.as_str()),
        (Level::Critical, "second")
    );
    assert_eq!(
        refusal(pins.edit(
            &id,
            T0,
            &PinChange {
                title: Some("\n".into()),
                ..PinChange::default()
            }
        )),
        "--title is required: one line of plain text, at most 80 characters"
    );
    let done = pins.done(&id, T0 + 7.0).unwrap();
    assert_eq!(done.done.as_deref(), Some("2027-01-15T08:00:07Z"));
    assert_eq!(
        refusal(pins.done(&id, T0 + 8.0)),
        format!("pin {id} is already done")
    );
    assert_eq!(
        refusal(pins.edit(&id, T0, &PinChange::default())),
        format!("pin {id} is done")
    );
}

#[test]
fn the_list_puts_the_most_urgent_first_then_the_newest_and_done_ones_only_with_all() {
    let db = world();
    let pins = Store::new(&db, KEY);
    let level = |text: &str, level: Level| PinInput {
        level,
        ..want(text, "a")
    };
    pins.add(T0, &level("low old", Level::Low)).unwrap();
    pins.add(T0 + 1.0, &level("low new", Level::Low)).unwrap();
    let high = pins.add(T0, &level("high", Level::High)).unwrap();
    pins.add(T0, &level("none", Level::None)).unwrap();
    let texts = |all: bool| -> Vec<String> {
        pins.list(all)
            .unwrap()
            .into_iter()
            .map(|p| p.title)
            .collect()
    };
    assert_eq!(texts(false), ["high", "low new", "low old", "none"]);
    pins.done(&high.id, T0).unwrap();
    assert_eq!(texts(false), ["low new", "low old", "none"]);
    assert_eq!(texts(true), ["high", "low new", "low old", "none"]);
}

/// The TS fixture's workspace, then rows with ids drawn from the sequence as their writers draw them.
fn id_world() -> Db {
    let db = testdb();
    db.conn()
        .execute(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?1, ?2, ?3)",
            rusqlite::params![KEY, T0, T0],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO sessions (workspace, name, profile, main, created_ts) VALUES (?1, 'Lead', 'lead', 1, ?2)",
            rusqlite::params![KEY, T0],
        )
        .unwrap();
    db
}

fn fresh(db: &Db) -> String {
    db.tx(|_| next_id(db, KEY)).unwrap()
}

fn subject(db: &Db, slug: &str, title: &str) -> String {
    let id = fresh(db);
    db.conn()
        .execute(
            "INSERT INTO subjects (workspace, slug, title, created_ts, id) VALUES (?, ?, ?, ?, ?)",
            rusqlite::params![KEY, slug, title, T0, id],
        )
        .unwrap();
    id
}

#[test]
fn a_new_id_of_each_kind_is_one_hit_with_its_title() {
    let db = id_world();
    assert_eq!(subject(&db, "m1", "Ticket"), "B");
    let hits = which_id(&db, KEY, "B").unwrap();
    assert_eq!(
        serde_json::to_string(&hits).unwrap(),
        r#"[{"kind":"subject","id":"B","key":"m1","old_id":null,"title":"Ticket"}]"#
    );
    let pin = Store::new(&db, KEY).add(T0, &want("A pin", "a")).unwrap();
    let f = &which_id(&db, KEY, &pin.id).unwrap()[0];
    assert_eq!((f.kind, f.title.as_str()), (IdKind::Pin, "A pin"));
    assert_eq!(f.key, pin.id);
}

#[test]
fn a_card_id_names_the_card_its_task_and_session_open_or_ended() {
    use crate::store::blockers::{self, BlockerKind, NewBlocker};
    let db = id_world();
    subject(&db, "m1", "Ticket");
    db.conn()
        .execute(
            "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES (?1, 'Ann', 'worker', ?2)",
            rusqlite::params![KEY, T0],
        )
        .unwrap();
    db.conn()
        .execute("UPDATE subjects SET session='Ann' WHERE slug='m1'", [])
        .unwrap();
    let card = NewBlocker {
        slug: "m1",
        kind: BlockerKind::Parked,
        name: "parked",
        target: None,
        prose: "Loup says go",
        detail: None,
        owner: Some("user"),
        raised_by: "Ann",
        next_ts: None,
        every_s: None,
    };
    let (n, _) = blockers::raise(&db, KEY, &card, T0).unwrap();
    let id = format!("B{n}");
    let hits = which_id(&db, KEY, &id).unwrap();
    let card_hit = hits.iter().find(|h| h.kind == IdKind::Card).unwrap();
    assert_eq!(
        (
            card_hit.key.as_str(),
            card_hit.title.as_str(),
            card_hit.session.as_deref(),
            card_hit.state.as_deref()
        ),
        ("m1", "Loup says go", Some("Ann"), Some("open"))
    );
    blockers::clear(&db, KEY, n, "user", "cleared", T0 + 1.0).unwrap();
    let hits = which_id(&db, KEY, &id).unwrap();
    let ended = hits.iter().find(|h| h.kind == IdKind::Card).unwrap();
    assert_eq!(ended.state.as_deref(), Some("cleared"));
    assert_eq!(
        refusal(which_id(&db, KEY, "B999")),
        "no id 'B999' in workspace '/test/r'"
    );
    subject(&db, "m2", "Other");
    let dep = crate::store::task_deps::declare(&db, KEY, "m1", "m2", "needs its schema", "Ann", T0)
        .unwrap();
    let link = &which_id(&db, KEY, &format!("B{}", dep.card_id)).unwrap()[0];
    assert_eq!(
        (
            link.kind,
            link.key.as_str(),
            link.title.as_str(),
            link.session.as_deref()
        ),
        (
            IdKind::Link,
            "m1",
            "Waits on m2: needs its schema",
            Some("Ann")
        )
    );
}

#[test]
fn an_old_id_two_rows_share_names_both() {
    let db = id_world();
    subject(&db, "m1", "");
    let pin = Store::new(&db, KEY).add(T0, &want("A pin", "a")).unwrap();
    db.conn()
        .execute("UPDATE subjects SET old_id='3a0f'", [])
        .unwrap();
    db.conn()
        .execute("UPDATE pins SET old_id='3a0f'", [])
        .unwrap();
    let hits: Vec<(IdKind, String, Option<String>)> = which_id(&db, KEY, "3a0f")
        .unwrap()
        .into_iter()
        .map(|h| (h.kind, h.id, h.old_id))
        .collect();
    assert_eq!(
        hits,
        [
            (IdKind::Subject, "B".to_owned(), Some("3a0f".to_owned())),
            (IdKind::Pin, pin.id, Some("3a0f".to_owned())),
        ]
    );
}

#[test]
fn no_hit_refuses_naming_an_id_equal_but_for_case_from_the_tickets_or_the_pins() {
    let db = id_world();
    subject(&db, "m1", "Ticket");
    let pin = Store::new(&db, KEY).add(T0, &want("A pin", "a")).unwrap();
    assert!(refusal(which_id(&db, KEY, "b")).ends_with("did you mean B?"));
    let lower = pin.id.to_lowercase();
    assert!(refusal(which_id(&db, KEY, &lower)).ends_with(&format!("did you mean {}?", pin.id)));
    assert_eq!(
        refusal(which_id(&db, KEY, "zz")),
        "no id 'zz' in workspace '/test/r'"
    );
}

#[test]
fn the_id_of_a_todo_names_nothing_here_since_vigie_holds_them() {
    let db = id_world();
    subject(&db, "m1", "Ticket");
    assert_eq!(
        refusal(which_id(&db, KEY, "todo:B")),
        "no id 'todo:B' in workspace '/test/r'"
    );
}

/// A note `text` ending on `until`, expiring after `expires_in` seconds.
fn note(text: &str, until: Option<Until>, expires_in: Option<i64>) -> PinInput {
    PinInput {
        title: text.into(),
        text: String::new(),
        links: Vec::new(),
        cmd: None,
        level: Level::Low,
        until,
        expires_in,
        doc: None,
    }
}

fn ended(db: &Db, now: f64, reads: &HashMap<String, Option<bool>>) -> Vec<(String, String)> {
    end_due_with(db, KEY, now, reads, &TodoReads::new())
        .unwrap()
        .into_iter()
        .map(|Due { id, why }| (id, why))
        .collect()
}

fn none() -> HashMap<String, Option<bool>> {
    HashMap::new()
}

#[test]
fn a_note_without_a_condition_expires_after_a_day() {
    let db = world();
    let pins = Store::new(&db, KEY);
    let pin = pins.add(T0, &note("x", None, None)).unwrap();
    assert_eq!(pin.expires.as_deref(), Some("2027-01-16T08:00:00Z"));
    assert_eq!(
        (pin.kind, pin.until, pin.source),
        (PinKind::Note, None, None)
    );
    assert_eq!(ended(&db, T0 + 86_399.0, &none()), []);
    assert_eq!(
        ended(&db, T0 + 86_400.0, &none()),
        [(pin.id, "expired".to_owned())]
    );
    assert_eq!(pins.list(false).unwrap(), []);
}

#[test]
fn a_note_with_a_condition_has_no_expiry_unless_given() {
    let db = world();
    subject(&db, "t1", "");
    let pins = Store::new(&db, KEY);
    let ticket = || Some(Until::Ticket("t1".into()));
    let open = pins.add(T0, &note("x", ticket(), None)).unwrap();
    assert_eq!(open.expires, None);
    assert_eq!(
        serde_json::to_value(&open.until).unwrap(),
        serde_json::json!({ "kind": "ticket", "ref": "t1" })
    );
    let timed = pins.add(T0, &note("y", ticket(), Some(3_600))).unwrap();
    assert_eq!(timed.expires.as_deref(), Some("2027-01-15T09:00:00Z"));
    let dropped = pins
        .edit(
            &open.id,
            T0 + 60.0,
            &PinChange {
                until: Some(None),
                ..PinChange::default()
            },
        )
        .unwrap();
    assert_eq!(
        (dropped.until, dropped.expires.as_deref()),
        (None, Some("2027-01-16T08:01:00Z"))
    );
    let renewed = pins
        .edit(
            &timed.id,
            T0 + 60.0,
            &PinChange {
                expires_in: Some(7_200),
                ..PinChange::default()
            },
        )
        .unwrap();
    assert_eq!(renewed.expires.as_deref(), Some("2027-01-15T10:01:00Z"));
    assert_eq!(
        refusal(pins.add(T0, &note("z", Some(Until::Ticket("nope".into())), None))),
        "no subject 'nope' in workspace '/test/r'"
    );
}

#[test]
fn a_ticket_condition_ends_the_pin_once_closed() {
    let db = world();
    subject(&db, "t1", "");
    let pin = Store::new(&db, KEY)
        .add(T0, &note("x", Some(Until::Ticket("t1".into())), None))
        .unwrap();
    assert_eq!(ended(&db, T0 + 1.0, &none()), []);
    db.conn()
        .execute(
            "UPDATE subjects SET closed_ts=? WHERE slug='t1'",
            [T0 + 2.0],
        )
        .unwrap();
    assert_eq!(
        ended(&db, T0 + 3.0, &none()),
        [(pin.id, "ticket closed".to_owned())]
    );
}

#[test]
fn a_todo_condition_is_kept_as_given_and_ends_the_pin_once_vigie_says_the_todo_is_closed() {
    let db = world();
    let pins = Store::new(&db, KEY);
    let pin = pins
        .add(T0, &note("x", Some(Until::Todo("ab12".into())), None))
        .unwrap();
    assert_eq!(pin.until.map(|u| u.reference), Some("ab12".to_owned()));
    let said = |closed: &[(&str, bool)]| -> Vec<(String, String)> {
        let reads: TodoReads = closed
            .iter()
            .map(|(id, c)| ((*id).to_owned(), *c))
            .collect();
        end_due_with(&db, KEY, T0 + 3.0, &none(), &reads)
            .unwrap()
            .into_iter()
            .map(|Due { id, why }| (id, why))
            .collect()
    };
    assert_eq!(
        said(&[]),
        [],
        "a to-do Vigie said nothing of leaves the pin"
    );
    assert_eq!(said(&[("ab12", false)]), []);
    assert_eq!(said(&[("zz", true)]), []);
    assert_eq!(
        said(&[("ab12", true)]),
        [(pin.id, "todo closed".to_owned())]
    );
}

#[test]
fn a_pr_condition_reads_the_queue_then_github_every_five_minutes() {
    let db = world();
    let pr = || {
        Some(Until::Pr {
            repo: "Les-Sherpas/overlord".into(),
            number: 687,
        })
    };
    let pin = Store::new(&db, KEY)
        .add(T0, &note("x", pr(), None))
        .unwrap();
    let read = PrRead {
        id: pin.id.clone(),
        repo: "Les-Sherpas/overlord".into(),
        number: 687,
    };
    assert_eq!(
        pr_reads_due(&db, KEY, T0).unwrap(),
        std::slice::from_ref(&read)
    );
    let open = HashMap::from([(pin.id.clone(), Some(false))]);
    assert_eq!(ended(&db, T0, &open), []);
    assert_eq!(pr_reads_due(&db, KEY, T0 + 299.0).unwrap(), []);
    assert_eq!(pr_reads_due(&db, KEY, T0 + 300.0).unwrap(), [read]);
    let merged = HashMap::from([(pin.id.clone(), Some(true))]);
    assert_eq!(
        ended(&db, T0 + 300.0, &merged),
        [(pin.id, "pull request done".to_owned())]
    );

    let queued = Store::new(&db, KEY)
        .add(T0, &note("y", pr(), None))
        .unwrap();
    // A slot is a ticket's work (`merge_slot` names it): the ticket the queued pull request belongs to.
    subject(&db, "s", "");
    db.conn()
        .execute(
            // The column holds the slug as the code writes it (lowercased, step 95); the pin names it mixed case, so
            // this still proves the read matches case-insensitively.
            "INSERT INTO merge_slot (workspace, slot_no, repo, base, pr, slug, session, head_sha, state, ordered_ts, updated_ts)
             VALUES (?, 1, 'les-sherpas/overlord', 'main', 687, 's', 'Ann', 'h', 'merged', ?, ?)",
            rusqlite::params![KEY, T0, T0],
        )
        .unwrap();
    assert_eq!(pr_reads_due(&db, KEY, T0 + 1.0).unwrap(), []);
    assert_eq!(
        ended(&db, T0 + 1.0, &none()),
        [(queued.id, "pull request done".to_owned())]
    );
}

#[test]
fn a_pr_condition_without_an_expiry_lives_thirty_days_at_most() {
    let db = world();
    let pins = Store::new(&db, KEY);
    let pr = || {
        Some(Until::Pr {
            repo: "Les-Sherpas/overlord".into(),
            number: 99_999,
        })
    };
    let pin = pins.add(T0, &note("x", pr(), None)).unwrap();
    let unread = HashMap::from([(pin.id.clone(), None)]);
    assert_eq!(ended(&db, T0 + 30.0 * 86_400.0 - 1.0, &unread), []);
    assert_eq!(
        ended(&db, T0 + 30.0 * 86_400.0, &unread),
        [(pin.id, "expired".to_owned())]
    );
    let given = pins.add(T0, &note("y", pr(), Some(3_600))).unwrap();
    assert_eq!(given.expires.as_deref(), Some("2027-01-15T09:00:00Z"));
}

#[test]
fn editing_a_note_onto_a_pull_request_gives_it_thirty_days_unless_it_already_expires() {
    let db = world();
    subject(&db, "t1", "");
    let pins = Store::new(&db, KEY);
    let pr = || Until::Pr {
        repo: "Les-Sherpas/overlord".into(),
        number: 99_999,
    };
    let ticket = || Until::Ticket("t1".into());
    let onto = |id: &str, until: Until| {
        pins.edit(
            id,
            T0 + 60.0,
            &PinChange {
                until: Some(Some(until)),
                ..PinChange::default()
            },
        )
        .unwrap()
    };
    // A note with a condition and no expiry, moved onto a pull request, gets the pull request's 30 days from now.
    let thirty_days = pins
        .add(T0 + 60.0, &note("a", Some(pr()), None))
        .unwrap()
        .expires;
    assert!(thirty_days.is_some());
    let held = pins.add(T0, &note("b", Some(ticket()), None)).unwrap();
    let moved = onto(&held.id, pr());
    assert_eq!(moved.expires, thirty_days);
    assert_eq!(moved.until.map(|u| u.kind), Some(UntilKind::Pr));
    // One that already expires keeps its expiry, whatever it is moved onto.
    let timed = pins
        .add(T0, &note("c", Some(ticket()), Some(3_600)))
        .unwrap();
    assert_eq!(onto(&timed.id, pr()).expires, timed.expires);
    let aging = pins.add(T0, &note("d", Some(pr()), None)).unwrap();
    assert_eq!(onto(&aging.id, ticket()).expires, aging.expires);
    // Moved onto a ticket, a note with no expiry stays without one.
    let open = pins.add(T0, &note("e", Some(ticket()), None)).unwrap();
    assert_eq!(onto(&open.id, ticket()).expires, None);
}

#[test]
fn a_ticket_deleted_under_its_pin_ends_it() {
    let db = world();
    subject(&db, "t1", "");
    let pins = Store::new(&db, KEY);
    let by_ticket = pins
        .add(T0, &note("x", Some(Until::Ticket("t1".into())), None))
        .unwrap();
    assert_eq!(ended(&db, T0 + 1.0, &none()), []);
    db.conn()
        .execute("DELETE FROM subjects WHERE slug='t1'", [])
        .unwrap();
    assert_eq!(
        ended(&db, T0 + 2.0, &none()),
        [(by_ticket.id, "ticket closed".to_owned())]
    );
}

#[test]
fn a_pin_the_pass_ended_is_neither_rewritten_nor_marked_done_again() {
    let db = world();
    let pins = Store::new(&db, KEY);
    let pin = pins.add(T0, &note("x", None, Some(60))).unwrap();
    assert_eq!(
        ended(&db, T0 + 60.0, &none()),
        [(pin.id.clone(), "expired".to_owned())]
    );
    let renew = PinChange {
        expires_in: Some(3_600),
        ..PinChange::default()
    };
    assert_eq!(
        refusal(pins.edit(&pin.id, T0 + 61.0, &renew)),
        format!("pin {} is done", pin.id)
    );
    assert_eq!(
        refusal(pins.done(&pin.id, T0 + 62.0)),
        format!("pin {} is already done", pin.id)
    );
    let kept = pins.list(true).unwrap();
    assert_eq!(kept[0].done.as_deref(), Some("2027-01-15T08:01:00Z"));
}

#[test]
fn a_document_pin_ends_when_its_file_goes_and_a_newer_one_replaces_it() {
    let db = world();
    let pins = Store::new(&db, KEY);
    let dir = tempfile::tempdir().unwrap();
    let doc = |name: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, "# Review").unwrap();
        PinInput {
            doc: Some(path.to_string_lossy().into_owned()),
            ..note("Review", None, None)
        }
    };
    let first = pins.add(T0, &doc("a.md")).unwrap();
    assert_eq!(
        (first.kind, first.expires.as_deref()),
        (PinKind::Doc, Some("2027-01-22T08:00:00Z"))
    );
    assert!(first.path.is_some_and(|p| p.ends_with("a.md")));
    let second = pins.add(T0 + 1.0, &doc("b.md")).unwrap();
    let open: Vec<String> = pins
        .list(false)
        .unwrap()
        .into_iter()
        .map(|p| p.id)
        .collect();
    assert_eq!(open, std::slice::from_ref(&second.id));
    assert_eq!(
        refusal(pins.add(
            T0,
            &PinInput {
                cmd: Some("open it".into()),
                ..doc("c.md")
            }
        )),
        "a document pin has no command"
    );
    assert_eq!(
        refusal(pins.edit(
            &second.id,
            T0 + 2.0,
            &PinChange {
                cmd: Some(Some("open it".into())),
                ..PinChange::default()
            }
        )),
        format!("pin {} is a document: pin it again instead", second.id)
    );
    std::fs::remove_file(dir.path().join("b.md")).unwrap();
    assert_eq!(
        ended(&db, T0 + 3.0, &none()),
        [(second.id, "file gone".to_owned())]
    );
}

#[test]
fn parse_until_and_parse_span_refuse_what_they_cannot_read() {
    assert_eq!(
        parse_until("pr:a/b#7").unwrap(),
        Until::Pr {
            repo: "a/b".into(),
            number: 7
        }
    );
    assert_eq!(
        parse_until("ticket:t1").unwrap(),
        Until::Ticket("t1".into())
    );
    assert_eq!(parse_until("todo:B").unwrap(), Until::Todo("B".into()));
    for bad in [
        "pr:a#7",
        "pr:a/b#",
        "pr:a/b#0",
        "pr:a/b/c#7",
        "ticket:",
        "todo:",
        "issue:7",
        "t1",
    ] {
        assert_eq!(
            refusal(parse_until(bad)),
            "--until is pr:<owner>/<repo>#<n>, ticket:<slug> or todo:<id>",
            "{bad}"
        );
    }
    for (good, seconds) in [
        ("1m", 60),
        ("30m", 1_800),
        ("18h", 64_800),
        ("7d", 604_800),
        ("30d", 2_592_000),
    ] {
        assert_eq!(parse_span(good).unwrap(), seconds, "{good}");
    }
    for bad in ["0m", "31d", "5s", "h", "", "-1h", "1.5h", "m"] {
        assert_eq!(
            refusal(parse_span(bad)),
            "--expires is a duration like 30m, 18h or 7d, from 1m to 30d",
            "{bad}"
        );
    }
}

#[test]
fn a_job_pin_never_expires_and_is_never_ended() {
    let db = world();
    let pins = Store::new(&db, KEY);
    pins.keep_source_pin(SOURCE, T0, Some(&want("worth it", "a")))
        .unwrap();
    assert_eq!(ended(&db, T0 + 1e9, &none()), []);
    let open = &pins.list(false).unwrap()[0];
    assert_eq!(
        (
            open.source.as_deref(),
            open.expires.as_deref(),
            open.until.as_ref()
        ),
        (Some(SOURCE), None, None)
    );
}

#[test]
fn ending_never_overwrites_a_pin_done_meanwhile() {
    let db = world();
    let pins = Store::new(&db, KEY);
    let pin = pins.add(T0, &note("x", None, None)).unwrap();
    pins.done(&pin.id, T0 + 5.0).unwrap();
    assert_eq!(ended(&db, T0 + 1e6, &none()), []);
    assert_eq!(
        pins.list(true).unwrap()[0].done.as_deref(),
        Some("2027-01-15T08:00:05Z")
    );
}

#[test]
fn undone_opens_a_done_pin_again_with_its_condition_and_expiry_unless_open_or_expired() {
    let db = world();
    subject(&db, "t1", "");
    let pins = Store::new(&db, KEY);
    let pin = pins
        .add(
            T0,
            &note("x", Some(Until::Ticket("t1".into())), Some(3_600)),
        )
        .unwrap();
    assert_eq!(
        refusal(pins.undone(&pin.id, T0 + 1.0)),
        format!("pin {} is not done", pin.id)
    );
    pins.done(&pin.id, T0 + 5.0).unwrap();
    let back = pins.undone(&pin.id, T0 + 10.0).unwrap();
    assert_eq!(
        (
            back.done.as_deref(),
            back.expires.as_deref(),
            back.until.clone()
        ),
        (None, pin.expires.as_deref(), pin.until.clone())
    );
    assert_eq!(pins.list(false).unwrap(), [back]);
    pins.done(&pin.id, T0 + 20.0).unwrap();
    assert_eq!(
        refusal(pins.undone(&pin.id, T0 + 3_600.0)),
        format!("pin {} has expired: pin it again", pin.id)
    );
}

#[test]
fn undone_never_opens_a_second_pin_of_a_job_or_a_document_pinned_again() {
    let db = world();
    let pins = Store::new(&db, KEY);
    let job = pins
        .keep_source_pin(SOURCE, T0, Some(&want("worth it", "a")))
        .unwrap()
        .id
        .unwrap();
    pins.done(&job, T0 + 1.0).unwrap();
    let newer = pins
        .keep_source_pin(SOURCE, T0 + 2.0, Some(&want("worth it, 3 merges", "a")))
        .unwrap()
        .id
        .unwrap();
    assert_eq!(
        refusal(pins.undone(&job, T0 + 3.0)),
        format!("pin {job}: its job holds {newer} open")
    );

    let dir = tempfile::tempdir().unwrap();
    let doc = |name: &str, title: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, format!("# {title}")).unwrap();
        PinInput {
            doc: Some(path.to_string_lossy().into_owned()),
            ..note(title, None, None)
        }
    };
    let first = pins.add(T0, &doc("a.md", "Review")).unwrap();
    let second = pins.add(T0 + 1.0, &doc("b.md", "Review")).unwrap();
    assert_eq!(
        refusal(pins.undone(&first.id, T0 + 2.0)),
        format!("pin {}: {} pins the same document", first.id, second.id)
    );
    let copy = pins.add(T0 + 3.0, &doc("c.md", "Plan")).unwrap();
    pins.done(&copy.id, T0 + 4.0).unwrap();
    std::fs::copy(dir.path().join("c.md"), dir.path().join("d.md")).unwrap();
    let renamed = pins
        .add(
            T0 + 5.0,
            &PinInput {
                doc: Some(dir.path().join("d.md").to_string_lossy().into_owned()),
                ..note("Plan, renamed", None, None)
            },
        )
        .unwrap();
    assert_eq!(
        refusal(pins.undone(&copy.id, T0 + 6.0)),
        format!("pin {}: {} pins the same document", copy.id, renamed.id)
    );
    pins.done(&renamed.id, T0 + 7.0).unwrap();
    assert!(pins.undone(&copy.id, T0 + 8.0).unwrap().done.is_none());
}

/// The open ticket `slug`, its worktree at `worktree`.
fn open_ticket(db: &Db, slug: &str, worktree: Option<&str>) {
    subject(db, slug, "");
    db.conn()
        .execute(
            "UPDATE subjects SET worktree=? WHERE workspace=? AND slug=?",
            rusqlite::params![worktree, KEY, slug],
        )
        .unwrap();
}

/// `repo#pr`, a pull request of ticket `slug` GitHub said is `state`. A link is a ticket's work (`task_links` names
/// it), so the ticket is opened first when the fixture does not hold it already.
fn ticket_pr(db: &Db, slug: &str, repo: &str, pr: i64, state: &str) {
    db.conn()
        .execute(
            "INSERT OR IGNORE INTO subjects (workspace, slug, title, created_ts) VALUES (?, ?, '', ?)",
            rusqlite::params![KEY, slug, T0],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO task_links (workspace, slug, repo, pr, state, branch, how, seen_ts)
             VALUES (?, ?, ?, ?, ?, 'feat/x', 'branch', ?)",
            rusqlite::params![KEY, slug, repo, pr, state, T0],
        )
        .unwrap();
}

fn until_of(pin: &crate::pins::PinView) -> Option<String> {
    pin.until
        .as_ref()
        .map(|u| format!("{}:{}", u.kind.as_str(), u.reference))
}

#[test]
fn a_pin_that_names_no_condition_takes_the_pull_request_or_ticket_it_links_or_cites() {
    let db = world();
    let pins = Store::new(&db, KEY);
    open_ticket(&db, "fix-login", None);
    open_ticket(&db, "board-sync", None);
    subject(&db, "old-work", "");
    db.conn()
        .execute(
            "UPDATE subjects SET closed_ts=? WHERE slug='old-work'",
            [T0],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO artifacts (workspace, id, session, slug, file, title, lavish_key, state, created_ts, updated_ts)
             VALUES (?, 'art-a1', 'Ann', 'fix-login', '/x/index.html', 'Login', 'k', 'open', ?, ?)",
            rusqlite::params![KEY, T0, T0],
        )
        .unwrap();
    let add = |title: &str, text: &str, links: &[&str]| {
        pins.add(
            T0,
            &PinInput {
                text: text.into(),
                links: links.iter().map(|l| (*l).to_owned()).collect(),
                ..note(title, None, None)
            },
        )
        .unwrap()
    };
    let linked = add(
        "Merge it",
        "",
        &["https://github.com/Les-Sherpas/overlord/pull/12/files"],
    );
    assert_eq!(
        until_of(&linked).as_deref(),
        Some("pr:Les-Sherpas/overlord#12")
    );
    assert_eq!(
        linked.expires.as_deref(),
        Some("2027-02-14T08:00:00Z"),
        "a pull request's 30 days"
    );
    let cited = add("Review it", "- see (acme/app#7).", &[]);
    assert_eq!(until_of(&cited).as_deref(), Some("pr:acme/app#7"));
    let artifact = add(
        "Decide",
        "",
        &["http://localhost:7380/sessions/Ann?artifact=art-a1"],
    );
    assert_eq!(until_of(&artifact).as_deref(), Some("ticket:fix-login"));
    assert_eq!(artifact.expires, None);
    let task = add(
        "Look",
        "",
        &["http://localhost:7380/tasks?view=x&task=board-sync"],
    );
    assert_eq!(until_of(&task).as_deref(), Some("ticket:board-sync"));
    let slug = add("After board-sync: run the job", "", &[]);
    assert_eq!(until_of(&slug).as_deref(), Some("ticket:board-sync"));
    let two = add(
        "Both",
        "",
        &[
            "https://github.com/o/r/pull/1",
            "https://github.com/o/r/pull/2",
        ],
    );
    assert_eq!(
        (until_of(&two), two.expires.as_deref()),
        (None, Some("2027-01-16T08:00:00Z"))
    );
    ticket_pr(&db, "fix-login", "o/r", 3, "merged");
    let settled = add(
        "fix-login follow-up",
        "",
        &["https://github.com/o/r/pull/3"],
    );
    assert_eq!(
        until_of(&settled).as_deref(),
        Some("ticket:fix-login"),
        "a merged pull request never ends a new note"
    );
    let closed = add("ticket:old-work", "", &["https://slack.com/archives/C1/p1"]);
    assert_eq!(until_of(&closed), None);
    let given = pins
        .add(
            T0,
            &PinInput {
                links: vec!["https://github.com/o/r/pull/9".into()],
                ..note("Given", Some(Until::Ticket("fix-login".into())), None)
            },
        )
        .unwrap();
    assert_eq!(until_of(&given).as_deref(), Some("ticket:fix-login"));
}

#[test]
fn a_document_in_an_open_tickets_worktree_ends_with_that_ticket() {
    let db = world();
    let pins = Store::new(&db, KEY);
    let tree = tempfile::tempdir().unwrap();
    let tree_path = tree.path().to_string_lossy().into_owned();
    open_ticket(&db, "gtm-study", Some(&tree_path));
    let file = tree.path().join("docs/reports/study.md");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "# Study").unwrap();
    let doc = pins
        .add(
            T0,
            &PinInput {
                doc: Some(file.to_string_lossy().into_owned()),
                ..note("Study", None, None)
            },
        )
        .unwrap();
    assert_eq!(until_of(&doc).as_deref(), Some("ticket:gtm-study"));
    db.conn()
        .execute(
            "UPDATE subjects SET closed_ts=? WHERE slug='gtm-study'",
            [T0 + 5.0],
        )
        .unwrap();
    assert_eq!(pins.open_now(T0 + 6.0).unwrap(), []);
    assert_eq!(
        ended(&db, T0 + 6.0, &none()),
        [(doc.id.clone(), "ticket closed".to_owned())]
    );
    let listed = pins.ended_since(T0 + 6.0, 86_400.0, 10).unwrap();
    assert_eq!(
        (listed[0].pin.id.as_str(), listed[0].ended.as_str()),
        (doc.id.as_str(), "ticket")
    );
}

#[test]
fn the_open_list_leaves_out_at_once_a_pin_whose_end_holds_and_the_pass_then_marks_it() {
    let db = world();
    let pins = Store::new(&db, KEY);
    open_ticket(&db, "t-one", None);
    let expiring = pins.add(T0, &note("expiring", None, Some(60))).unwrap();
    let on_ticket = pins
        .add(
            T0,
            &note("on ticket", Some(Until::Ticket("t-one".into())), None),
        )
        .unwrap();
    let on_pr = pins
        .add(
            T0,
            &note(
                "on pr",
                Some(Until::Pr {
                    repo: "Les-Sherpas/overlord".into(),
                    number: 50,
                }),
                None,
            ),
        )
        .unwrap();
    let kept = pins.add(T0, &note("kept", None, None)).unwrap();
    pins.keep_source_pin(SOURCE, T0, Some(&want("job", "a")))
        .unwrap();
    let open = |now: f64| -> Vec<String> {
        pins.open_now(now)
            .unwrap()
            .into_iter()
            .map(|p| p.title)
            .collect()
    };
    assert_eq!(open(T0 + 1.0).len(), 5);
    db.conn()
        .execute(
            "UPDATE subjects SET closed_ts=? WHERE slug='t-one'",
            [T0 + 2.0],
        )
        .unwrap();
    ticket_pr(&db, "t-one", "les-sherpas/overlord", 50, "merged");

    assert_eq!(open(T0 + 60.0), ["job", "kept"]);
    assert_eq!(
        pins.list(false).unwrap().len(),
        5,
        "the rows stay open until the pass"
    );
    assert_eq!(
        pr_reads_due(&db, KEY, T0 + 60.0).unwrap(),
        [],
        "no GitHub read for a pull request a ticket read"
    );
    let mut why = ended(&db, T0 + 60.0, &none());
    why.sort();
    let mut want_why = vec![
        (expiring.id.clone(), "expired".to_owned()),
        (on_ticket.id.clone(), "ticket closed".to_owned()),
        (on_pr.id.clone(), "pull request done".to_owned()),
    ];
    want_why.sort();
    assert_eq!(why, want_why);
    pins.done(&kept.id, T0 + 61.0).unwrap();
    let reasons: Vec<(String, &str)> = pins
        .ended_since(T0 + 62.0, 86_400.0, 10)
        .unwrap()
        .into_iter()
        .map(|e| (e.pin.title, e.ended.as_str()))
        .collect();
    assert_eq!(
        reasons,
        [
            ("kept".to_owned(), "done"),
            ("on pr".to_owned(), "pr"),
            ("on ticket".to_owned(), "ticket"),
            ("expiring".to_owned(), "expired"),
        ],
        "the job's pin is not listed: its job holds it"
    );
}

#[test]
fn a_pin_on_a_todo_leaves_the_open_list_once_the_todo_closes() {
    let db = world();
    let pins = Store::new(&db, KEY);
    let pin = pins
        .add(T0, &note("x", Some(Until::Todo("ab12".into())), None))
        .unwrap();
    assert_eq!(pins.open_now(T0 + 1.0).unwrap().len(), 1);
    let closed = crate::pins::end_todo(db.conn(), "ab12", T0 + 2.0).unwrap();
    assert_eq!(closed, [(KEY.to_owned(), pin.id)]);
    assert_eq!(pins.open_now(T0 + 3.0).unwrap(), []);
    assert_eq!(
        pins.ended_since(T0 + 3.0, 86_400.0, 10).unwrap()[0]
            .ended
            .as_str(),
        "todo"
    );
}

#[test]
fn the_done_list_says_why_each_pin_ended_as_it_ended_not_as_things_stand_now() {
    let db = world();
    let pins = Store::new(&db, KEY);
    let pr = |n: i64| {
        Some(Until::Pr {
            repo: "o/r".into(),
            number: n,
        })
    };
    let read_merged = pins.add(T0, &note("read merged", pr(1), None)).unwrap();
    let marked = pins.add(T0, &note("marked", pr(2), None)).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.md");
    std::fs::write(&file, "# A").unwrap();
    let doc = || PinInput {
        doc: Some(file.to_string_lossy().into_owned()),
        ..note("Report", None, None)
    };
    let first = pins.add(T0, &doc()).unwrap();
    pins.add(T0 + 1.0, &doc()).unwrap();
    let github = HashMap::from([(read_merged.id.clone(), Some(true))]);
    assert_eq!(
        ended(&db, T0 + 2.0, &github),
        [(read_merged.id.clone(), "pull request done".to_owned())]
    );
    pins.done(&marked.id, T0 + 3.0).unwrap();
    ticket_pr(&db, "later", "o/r", 2, "merged");
    let why: HashMap<String, &str> = pins
        .ended_since(T0 + 4.0, 86_400.0, 10)
        .unwrap()
        .into_iter()
        .map(|e| (e.pin.id, e.ended.as_str()))
        .collect();
    assert_eq!(why[&read_merged.id], "pr", "GitHub's read, kept on the row");
    assert_eq!(
        why[&marked.id], "done",
        "marked done before its pull request merged"
    );
    assert_eq!(why[&first.id], "replaced");
    pins.undone(&marked.id, T0 + 5.0).unwrap();
    pins.done(&marked.id, T0 + 6.0).unwrap();
    assert_eq!(
        pins.ended_since(T0 + 6.0, 86_400.0, 1).unwrap()[0]
            .ended
            .as_str(),
        "done"
    );
}

#[test]
fn an_answered_or_dismissed_ask_leaves_the_main_sessions_open_questions() {
    use crate::lenses::questions::Question;
    use crate::store::asks::{AskState, pending_ask_json, raise_question, settle_ask};
    let ask = |id: &str, title: &str| -> Question {
        serde_json::from_value::<Question>(serde_json::json!({"id": id, "title": title, "context": [], "recommendation": null, "template": "done", "command": "true"})).unwrap()
    };
    let db = world();
    let a = raise_tool_ask(
        &db,
        KEY,
        "Q",
        "toolu_a",
        "<form><p>Ship?</p></form>",
        None,
        T0,
    )
    .unwrap();
    let pending = || pending_ask_json(&db, &["Q".to_owned()]).unwrap().len();
    assert_eq!(pending(), 1);
    settle_ask(
        &db,
        a,
        AskState::Answered,
        Some("{}"),
        Some("the user"),
        T0 + 1.0,
    )
    .unwrap();
    assert_eq!(pending(), 0);
    let b = raise_tool_ask(
        &db,
        KEY,
        "Q",
        "toolu_b",
        "<form><p>Name?</p></form>",
        None,
        T0,
    )
    .unwrap();
    assert_eq!(pending(), 1);
    settle_ask(
        &db,
        b,
        AskState::Cancelled,
        None,
        Some("the user"),
        T0 + 2.0,
    )
    .unwrap();
    assert_eq!(pending(), 0);
}

fn stored_end(db: &Db, id: &str) -> (String, Option<String>) {
    db.conn()
        .query_row(
            "SELECT kind, end_reason FROM pins WHERE workspace=?1 AND id=?2",
            [KEY, id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
}

#[test]
fn a_pin_end_stores_its_word_and_a_due_end_reads_as_its_phrase() {
    let ends = [
        PinEnd::Done,
        PinEnd::Expired,
        PinEnd::Ticket,
        PinEnd::Pr,
        PinEnd::Todo,
        PinEnd::File,
        PinEnd::Artifact,
        PinEnd::Replaced,
    ]
    .map(|end| (end.as_str(), end.due_why()));
    assert_eq!(
        ends,
        [
            ("done", "done"),
            ("expired", "expired"),
            ("ticket", "ticket closed"),
            ("pr", "pull request done"),
            ("todo", "todo closed"),
            ("file", "file gone"),
            ("artifact", "artifact"),
            ("replaced", "replaced"),
        ]
    );
    assert_eq!(
        (PinKind::Note.as_str(), PinKind::Doc.as_str()),
        ("note", "doc")
    );

    let db = world();
    let pins = Store::new(&db, KEY);
    let expiring = pins.add(T0, &note("x", None, None)).unwrap();
    let marked = pins.add(T0, &note("y", None, None)).unwrap();
    pins.done(&marked.id, T0 + 1.0).unwrap();
    assert_eq!(
        ended(&db, T0 + 86_400.0, &none()),
        [(expiring.id.clone(), "expired".to_owned())]
    );
    assert_eq!(
        stored_end(&db, &expiring.id),
        ("note".to_owned(), Some("expired".to_owned()))
    );
    assert_eq!(
        stored_end(&db, &marked.id),
        ("note".to_owned(), Some("done".to_owned()))
    );
}
