//! The records of who exists: the TS sessions tests (`sessionRecord`), the TS host-workspace tests (`hostWorkspace`; its
//! seed cases are layer 11's), the TS resolve tests' "workspace names" block, and the TS stored-config tests' scale-in
//! case (the minutes stored through `store_value`, which 05's `set_setting`
//! calls once it has checked the value). Plus the listing, retirement and pane-gone rules those tests reach only
//! through later layers' verbs, with `subjects` rows inserted directly.

use std::collections::BTreeMap;

use crate::profile::Profile;
use crate::store::sessions::live_standing;
use crate::store::sessions::{
    GONE_SECONDS, ListOptions, ListScope, NewSession, SCALE_IN_MINUTES, add_session, add_worker,
    find_session, list_sessions, live_session_file_of, main_name, pane_gone, read_session,
    record_pane_read, record_standing, retire_worker, session_file_of, session_load,
    set_session_file, workspace_of_main,
};
use crate::store::stored::{
    forget_value, is_stored, store_value, stored_choice, stored_int, stored_text,
    stored_with_prefix,
};
use crate::store::tokens::{TokenOwner, mint_session_token, token_owner};
use crate::store::workspaces::{
    WorkspaceFields, host_workspace, init_workspace, is_stopped, list_workspaces, read_workspace,
    rename_workspace, workspace_json, workspace_label,
};
use overlord_core::{Env, Error};
use overlord_db::{Db, testdb};

const KEY: &str = "/test/workspace";
const T0: f64 = 1_800_000_000.0;

/// Lead (pane p0), Ann (p1) and Bob (p2).
fn base_db() -> Db {
    let db = testdb();
    init_workspace(
        &db,
        KEY,
        "Lead",
        T0,
        &WorkspaceFields {
            pane: Some("p0"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    for (name, pane, brief) in [("Ann", "p1", "/b/ann.md"), ("Bob", "p2", "/b/bob.md")] {
        add_worker(
            &db,
            KEY,
            NewSession {
                name,
                pane: Some(pane),
                brief: Some(brief),
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
    }
    db
}

/// A ticket of `agent`, created at `created_ts`, closed at `closed_ts` when given.
fn subject(db: &Db, slug: &str, session: Option<&str>, created_ts: f64, closed_ts: Option<f64>) {
    db.conn()
        .execute(
            "INSERT INTO subjects (workspace, slug, title, session, created_ts, closed_ts)
             VALUES (?, ?, '', ?, ?, ?)",
            rusqlite::params![KEY, slug, session, created_ts, closed_ts],
        )
        .unwrap();
}

fn ticket_assignment(db: &Db, slug: &str) -> (i64, i64, Option<String>) {
    db.conn()
        .query_row(
            "SELECT a.incarnation, a.epoch, s.session
             FROM ticket_assignments a JOIN subjects s USING (workspace, slug)
             WHERE a.workspace=? AND a.slug=?",
            rusqlite::params![KEY, slug],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
}

#[test]
fn ticket_assignment_fences_a_return_to_the_same_holder_but_not_slot_repair() {
    use crate::store::tickets::{assign, unassign};

    let db = base_db();
    subject(&db, "t1", Some("Ann"), T0, None);
    db.conn()
        .execute(
            "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, state, ordered_ts, updated_ts)
             VALUES (?1, 1, 'acme/app', 'main', 't1', 'Bob', 'ready', ?2, ?2)",
            rusqlite::params![KEY, T0],
        )
        .unwrap();
    let original = ticket_assignment(&db, "t1");
    assert_eq!(original.2.as_deref(), Some("Ann"));

    let repair = assign(&db, KEY, "t1", "Ann", T0 + 1.0).unwrap();
    assert_eq!(repair.moved_slots.len(), 1);
    assert_eq!(ticket_assignment(&db, "t1"), original);

    assign(&db, KEY, "t1", "Bob", T0 + 2.0).unwrap();
    let bob = ticket_assignment(&db, "t1");
    assert_eq!((bob.0, bob.2.as_deref()), (original.0, Some("Bob")));
    assert!(bob.1 > original.1);
    assign(&db, KEY, "t1", "Ann", T0 + 3.0).unwrap();
    let returned = ticket_assignment(&db, "t1");
    assert_eq!(
        (returned.0, returned.2.as_deref()),
        (original.0, Some("Ann"))
    );
    assert!(returned.1 > bob.1);

    unassign(&db, KEY, "t1", T0 + 4.0).unwrap();
    let none = ticket_assignment(&db, "t1");
    assert_eq!((none.0, none.2), (original.0, None));
    assert!(none.1 > returned.1);
    assign(&db, KEY, "t1", "Ann", T0 + 5.0).unwrap();
    let reassigned = ticket_assignment(&db, "t1");
    assert_eq!(
        (reassigned.0, reassigned.2.as_deref()),
        (original.0, Some("Ann"))
    );
    assert!(reassigned.1 > none.1);
}

#[test]
fn ticket_assignment_exhaustion_rolls_back_leaving_the_previous_holder() {
    let db = base_db();
    subject(&db, "t1", Some("Ann"), T0, None);
    // `assign` leaves Ann first, then joins Bob. Only the second write exhausts the epoch.
    db.conn()
        .execute(
            "UPDATE ticket_assignments SET epoch=?1 WHERE workspace=?2 AND slug='t1'",
            rusqlite::params![i64::MAX - 1, KEY],
        )
        .unwrap();
    let original = ticket_assignment(&db, "t1");
    let err = crate::store::tickets::assign(&db, KEY, "t1", "Bob", T0 + 1.0).unwrap_err();
    assert!(
        err.to_string()
            .contains("ticket assignment epoch exhausted")
    );
    assert_eq!(ticket_assignment(&db, "t1"), original);
}

fn refusal(result: Result<impl std::fmt::Debug, Error>) -> String {
    let e = result.unwrap_err();
    assert!(e.is_refusal(), "{e:?}");
    e.message().to_owned()
}

#[test]
fn find_session_finds_the_main_session_a_standing_one_and_a_worker() {
    let db = base_db();
    db.conn()
        .execute(
            "INSERT INTO sessions (profile, workspace, name, pane, home, created_ts) VALUES ('orchestrator', ?, 'Jan', 'pj', 'wj', ?)",
            rusqlite::params![KEY, T0],
        )
        .unwrap();
    let main_session = find_session(&db, "Lead", None).unwrap().unwrap();
    assert_eq!(
        (
            main_session.pane.as_deref(),
            main_session.workspace.as_str(),
            main_session.profile,
            main_session.main
        ),
        (Some("p0"), KEY, Some(Profile::Lead), true)
    );
    let jan = find_session(&db, "Jan", None).unwrap().unwrap();
    assert_eq!(
        (jan.pane.as_deref(), jan.profile, jan.home.as_deref()),
        (Some("pj"), Some(Profile::Orchestrator), Some("wj"))
    );
    let ann = find_session(&db, "Ann", None).unwrap().unwrap();
    assert_eq!(
        (ann.pane.as_deref(), ann.profile, ann.main),
        (Some("p1"), Some(Profile::Worker), false)
    );
    assert_eq!(find_session(&db, "Nobody", None).unwrap(), None);
}

#[test]
fn renaming_the_main_session_moves_tickets_and_live_slots_and_frees_a_worker_holding_the_name() {
    let db = base_db();
    subject(&db, "t1", Some("Lead"), T0, None);
    subject(&db, "t2", Some("Bob"), T0, None);
    let old_main_ticket = ticket_assignment(&db, "t1");
    let destination_ticket = ticket_assignment(&db, "t2");
    for (slot_no, state) in [(1, "ready"), (2, "merged")] {
        db.conn()
            .execute(
                "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, state, ordered_ts, updated_ts)
                 VALUES (?1, ?2, 'acme/app', 'main', 't1', 'Lead', ?3, ?4, ?4)",
                rusqlite::params![KEY, slot_no, state, T0],
            )
            .unwrap();
    }
    db.conn()
        .execute(
            "INSERT INTO merge_train (workspace, repo, base, driver, state, created_ts, updated_ts)
             VALUES (?1, 'acme/app', 'main', 'Lead', 'assembling', ?2, ?2)",
            rusqlite::params![KEY, T0],
        )
        .unwrap();
    let held_by_lead = mint_session_token(&db, KEY, "Lead", T0).unwrap();
    init_workspace(&db, KEY, "Bob", T0 + 10.0, &WorkspaceFields::default()).unwrap();
    let moved = ticket_assignment(&db, "t1");
    assert_eq!(
        (moved.0, moved.2.as_deref()),
        (old_main_ticket.0, Some("Bob"))
    );
    assert!(moved.1 > old_main_ticket.1);
    assert_eq!(ticket_assignment(&db, "t2"), destination_ticket);
    let held: Vec<(String, Option<String>)> = db
        .conn()
        .prepare("SELECT slug, session FROM subjects ORDER BY slug")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        held,
        [
            ("t1".to_owned(), Some("Bob".to_owned())),
            ("t2".to_owned(), Some("Bob".to_owned()))
        ]
    );
    assert_eq!(main_name(&db, KEY).unwrap(), "Bob");
    assert!(read_session(&db, KEY, "Ann").unwrap().is_some());
    let slots: Vec<(i64, String)> = db
        .conn()
        .prepare("SELECT slot_no, session FROM merge_slot ORDER BY slot_no")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        slots,
        [(1, "Bob".to_owned()), (2, "Lead".to_owned())],
        "a live slot follows the name; a merged one keeps who merged it"
    );
    let driver: String = db
        .conn()
        .query_row("SELECT driver FROM merge_train", [], |r| r.get(0))
        .unwrap();
    assert_eq!(driver, "Bob", "a train it declared follows the name");
    assert_eq!(
        token_owner(&db, &held_by_lead).unwrap(),
        Some(TokenOwner::Session {
            workspace: KEY.to_owned(),
            session: "Bob".to_owned()
        }),
        "the token proves the same agent, under the name it now has"
    );
}

/// F3: the standing renamer moves what names the session before renaming it, as the lead's does. Without that the
/// ticket's foreign key refuses the whole rename (`FOREIGN KEY constraint failed`), and the token would name a session
/// no row holds, which [`token_owner`] resolves to nobody: the agent's next call is a 401.
#[test]
fn a_standing_rename_moves_the_tickets_the_live_slots_and_the_tokens_of_the_name_it_replaces() {
    let db = base_db();
    standing(&db, "Rex", T0);
    subject(&db, "t1", Some("Rex"), T0, None);
    let original = ticket_assignment(&db, "t1");
    db.conn()
        .execute(
            "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, state, ordered_ts, updated_ts)
             VALUES (?1, 1, 'acme/app', 'main', 't1', 'Rex', 'ready', ?2, ?2)",
            rusqlite::params![KEY, T0],
        )
        .unwrap();
    let held = mint_session_token(&db, KEY, "Rex", T0).unwrap();

    standing(&db, "Rae", T0 + 10.0);

    let renamed = ticket_assignment(&db, "t1");
    assert_eq!((renamed.0, renamed.2.as_deref()), (original.0, Some("Rae")));
    assert!(renamed.1 > original.1);
    assert_eq!(read_session(&db, KEY, "Rex").unwrap(), None);
    assert_eq!(
        read_session(&db, KEY, "Rae").unwrap().unwrap().profile,
        Some(Profile::Orchestrator)
    );
    let held_by: Vec<(String, Option<String>)> = db
        .conn()
        .prepare("SELECT slug, session FROM subjects")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(held_by, [("t1".to_owned(), Some("Rae".to_owned()))]);
    let slot: String = db
        .conn()
        .query_row("SELECT session FROM merge_slot WHERE slot_no=1", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(slot, "Rae", "a live slot follows the name");
    assert_eq!(
        token_owner(&db, &held).unwrap(),
        Some(TokenOwner::Session {
            workspace: KEY.to_owned(),
            session: "Rae".to_owned()
        }),
        "the token proves the same agent, under the name it now has"
    );
}

/// Spawn the orchestrator under `name`, as `spawn` records a standing profile.
fn standing(db: &Db, name: &str, now: f64) {
    db.tx(|conn| {
        record_standing(
            conn,
            KEY,
            Profile::Orchestrator,
            &NewSession {
                name,
                profile: Some(Profile::Orchestrator),
                pane: Some("p1"),
                ..NewSession::default()
            },
            now,
        )
    })
    .unwrap();
}

#[test]
fn renaming_the_main_session_ends_the_old_owners_call_and_moves_the_slot() {
    let db = base_db();
    subject(&db, "t1", Some("Lead"), T0, None);
    db.conn()
        .execute(
            "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, state, called_ts, expires_ts,
                                     ordered_ts, updated_ts)
             VALUES (?1, 1, 'acme/app', 'main', 't1', 'Lead', 10, 'called', ?2, ?3, ?2, ?2)",
            rusqlite::params![KEY, T0, T0 + 1800.0],
        )
        .unwrap();
    let now = T0 + 60.0;

    init_workspace(&db, KEY, "Bob", now, &WorkspaceFields::default()).unwrap();

    let slot = crate::merge::slots::slot_of_no(&db, KEY, 1)
        .unwrap()
        .unwrap();
    assert_eq!(
        (slot.session.as_str(), slot.state.as_str()),
        ("Bob", "preparing")
    );
    assert_eq!((slot.called_ts, slot.expires_ts), (None, None));
}

#[test]
fn find_session_refuses_a_name_two_workspaces_hold_unless_the_project_is_named() {
    let db = base_db();
    init_workspace(
        &db,
        "/test/other",
        "Other",
        T0,
        &WorkspaceFields {
            pane: Some("q2"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    add_worker(
        &db,
        "/test/other",
        NewSession {
            name: "Ann",
            pane: Some("o1"),
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    assert_eq!(
        refusal(find_session(&db, "Ann", None)),
        "'Ann' is in /test/other and /test/workspace: name the project"
    );
    let ann = find_session(&db, "Ann", Some("/test/other"))
        .unwrap()
        .unwrap();
    assert_eq!(
        (ann.pane.as_deref(), ann.workspace.as_str()),
        (Some("o1"), "/test/other")
    );
}

fn bare_workspace(db: &Db, key: &str, created: f64) {
    db.conn()
        .execute(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES (?1, ?2, ?3)",
            rusqlite::params![key, created, created],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO sessions (workspace, name, profile, main, created_ts) VALUES (?1, 'Q', 'lead', 1, ?2)",
            rusqlite::params![key, created],
        )
        .unwrap();
}

#[test]
fn host_workspace_is_the_variable_else_the_oldest_else_none() {
    let db = testdb();
    let name = "OVERLORD_HOST_WORKSPACE";
    let env = Env::empty();
    assert_eq!(host_workspace(&db, &env, name).unwrap(), "");
    bare_workspace(&db, "/zeta/workspace", 200.0);
    bare_workspace(&db, "/laptop/workspace", 100.0);
    assert_eq!(
        host_workspace(&db, &env, name).unwrap(),
        "/laptop/workspace"
    );
    bare_workspace(&db, "/home/workspace", 300.0);
    assert_eq!(
        host_workspace(&db, &env, name).unwrap(),
        "/laptop/workspace"
    );
    let env = env.with(name, "/zeta/workspace");
    assert_eq!(host_workspace(&db, &env, name).unwrap(), "/zeta/workspace");
}

#[test]
fn workspace_names_are_unique_non_empty_and_never_key_like() {
    let db = base_db();
    init_workspace(
        &db,
        "/other",
        "Q2",
        T0,
        &WorkspaceFields {
            name: Some("secret garden"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    assert_eq!(
        refusal(rename_workspace(&db, KEY, "secret garden", T0)),
        "workspace name 'secret garden' is taken by /other"
    );
    for bad in ["", " ", "\u{feff}", "/looks-like-a-key"] {
        assert_eq!(
            refusal(rename_workspace(&db, KEY, bad, T0)),
            "a workspace name is non-empty and does not start with '/' (that is a key)",
            "{bad:?}"
        );
    }
}

#[test]
fn init_without_a_name_keeps_the_stored_one_and_an_unknown_key_is_refused() {
    let db = base_db();
    rename_workspace(&db, KEY, "garden", T0).unwrap();
    init_workspace(
        &db,
        KEY,
        "Lead",
        T0 + 1.0,
        &WorkspaceFields {
            pane: Some("p9"),
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    let w = read_workspace(&db, KEY).unwrap();
    let main = read_session(&db, KEY, "Lead").unwrap().unwrap();
    assert_eq!(
        (w.name.as_deref(), main.pane.as_deref()),
        (Some("garden"), Some("p9"))
    );
    let listed: Vec<(String, Option<String>)> = list_workspaces(&db)
        .unwrap()
        .into_iter()
        .map(|w| (w.key, w.name))
        .collect();
    assert_eq!(listed, [(KEY.to_owned(), Some("garden".to_owned()))]);
    assert_eq!(
        refusal(read_workspace(&db, "/nope")),
        "no workspace '/nope' in the db: run `overlord init` first"
    );
    assert_eq!(workspace_label(KEY, Some("")), KEY);
    assert_eq!(workspace_label(KEY, Some("garden")), "garden");
    assert_eq!(
        workspace_of_main(&db, "Lead").unwrap().as_deref(),
        Some(KEY)
    );
    assert_eq!(workspace_of_main(&db, "Ann").unwrap(), None);
}

#[test]
fn init_clears_a_stop_and_prints_the_ts_shape() {
    let db = base_db();
    db.conn()
        .execute("UPDATE workspaces SET stopped_ts=1", [])
        .unwrap();
    assert!(is_stopped(&db, KEY).unwrap());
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
    assert!(!is_stopped(&db, KEY).unwrap());
    assert_eq!(
        serde_json::to_value(workspace_json(&db, KEY).unwrap()).unwrap(),
        serde_json::json!({
            "key": KEY, "name": null, "main": "Lead", "main_pane": "p0", "model": null, "home": null, "cwd": null,
            "created": "2027-01-15T08:00:00Z", "updated": "2027-01-15T08:00:00Z"
        })
    );
}

#[test]
fn session_list_flags_scale_in_by_the_stored_minutes() {
    let db = base_db();
    let at = |minutes: i64| -> bool {
        #[allow(clippy::cast_precision_loss, clippy::as_conversions)]
        let now = T0 + (minutes * 60) as f64;
        list_sessions(&db, KEY, now, ListOptions::default())
            .unwrap()
            .into_iter()
            .find(|w| w.name == "Ann")
            .unwrap()
            .scale_in
    };
    assert!(!at(SCALE_IN_MINUTES - 1));
    assert!(at(SCALE_IN_MINUTES));
    store_value(&db, KEY, "capacity.scale-in", "90", T0).unwrap();
    assert!(!at(SCALE_IN_MINUTES));
    assert!(at(90));
}

/// Layer 10: the load is the open tickets in queue order (`created_ts`, then slug), idleness dated by the last close.
#[test]
fn the_listing_counts_open_tickets_in_queue_order_and_the_last_close() {
    let db = base_db();
    subject(&db, "s2", Some("Ann"), T0 + 50.0, None);
    subject(&db, "s1", Some("Ann"), T0 + 10.0, None);
    subject(&db, "s0", Some("Ann"), T0 + 10.0, None);
    subject(&db, "s3", Some("Bob"), T0, Some(T0 + 100.0));
    let sessions = list_sessions(&db, KEY, T0 + 200.0, ListOptions::default()).unwrap();
    let (ann, bob) = (&sessions[0], &sessions[1]);
    assert_eq!(ann.open_subjects, "s0 s1 s2");
    assert!(!ann.idle && ann.idle_since.is_none() && !ann.scale_in);
    assert_eq!(bob.open_subjects, "");
    assert!(bob.idle);
    assert_eq!(bob.idle_since.as_deref(), Some("2027-01-15T08:01:40Z"));
    // Idle for the scale-in minutes is the whole rule: a closed ticket only dates the idleness.
    let late = T0 + 100.0 + 3600.0;
    let bob = &list_sessions(&db, KEY, late, ListOptions::default()).unwrap()[1];
    assert!(bob.idle && bob.scale_in);
}

#[test]
fn retire_refuses_a_session_holding_a_subject_unless_the_workspace_stops() {
    let db = base_db();
    subject(&db, "s1", Some("Ann"), T0, None);
    subject(&db, "s2", Some("Ann"), T0, None);
    subject(&db, "s3", Some("Ann"), T0, Some(T0));
    assert_eq!(
        refusal(retire_worker(&db, KEY, "Ann", T0, false)),
        "Ann still holds s1, s2: reassign or close them first"
    );
    let ann = retire_worker(&db, KEY, "Ann", T0 + 1.0, true).unwrap();
    assert_eq!(ann.retired_ts, Some(T0 + 1.0));
    assert!(!ann.idle);
    // The stopping workspace's tickets stay open with the retired session.
    assert_eq!(ann.open_subjects, "s1 s2");
    assert_eq!(
        refusal(retire_worker(&db, KEY, "Nobody", T0, false)),
        "no session 'Nobody' in workspace '/test/workspace'"
    );
    // A retired session leaves the listing, and comes back when added again.
    assert_eq!(
        list_sessions(&db, KEY, T0, ListOptions::default())
            .unwrap()
            .len(),
        1
    );
    let again = add_worker(
        &db,
        KEY,
        NewSession {
            name: "Ann",
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    assert_eq!(
        (again.retired_ts, again.pane.as_deref()),
        (None, Some("p1"))
    );
    let printed = serde_json::to_value(session_load(&db, KEY, "Ann", T0).unwrap()).unwrap();
    assert!(printed.get("role").is_none(), "{printed}");
}

#[test]
fn a_pane_counts_as_gone_after_gone_seconds_of_absent_reads() {
    let db = base_db();
    assert!(!record_pane_read(&db, KEY, "Ann", true, T0).unwrap());
    assert!(!record_pane_read(&db, KEY, "Ann", true, T0 + GONE_SECONDS - 1.0).unwrap());
    assert!(pane_gone(&db, KEY, "Ann", true, T0 + GONE_SECONDS).unwrap());
    assert!(!pane_gone(&db, KEY, "Ann", false, T0 + GONE_SECONDS).unwrap());
    // A present read clears the mark: the next absent one starts over.
    assert!(!record_pane_read(&db, KEY, "Ann", false, T0 + GONE_SECONDS).unwrap());
    assert!(!record_pane_read(&db, KEY, "Ann", true, T0 + 2.0 * GONE_SECONDS).unwrap());
    // A reader never starts the clock.
    assert!(!pane_gone(&db, KEY, "Bob", true, T0 + 1000.0).unwrap());
}

/// The main session's own asks belong to her conversation: a new session leaves them gone, the same one keeps them.
#[test]
fn a_mains_new_session_leaves_her_own_asks_gone() {
    use crate::lenses::questions::Question;
    use crate::store::asks::{AskState, ask_of, raise_question};
    let db = base_db();
    set_session_file(&db, KEY, "Lead", Some("/s/one.jsonl")).unwrap();
    let id = raise_question(
        &db,
        KEY,
        "Lead",
        &serde_json::from_value::<Question>(serde_json::json!({"id": "toolu-1", "title": "Go?", "context": [], "recommendation": null, "template": "done", "command": "true"})).unwrap(),
        None,
        T0,
    )
    .unwrap();
    set_session_file(&db, KEY, "Lead", Some("/s/one.jsonl")).unwrap();
    assert_eq!(ask_of(&db, id).unwrap().unwrap().state, AskState::Pending);
    set_session_file(&db, KEY, "Lead", Some("/s/two.jsonl")).unwrap();
    assert_eq!(ask_of(&db, id).unwrap().unwrap().state, AskState::Gone);
}

/// `ask list`'s excerpt: the form's text alone, entities read, cut with an ellipsis; a form with no text has none.
#[test]
fn an_asks_excerpt_is_its_forms_text_cut_short() {
    use crate::store::asks::excerpt;
    assert_eq!(
        excerpt(
            "<form>\n  <p>Ship <b>it</b> &amp; tag?</p>\n  <label><input name=\"go\"> Yes</label></form>"
        ),
        "Ship it & tag? Yes"
    );
    assert_eq!(excerpt("<form><input name=\"a\"></form>"), "");
    let long = excerpt(&format!("<form><p>{}</p></form>", "word ".repeat(40)));
    assert_eq!(long.chars().count(), 100);
    assert!(long.ends_with("word…"), "{long}");
}

#[test]
fn every_session_records_its_session_file_on_its_own_row() {
    let db = base_db();
    db.conn()
        .execute(
            "INSERT INTO sessions (profile, workspace, name, pane, created_ts) VALUES ('orchestrator', ?, 'Tia', 'pt', ?)",
            rusqlite::params![KEY, T0],
        )
        .unwrap();
    for name in ["Lead", "Ann", "Tia"] {
        assert_eq!(session_file_of(&db, KEY, name).unwrap(), None);
        set_session_file(&db, KEY, name, Some(&format!("/s/{name}.jsonl"))).unwrap();
        assert_eq!(
            session_file_of(&db, KEY, name).unwrap(),
            Some(format!("/s/{name}.jsonl"))
        );
    }
    let live: BTreeMap<String, String> = [("p1".to_owned(), "/s/live.jsonl".to_owned())].into();
    assert_eq!(
        live_session_file_of(&db, KEY, "Ann", &live)
            .unwrap()
            .as_deref(),
        Some("/s/live.jsonl")
    );
    assert_eq!(
        live_session_file_of(&db, KEY, "Lead", &live)
            .unwrap()
            .as_deref(),
        Some("/s/Lead.jsonl")
    );
    let tia = live_standing(&db, KEY, Profile::Orchestrator)
        .unwrap()
        .unwrap();
    assert_eq!(tia.session_file.as_deref(), Some("/s/Tia.jsonl"));
}

/// One store for every session: the main one, a worker and an orchestrator, each listed, found and retired by its profile.
#[test]
fn one_store_holds_the_main_session_a_worker_and_an_orchestrator() {
    let db = testdb();
    init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
    add_session(
        &db,
        KEY,
        NewSession {
            name: "Ann",
            profile: Some(Profile::Worker),
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    add_session(
        &db,
        KEY,
        NewSession {
            name: "Jan",
            profile: Some(Profile::Orchestrator),
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    let workers: Vec<String> = list_sessions(
        &db,
        KEY,
        T0,
        ListOptions {
            scope: ListScope::Only(Profile::Worker),
            ..ListOptions::default()
        },
    )
    .unwrap()
    .into_iter()
    .map(|w| w.name.clone())
    .collect();
    assert_eq!(workers, ["Ann"]);
    assert_eq!(main_name(&db, KEY).unwrap(), "Lead");
    set_session_file(&db, KEY, "Lead", Some("/s/lead.jsonl")).unwrap();
    assert_eq!(
        read_session(&db, KEY, "Lead")
            .unwrap()
            .unwrap()
            .session_file
            .as_deref(),
        Some("/s/lead.jsonl")
    );
}

#[test]
fn stored_settings_read_their_default_until_set() {
    let db = base_db();
    assert_eq!(stored_int(&db, KEY, "capacity.scale-in", 3).unwrap(), 3);
    store_value(&db, KEY, "capacity.scale-in", " 5 ", T0).unwrap();
    assert_eq!(stored_int(&db, KEY, "capacity.scale-in", 3).unwrap(), 5);
    store_value(&db, KEY, "capacity.scale-in", "1.5", T0).unwrap();
    assert_eq!(stored_int(&db, KEY, "capacity.scale-in", 3).unwrap(), 3);
    assert!(is_stored(&db, KEY, "capacity.scale-in").unwrap());
    forget_value(&db, KEY, "capacity.scale-in").unwrap();
    assert!(!is_stored(&db, KEY, "capacity.scale-in").unwrap());
    store_value(&db, KEY, "usage.reset", "weekly", T0).unwrap();
    assert_eq!(
        stored_choice(&db, KEY, "usage.reset", &["daily", "weekly"], "daily").unwrap(),
        "weekly"
    );
    assert_eq!(
        stored_choice(&db, KEY, "usage.reset", &["daily"], "daily").unwrap(),
        "daily"
    );
    assert_eq!(stored_text(&db, KEY, "nope", "x").unwrap(), "x");
    store_value(&db, KEY, "merge.gate.a", "on", T0).unwrap();
    store_value(&db, KEY, "merge.gate.b", "off", T0).unwrap();
    store_value(&db, KEY, "merge.other", "x", T0).unwrap();
    assert_eq!(
        stored_with_prefix(&db, KEY, "merge.gate.").unwrap(),
        BTreeMap::from([
            ("merge.gate.a".to_owned(), "on".to_owned()),
            ("merge.gate.b".to_owned(), "off".to_owned())
        ])
    );
}
