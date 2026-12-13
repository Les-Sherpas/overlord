//! The alerts the panel and the alert pass draw from their facts: one alert per fact, keyed by its episode, told to the
//! main session or only shown.

use crate::store::sessions::NoRecord;
use crate::swarm::alerts::{
    Alert, AlertFacts, AlertKind, BackupFact, BackupScheduleFact, HostAlertFact, IncidentFact,
    MainNotice, Moved, SessionFact, SubjectAlert, SubjectFact, UnrecordedFact, alert_line, alerts,
};
use crate::swarm::hung::HungKind;
use crate::vocab::{Say, TermId, Vocabulary, a_word, word};
use overlord_core::state::{hhmm, parse_ts};

fn wall(iso: &str) -> String {
    hhmm(parse_ts(iso).unwrap())
}

fn subject_alert(kind: &str, since: Option<&str>, detail: &str) -> SubjectAlert {
    SubjectAlert {
        slug: "fix".to_owned(),
        kind: kind.to_owned(),
        since: since.map(str::to_owned),
        detail: detail.to_owned(),
    }
}

#[test]
fn each_fact_becomes_one_alert_keyed_by_its_episode_in_the_order_the_panel_draws_them() {
    let v = Vocabulary::default();
    let facts = AlertFacts {
        incidents: vec![
            IncidentFact {
                session: "Ann".to_owned(),
                model: Some("m1".to_owned()),
                error: "429 rate limited".to_owned(),
                since: Some("2026-12-06T10:15:00Z".to_owned()),
            },
            IncidentFact {
                session: "Bob".to_owned(),
                model: None,
                error: "no key".to_owned(),
                since: None,
            },
        ],
        sessions: vec![
            SessionFact {
                name: "Ann".to_owned(),
                pane_gone: false,
            },
            SessionFact {
                name: "Cy".to_owned(),
                pane_gone: true,
            },
        ],
        unrecorded: vec![UnrecordedFact {
            name: "Ghost".to_owned(),
            reason: NoRecord::Absent,
        }],
        subjects: vec![SubjectFact {
            slug: Some("fix".to_owned()),
            title: "Fix it".to_owned(),
            session: Some("Ann".to_owned()),
            alerts: vec![
                subject_alert("stall", Some("2026-12-06T09:30:00Z"), "idle 40 min"),
                subject_alert("assigned-no-turn", None, "never started"),
                subject_alert(
                    "wait-released",
                    Some("2026-12-06T11:00:00Z"),
                    "a wait released",
                ),
            ],
        }],
        checkout: Some("the CLI refused its read".to_owned()),
        backup: Some(BackupFact {
            runs: 3,
            since: Some("2026-12-06T08:00:00Z".to_owned()),
            error: "rsync: timeout\nsecond line".to_owned(),
        }),
        backup_schedule: Some(BackupScheduleFact {
            cause: "off".to_owned(),
            why: "the hourly backup schedule is switched off".to_owned(),
        }),
        ..AlertFacts::default()
    };
    let found = alerts(&facts, &v);
    let keys: Vec<&str> = found.iter().map(|a| a.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "incident:Ann:2026-12-06T10:15:00Z",
            "incident:Bob:",
            "pane:Cy",
            "unrecorded:Ghost",
            "subject:fix:stall:2026-12-06T09:30:00Z",
            "subject:fix:assigned-no-turn:",
            "subject:fix:wait-released:2026-12-06T11:00:00Z",
            "checkout",
            "backup:2026-12-06T08:00:00Z",
            "backup-schedule:off",
        ]
    );
    let kinds: Vec<AlertKind> = found.iter().map(|a| a.kind).collect();
    assert_eq!(
        kinds,
        [
            AlertKind::Incident,
            AlertKind::Incident,
            AlertKind::Pane,
            AlertKind::Unrecorded,
            AlertKind::Stall,
            AlertKind::Stall,
            AlertKind::Contradiction,
            AlertKind::Checkout,
            AlertKind::Backup,
            AlertKind::Backup,
        ]
    );
    let notices: Vec<MainNotice> = found.iter().map(|a| a.notice).collect();
    assert_eq!(
        notices,
        [
            MainNotice::None,
            MainNotice::None,
            MainNotice::Notice,
            MainNotice::None,
            MainNotice::Notice,
            MainNotice::None,
            MainNotice::Notice,
            MainNotice::None,
            MainNotice::Notice,
            MainNotice::Notice,
        ],
        "the supervisor and the panel tell theirs, and a ticket that has not started yet warns only the panel"
    );

    let stuck = word(&v, TermId::AlertStuck, Say::ONE);
    assert_eq!(found[0].what, format!("Ann {stuck} m1"));
    assert_eq!(
        found[0].why,
        format!("429 rate limited since {}", wall("2026-12-06T10:15:00Z"))
    );
    assert_eq!(found[1].what, format!("Bob {stuck} its model"));
    assert_eq!(found[1].why, "no key");
    assert_eq!(found[0].session.as_deref(), Some("Ann"));

    assert_eq!(found[3].what, "Ghost runs with no session record");
    assert_eq!(
        found[3].why,
        "its sessions row was deleted, so it can do nothing: every call it makes is refused"
    );
    assert_eq!(found[3].session, None, "no list of the workspace names it");

    let stalled = word(&v, TermId::AlertStalled, Say::ONE);
    assert_eq!(found[4].what, format!("Ann {stalled} fix"));
    assert_eq!(
        found[4].why,
        format!("since {}", wall("2026-12-06T09:30:00Z"))
    );
    let no_turn = word(&v, TermId::AlertNoTurn, Say::ONE);
    assert_eq!(found[5].what, format!("Ann {no_turn} fix"));
    assert_eq!(found[5].why, "never started");
    assert_eq!(found[6].what, "fix a wait released");
    assert_eq!(found[6].why, "");
    assert_eq!(found[6].subject.as_deref(), Some("fix"));

    assert_eq!(found[7].what, "panel on the installed overlord");
    assert_eq!(found[7].why, "the CLI refused its read");
    assert_eq!(found[8].what, "off-host backup failing");
    assert_eq!(
        found[8].why,
        format!(
            "3 runs in a row since {}: rsync: timeout",
            wall("2026-12-06T08:00:00Z")
        )
    );
    assert_eq!(found[9].what, "off-host backup not scheduled");
    assert_eq!(found[9].why, "the hourly backup schedule is switched off");
    assert!(found[9].since.is_none() && found[9].session.is_none());
}

#[test]
fn a_ticket_with_no_slug_is_named_by_its_title_and_a_session_less_one_by_the_vocabulary() {
    let v = Vocabulary::default();
    let facts = AlertFacts {
        subjects: vec![SubjectFact {
            slug: None,
            title: "Untitled work".to_owned(),
            session: None,
            alerts: vec![subject_alert("stall", None, "")],
        }],
        checkout: Some(String::new()),
        ..AlertFacts::default()
    };
    let found = alerts(&facts, &v);
    assert_eq!(found.len(), 1, "an empty checkout reason is no alert");
    let who = a_word(&v, TermId::Session, false);
    assert_eq!(
        found[0].what,
        format!(
            "{who} {} Untitled work",
            word(&v, TermId::AlertStalled, Say::ONE)
        )
    );
    assert_eq!(found[0].why, "");
}

/// A target with no schedule at all reads on its own: a run that never happens is not a run that failed, and the two
/// alerts are separate episodes.
#[test]
fn a_schedule_that_fires_nothing_is_its_own_alert_beside_the_failed_runs() {
    let facts = AlertFacts {
        backup_schedule: Some(BackupScheduleFact {
            cause: "workspace-unset".to_owned(),
            why: "backup.workspace is unset, so overlordd seeds no hourly backup schedule"
                .to_owned(),
        }),
        ..AlertFacts::default()
    };
    let found = alerts(&facts, &Vocabulary::default());
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].key, "backup-schedule:workspace-unset");
    assert_eq!(found[0].kind, AlertKind::Backup);
    assert_eq!(found[0].notice, MainNotice::Notice);
    assert_eq!(
        alert_line(&found[0]),
        "⚠ off-host backup not scheduled · backup.workspace is unset, so overlordd seeds no hourly backup schedule"
    );
}

#[test]
fn an_alert_reads_as_one_line_and_what_changed_has_its_word() {
    let alert = |why: &str| Alert {
        key: "k".to_owned(),
        kind: AlertKind::Backup,
        what: "off-host backup failing".to_owned(),
        why: why.to_owned(),
        session: None,
        subject: None,
        since: None,
        notice: MainNotice::None,
    };
    assert_eq!(
        alert_line(&alert("3 runs")),
        "⚠ off-host backup failing · 3 runs"
    );
    assert_eq!(alert_line(&alert("")), "⚠ off-host backup failing");
    assert_eq!(
        (Moved::Opened.as_str(), Moved::Cleared.as_str()),
        ("opened", "cleared")
    );
    assert_eq!(
        (HungKind::ToolCall.name(), HungKind::Stalled.name()),
        ("toolCall", "stalled")
    );
}

#[test]
fn a_host_alert_is_a_panel_only_alert_named_by_its_caller_and_episode() {
    let facts = AlertFacts {
        host: vec![HostAlertFact {
            key: "memory-pressure".to_owned(),
            what: "builds paused".to_owned(),
            why: "memory at 82%".to_owned(),
            since: Some("2026-12-07T12:00:00Z".to_owned()),
            episode: "1796644800.000".to_owned(),
        }],
        ..AlertFacts::default()
    };
    let found = alerts(&facts, &Vocabulary::default());
    assert_eq!(found.len(), 1);
    let a = &found[0];
    assert_eq!(a.key, "host:memory-pressure:1796644800.000");
    assert_eq!(a.kind, AlertKind::Host);
    assert_eq!(a.notice, MainNotice::None);
    assert_eq!(
        (a.what.as_str(), a.why.as_str()),
        ("builds paused", "memory at 82%")
    );
    assert_eq!(
        a.since.as_deref(),
        Some("2026-12-07T12:00:00Z"),
        "the display time is the floored ISO second"
    );
    assert!(a.session.is_none() && a.subject.is_none());
}
