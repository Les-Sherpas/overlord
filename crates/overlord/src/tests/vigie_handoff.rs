//! `vigie::handoff::hand_off` over the fake Vigie and a recording notify: the to-do is read from Vigie, one notice goes to
//! the home main session from the user carrying the finding and its sources, and only then the to-do is set `in_progress`
//! with a `sent to the lead` note. A to-do already handed off is refused; a refused notice leaves the to-do as it was; a
//! state write that fails after the notice says the main session was told.

use crate::tests::api_support::{Fixture, KEY, T0};
use crate::tests::vigie_contract::assert_sent_fits;
use crate::vigie::client::VIGIE_USER_CALLER;

use std::sync::{Arc, Mutex};

use crate::config::daemon::DaemonFile;
use crate::notice::RecordingNotify;
use crate::vigie::client::Caller;
use crate::vigie::config;
use crate::vigie::handoff::{HANDOFF_NOTE, HandoffOut, HandoffState, hand_off, handed_off};
use overlord_core::Error;
use overlord_db::Db;
use overlord_testkit::fake_vigie::{Answer, FakeVigie};
use serde_json::{Value, json};

const VIGIE_TOKEN: &str = "vigie-service-token-6";
const ID: &str = "01JAB12CD";
const STATE_PATH: &str = "/v1/todos/01JAB12CD/state";

struct Wired {
    f: Fixture,
    fake: FakeVigie,
    db: Mutex<Db>,
    told: Arc<RecordingNotify>,
}

fn wired() -> Wired {
    let f = Fixture::new();
    let fake = FakeVigie::start(&f.env);
    let file = DaemonFile::of(&f.env);
    file.write(config::ENABLED_SETTING, "on").unwrap();
    file.write(config::URL_SETTING, &fake.url()).unwrap();
    config::write_token(&f.env, VIGIE_TOKEN).unwrap();
    fake.require_token(VIGIE_TOKEN);
    let db = Mutex::new(f.open_db());
    Wired {
        f,
        fake,
        db,
        told: Arc::default(),
    }
}

/// Vigie's to-do `ID`, a finding from Marie on Slack, `new` unless `state` and `note` say more.
fn finding(state: &str, note: &str) -> Value {
    json!({
        "id": ID, "title": "Answer Marie", "text": "Marie asks for the Q3 invoice\nand a date",
        "source": "slack", "state": state, "level": "MEDIUM", "note": note, "recorded_by": "Lead",
        "sources": [{
            "channel": "slack", "msg_id": "C0ALERTS:1.2", "sender": "Marie", "msg_ts": 1_761_813_033.0,
            "chat": "C0ALERTS", "permalink": "https://example.slack.com/archives/C0ALERTS/p1"
        }],
        "subjects": ["fix-the-invoice"], "tickets": [],
        "created_ts": 1.0, "state_ts": 1.0, "seen_ts": null, "postponed_until": null
    })
}

impl Wired {
    async fn hand_off(&self) -> Result<HandoffOut, Error> {
        hand_off(
            &self.f.env,
            &Caller::User,
            &self.db,
            self.told.as_ref(),
            KEY,
            ID,
            T0,
        )
        .await
    }

    fn vigie_holds(&self, todo: &Value) {
        self.fake
            .route("GET", &format!("/v1/todos/{ID}"), Answer::json(200, todo));
    }

    fn told(&self) -> Vec<(String, String)> {
        self.told.sent.lock().unwrap().clone()
    }

    fn written(&self) -> Vec<Value> {
        self.fake
            .requests_to("POST", STATE_PATH)
            .iter()
            .map(overlord_testkit::fake_vigie::Recorded::json)
            .collect()
    }
}

#[tokio::test]
async fn a_hand_off_tells_the_home_main_session_from_the_user_then_moves_the_todo_in_progress() {
    let w = wired();
    w.vigie_holds(&finding("new", "check the date"));
    w.fake.route(
        "POST",
        STATE_PATH,
        Answer::json(200, &finding("in_progress", "sent to the lead")),
    );
    let out = w.hand_off().await.unwrap();
    assert_eq!(
        out,
        HandoffOut {
            state: HandoffState::InProgress,
            todo: ID.to_owned()
        }
    );

    // One notice, to the workspace's main session, tagged with the to-do, from the user.
    let told = w.told();
    let [(to, text)] = told.as_slice() else {
        panic!("one notice to the main session: {told:?}");
    };
    assert_eq!(to, "Lead");
    assert!(
        text.starts_with(&format!("[todo {ID}] Answer Marie\nfrom the user\n\n")),
        "{text}"
    );
    for part in [
        "Marie asks for the Q3 invoice\nand a date",
        "**Note:** check the date",
        "**Sources:**\n- slack from Marie, sent 2025-10-30T08:30:33Z, chat C0ALERTS: https://example.slack.com/archives/C0ALERTS/p1",
        "already linked:** fix-the-invoice",
        &format!("dispatching it with the `dispatch` tool and `todo: [\"{ID}\"]`"),
    ] {
        assert!(text.contains(part), "{part} missing from {text}");
    }

    // Vigie was read as the workspace sees it, then written, as the user, after the notice.
    let all = w.fake.requests();
    let steps: Vec<(&str, &str)> = all
        .iter()
        .map(|r| (r.method.as_str(), r.path.as_str()))
        .collect();
    assert_eq!(
        steps,
        [("GET", "/v1/todos/01JAB12CD"), ("POST", STATE_PATH)]
    );
    assert_eq!(
        all[0].query_pairs(),
        [("viewer".to_owned(), KEY.to_owned())]
    );
    let write = &all[1];
    assert_eq!(
        write.json(),
        json!({"state": "in_progress", "note": format!("{HANDOFF_NOTE} 2027-01-15T08:00:00Z")})
    );
    assert_eq!(write.header("vigie-caller"), Some(VIGIE_USER_CALLER));
    assert_eq!(write.query_pairs(), [("viewer".to_owned(), KEY.to_owned())]);
    assert_sent_fits(&write.method, &write.path, &write.raw);
}

#[tokio::test]
async fn a_todo_already_with_the_main_session_is_refused_and_nobody_is_told_again() {
    let w = wired();
    w.vigie_holds(&finding(
        "in_progress",
        "sent to the lead 2027-01-14T10:00:00Z",
    ));
    let refused = w.hand_off().await.unwrap_err();
    assert!(refused.is_refusal(), "{refused:?}");
    assert_eq!(
        refused.message(),
        format!(
            "todo {ID} is already with the main session: sent to the lead 2027-01-14T10:00:00Z"
        )
    );
    assert_eq!(w.told(), Vec::<(String, String)>::new());
    assert_eq!(w.written(), Vec::<Value>::new());
}

#[test]
fn only_an_in_progress_todo_that_carries_the_hand_off_note_is_with_the_main_session() {
    assert!(handed_off(&finding(
        "in_progress",
        "sent to the lead 2027-01-14T10:00:00Z"
    )));
    assert!(!handed_off(&finding("in_progress", "working on it")));
    assert!(!handed_off(&finding("new", "sent to the lead")));
    assert!(!handed_off(&finding("done", "sent to the lead")));
}

#[tokio::test]
async fn a_hand_off_the_main_session_cannot_take_leaves_the_todo_as_it_was() {
    let w = wired();
    w.vigie_holds(&finding("new", ""));
    *w.told.refuse.lock().unwrap() = Some("Lead is mid-turn".to_owned());
    let refused = w.hand_off().await.unwrap_err();
    assert!(refused.is_refusal(), "{refused:?}");
    assert!(
        refused.message().contains("Lead is mid-turn"),
        "{refused:?}"
    );
    assert_eq!(w.told(), Vec::<(String, String)>::new());
    // Vigie was read and never written.
    assert_eq!(w.written(), Vec::<Value>::new());
    assert_eq!(w.fake.requests().len(), 1);
    // The same hand-off once she can be told goes through.
    *w.told.refuse.lock().unwrap() = None;
    w.fake.route(
        "POST",
        STATE_PATH,
        Answer::json(200, &finding("in_progress", "x")),
    );
    w.hand_off().await.unwrap();
    assert_eq!(w.told().len(), 1);
    assert_eq!(w.written().len(), 1);
}

#[tokio::test]
async fn a_failed_state_write_after_the_notice_says_the_main_session_was_told_and_a_retry_tells_it_again()
 {
    let w = wired();
    w.vigie_holds(&finding("new", ""));
    w.fake.push(
        "POST",
        STATE_PATH,
        Answer::json(503, &json!({"error": "the database is busy"})),
    );
    let refused = w.hand_off().await.unwrap_err();
    assert!(refused.is_refusal(), "{refused:?}");
    assert_eq!(
        refused.message(),
        format!(
            "todo {ID}: the main session was told, but the state was not written (the database is busy); run it again (the main session is told again)"
        )
    );
    assert_eq!(w.told().len(), 1);
    // Run again: the to-do was not moved, so it is handed off, and told, a second time.
    w.fake.route(
        "POST",
        STATE_PATH,
        Answer::json(200, &finding("in_progress", "x")),
    );
    w.hand_off().await.unwrap();
    assert_eq!(w.told().len(), 2);
    assert_eq!(w.written().len(), 2);
}

#[tokio::test]
async fn a_todo_vigie_does_not_know_is_its_refusal_and_nobody_is_told() {
    let w = wired();
    w.fake.route(
        "GET",
        &format!("/v1/todos/{ID}"),
        Answer::json(404, &json!({"error": "no todo 01JAB12CD"})),
    );
    let missing = w.hand_off().await.unwrap_err();
    assert_eq!(missing, Error::NotFound("no todo 01JAB12CD".to_owned()));
    assert_eq!(w.told(), Vec::<(String, String)>::new());
    assert_eq!(w.fake.requests().len(), 1);
}

#[tokio::test]
async fn while_vigie_is_off_a_hand_off_is_refused_before_anything_is_asked_or_told() {
    let w = wired();
    DaemonFile::of(&w.f.env)
        .write(config::ENABLED_SETTING, "off")
        .unwrap();
    let refused = w.hand_off().await.unwrap_err();
    assert!(refused.is_refusal(), "{refused:?}");
    assert!(
        refused.message().starts_with("to-dos are off"),
        "{refused:?}"
    );
    assert_eq!(w.told(), Vec::<(String, String)>::new());
    assert_eq!(w.fake.requests().len(), 0);
}
