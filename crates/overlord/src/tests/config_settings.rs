//! The settings library, from the TS setting-row, settings-rows, settings-editable and section-flags tests: the cases
//! that touch 05's slots, without the dropped rows' (the role switches, the janitor). The inventory-wide cases run over
//! every registered slot; here none is registered, so they cover 05's rows.

use std::collections::BTreeMap;
use std::sync::Mutex;

use crate::tests::config_support;

use crate::config::daemon::{DAEMON_SETTINGS, DaemonFile};
use crate::config::layout::{Key, LAYOUT, slot_of};
use crate::config::row::{
    Applies, Control, LEGACY_SECTIONS, PanelFlag, Section, Setting, USAGE_RESET_DEFAULT,
    USAGE_RESETS, VALUE, When, WhenTest, is_changed, visible_rows,
};
use crate::config::{
    OwnVerb, Writer, internal_notices, section_flags, set_setting, settings, unset_setting,
};
use crate::store::sessions::{NewSession, add_worker};
use crate::store::stored::{store_value, stored_choice, stored_text};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::telemetry::config::{TelemetryConfig, parse_headers, telemetry_config};
use crate::vocab::{Say, TermId, vocabulary, word};
use config_support::is_dropped_setting;
use overlord_core::main_only::MAIN_ONLY;
use overlord_core::{Env, Error};
use overlord_db::{Db, testdb};
use overlord_testkit::World;
use serde_json::json;

const KEY: &str = "/test/workspace";
const T0: f64 = 1_800_000_000.0;

/// Lead (pane p0), sessions Ann and Bob.
struct Ws {
    world: World,
    db: Db,
}

impl Ws {
    fn new() -> Ws {
        let world = World::new();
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
        for (name, pane) in [("Ann", "p1"), ("Bob", "p2")] {
            add_worker(
                &db,
                KEY,
                NewSession {
                    name,
                    pane: Some(pane),
                    brief: Some("/b/x.md"),
                    ..NewSession::default()
                },
                T0,
            )
            .unwrap();
        }
        Ws { world, db }
    }

    fn env(&self) -> &Env {
        &self.world.env
    }

    fn with_env(&mut self, name: &str, value: &str) {
        self.world.env = self.world.env.clone().with(name, value);
    }

    fn rows(&self) -> Vec<Setting> {
        settings(&self.db, self.env(), KEY).unwrap()
    }

    fn row(&self, id: &str) -> Setting {
        let rows = self.rows();
        rows.iter()
            .find(|r| r.id == id)
            .cloned()
            .unwrap_or_else(|| {
                panic!(
                    "no {id} in {}",
                    rows.iter()
                        .map(|r| r.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })
    }

    fn set(&self, id: &str, value: &str) -> Result<Setting, Error> {
        set_setting(&self.db, self.env(), KEY, id, value, T0, &Writer::default())
    }

    fn unset(&self, id: &str) -> Result<Setting, Error> {
        unset_setting(&self.db, self.env(), KEY, id, T0, &Writer::default())
    }

    /// A real age key at `SOPS_AGE_KEY_FILE`, sealed to by `OVERLORD_BACKUP_RECIPIENT`.
    fn with_key(&mut self) {
        #[expect(
            deprecated,
            reason = "the code under test opens X25519 identities only, so test keys are X25519"
        )]
        let identity = age::x25519::Identity::generate();
        let recipient = identity.to_public().to_string();
        let file = self.world.root().join("keys.txt");
        std::fs::write(
            &file,
            format!(
                "{}\n",
                age::secrecy::ExposeSecret::expose_secret(&identity.to_string())
            ),
        )
        .unwrap();
        self.with_env("SOPS_AGE_KEY_FILE", &file.to_string_lossy());
        self.with_env("OVERLORD_BACKUP_RECIPIENT", &recipient);
    }
}

fn words(argv: &[&str]) -> Vec<String> {
    argv.iter().map(|w| (*w).to_owned()).collect()
}

fn ids(rows: &[Setting]) -> Vec<&str> {
    rows.iter().map(|r| r.id.as_str()).collect()
}

// ── setting-row.test.ts ─────────────────────────────────────────────────────────────────────────────────────────────

fn plain_row(id: &str, section: Section) -> Setting {
    Setting {
        note: "n".to_owned(),
        source: "s".to_owned(),
        ..Setting::new(id, section, id, Applies::Live, Control::text())
    }
}

#[test]
fn a_rows_condition_hides_it_while_it_fails_and_follows_a_value_in_flight() {
    let rows = vec![
        Setting {
            set: Some(words(&["x"])),
            value: Some("off".to_owned()),
            ..Setting::new(
                "a",
                Section::Automation,
                "a",
                Applies::Live,
                Control::Switch,
            )
        },
        Setting {
            when: Some(When::is("a", "on")),
            ..plain_row("b", Section::Automation)
        },
        Setting {
            when: Some(When {
                id: "b".to_owned(),
                test: crate::config::row::WhenTest::IsNot(String::new()),
            }),
            ..plain_row("c", Section::Automation)
        },
    ];
    let shown = |pending: &[(&str, &str)]| -> Vec<String> {
        let pending: BTreeMap<String, String> = pending
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        visible_rows(&rows, &pending)
            .into_iter()
            .map(|r| r.id.clone())
            .collect()
    };
    assert_eq!(shown(&[]), ["a"]);
    assert_eq!(shown(&[("a", "on")]), ["a", "b"]);
}

#[test]
fn the_layout_lists_every_group_once_in_page_order_and_names_no_id_or_prefix_twice() {
    let groups: Vec<Section> = LAYOUT.iter().map(|(section, _)| *section).collect();
    assert_eq!(groups, Section::ALL);
    let mut keys: Vec<Key> = LAYOUT
        .iter()
        .flat_map(|(_, slots)| slots.iter().map(|slot| slot.key))
        .collect();
    let count = keys.len();
    keys.sort_by_key(|key| format!("{key:?}"));
    keys.dedup();
    assert_eq!(keys.len(), count, "a slot key is listed twice");
    for section in Section::ALL {
        assert!(
            !section.title().is_empty() && !section.lead().is_empty(),
            "{section:?}"
        );
    }
}

#[test]
fn every_registered_setting_maps_to_exactly_one_group_the_one_it_declares() {
    let ws = Ws::new();
    // A node's exec rule, a secret and a schedule are rows only while one exists: the test world holds none, so one of
    // each stands in for them.
    let dynamic = ["nodes.exec.mac", "secret.work.TOKEN", "cron.backup.enabled"];
    let rows = ws.rows();
    let misplaced: Vec<String> = rows
        .iter()
        .map(|r| (r.id.as_str(), r.section))
        .chain(
            dynamic
                .iter()
                .map(|id| (*id, slot_of(id).map_or(Section::Host, |s| s.0))),
        )
        .filter_map(|(id, declared)| match slot_of(id) {
            None => Some(format!("{id}: in no group of config::layout")),
            Some((group, _, _)) if group != declared => Some(format!(
                "{id}: declares {declared:?}, the layout puts it in {group:?}"
            )),
            Some(_) => None,
        })
        .collect();
    assert!(misplaced.is_empty(), "{misplaced:#?}");
    // Every exact slot names a row the registry builds: a slot left behind by a removed setting fails here.
    let ids = ids(&rows);
    let stale: Vec<&str> = LAYOUT
        .iter()
        .flat_map(|(_, slots)| slots.iter())
        .filter_map(|slot| match slot.key {
            Key::Id(id) if !ids.contains(&id) => Some(id),
            _ => None,
        })
        .collect();
    assert!(stale.is_empty(), "layout slots no row fills: {stale:?}");
    // Rows come group by group in page order, each group's rows in its slots' order.
    let order: Vec<(Section, usize)> = rows
        .iter()
        .map(|r| slot_of(&r.id).map(|(s, at, _)| (s, at)).unwrap())
        .collect();
    assert!(order.is_sorted(), "{ids:?}");
}

#[test]
fn the_timers_and_limits_proposal_a_folds_are_the_rows_marked_advanced() {
    let ws = Ws::new();
    for id in [
        "supervisor.stall.hung-minutes",
        "merge.admin.window-minutes",
        "anthropic429.cooldown_minutes",
        "processes.run-max-seconds",
    ] {
        assert!(ws.row(id).advanced, "{id}");
    }
    for id in [
        "merge.auto-merge",
        "mimic.url",
        "worktree.root",
        "OVERLORD_AUTH_ALLOW",
    ] {
        assert!(!ws.row(id).advanced, "{id}");
    }
}

#[test]
fn a_section_name_of_the_page_before_the_regrouping_reads_as_the_group_it_went_to() {
    for (old, group) in LEGACY_SECTIONS {
        let read: Section = serde_json::from_value(json!(old)).unwrap();
        assert_eq!((old, read), (old, group));
    }
    let read: Section = serde_json::from_value(json!("Supervision")).unwrap();
    assert_eq!(read, Section::Supervision);
    assert_eq!(serde_json::to_value(Section::Host).unwrap(), json!("Host"));
}

#[test]
fn a_host_setting_no_config_set_reaches_shows_read_only_saying_where_it_changes() {
    let ws = Ws::new();
    DaemonFile::of(ws.env())
        .write("OVERLORD_AUTH_ALLOW", "ada@example.com")
        .unwrap();
    let row = ws.row("OVERLORD_AUTH_ALLOW");
    assert_eq!(row.section, Section::Security);
    assert_eq!(row.value.as_deref(), Some("ada@example.com"));
    assert!((row.set.is_none() && row.toggle.is_none() && row.stdin_set.is_none()));
    assert!(
        row.note
            .contains("Set OVERLORD_AUTH_ALLOW in overlordd.json"),
        "{}",
        row.note
    );
    let refused = ws.set("OVERLORD_AUTH_ALLOW", "x").unwrap_err();
    assert!(
        refused.message().contains("read-only here"),
        "{}",
        refused.message()
    );
    let secret = ws.row(crate::api::auth::google::CLIENT_SECRET_SETTING);
    assert_eq!(secret.value.as_deref(), Some("not set"));
    DaemonFile::of(ws.env())
        .write(
            crate::api::auth::google::CLIENT_SECRET_SETTING,
            "s3cr3t-value",
        )
        .unwrap();
    let secret = ws.row(crate::api::auth::google::CLIENT_SECRET_SETTING);
    assert_eq!(secret.value.as_deref(), Some("set"));
    assert!(!format!("{secret:?}").contains("s3cr3t-value"));
}

#[test]
fn a_changed_row_is_one_whose_value_is_no_longer_its_default_and_a_secret_never_is() {
    let switch = Setting {
        default: Some("on".to_owned()),
        set: Some(words(&["x"])),
        value: Some("off".to_owned()),
        ..Setting::new(
            "panel.section.todos",
            Section::Panel,
            "t",
            Applies::Live,
            Control::Switch,
        )
    };
    assert!(is_changed(&switch));
    assert!(!is_changed(&Setting {
        value: Some("on".to_owned()),
        ..switch.clone()
    }));
    assert!(!is_changed(&Setting {
        default: Some(String::new()),
        secret: true,
        value: None,
        ..plain_row("backup.topic", Section::Automation)
    }));
}

// ── host-settings.test.ts ───────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn the_test_world_holds_no_overlordd_setting_and_points_home_and_the_daemon_file_into_its_dir() {
    let world = World::new();
    for name in DAEMON_SETTINGS {
        assert_eq!((name, world.env.raw(name)), (name, None));
    }
    for name in ["HOME", "OVERLORD_DAEMON_CONFIG"] {
        assert!(
            world
                .env
                .get(name)
                .unwrap()
                .starts_with(&*world.root().to_string_lossy()),
            "{name}"
        );
    }
}

// ── settings-rows.test.ts ───────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn config_get_names_for_each_editable_row_the_verb_that_sets_it_with_the_value_in_values_place() {
    let ws = Ws::new();
    ws.db
        .conn()
        .execute(
            "UPDATE sessions SET model='anthropic/claude-opus-5.5:med' WHERE workspace=? AND name='Ann'",
            [KEY],
        )
        .unwrap();
    assert_eq!(
        ws.row("workspace.name").set.unwrap(),
        words(&["rename", "--project", KEY, "--name", VALUE])
    );
    // A role's model is the Roles API's, and a live session's its own: neither is a settings row.
    assert!(
        ws.rows()
            .iter()
            .all(|r| r.id != "workspace.model" && !r.id.starts_with("model.session."))
    );
}

#[test]
fn it_flags_what_applies_live_and_what_waits_for_a_restart() {
    let ws = Ws::new();
    assert_eq!(ws.row("workspace.name").applies, Applies::Live);
    let consumers = ws.row("capacity.job-consumers");
    assert_eq!(consumers.applies, Applies::Restart);
    assert_eq!(
        consumers.note,
        "For every workspace on this Mac: how many queued jobs (scans, backups, syncs) run at once. Read when overlordd \
         starts: a change holds only once overlordd restarts, which ends every session."
    );
    let token_source = ws.row("github.token-source");
    assert_eq!(token_source.applies, Applies::Live);
    assert!(
        token_source.note.contains("no restart"),
        "{}",
        token_source.note
    );
    let host_restart_rows = ws.rows().into_iter().filter(|r| {
        r.applies == Applies::Restart && crate::config::daemon::daemon_spec(&r.id).is_some()
    });
    for row in host_restart_rows {
        assert!(
            row.note.contains("restart"),
            "{} waits for a restart but its note does not say so: {:?}",
            row.id,
            row.note
        );
    }
    assert_eq!(ws.row("capacity.scale-in").applies, Applies::Live);
    assert_eq!(ws.row("panel.interval").applies, Applies::Live);
}

#[test]
fn the_chats_internal_notices_stay_hidden_until_set_on() {
    let ws = Ws::new();
    let row = ws.row("chat.internal-notices");
    assert_eq!(
        (row.section, row.value.as_deref(), row.default.as_deref()),
        (Section::Panel, Some("off"), Some("off"))
    );
    assert!(!internal_notices(&ws.db, KEY).unwrap());
    ws.set("chat.internal-notices", "on").unwrap();
    assert!(internal_notices(&ws.db, KEY).unwrap());
    let e = ws.set("chat.internal-notices", "maybe").unwrap_err();
    assert!(e.message().contains("on or off"), "{e:?}");
}

#[test]
fn config_set_sends_an_id_with_its_own_verb_to_it_and_refuses_one_it_does_not_list() {
    let ws = Ws::new();
    assert_eq!(
        ws.set("workspace.name", "x").unwrap_err().message(),
        format!("workspace.name has its own verb: overlord rename --project {KEY} --name x")
    );
    assert_eq!(
        ws.set("nope", "3").unwrap_err().message(),
        "no setting 'nope': overlord config get lists them"
    );
    assert_eq!(
        ws.set("workspace.model", "p/m").unwrap_err().message(),
        "no setting 'workspace.model': overlord config get lists them"
    );
}

/// An own verb that records the argv it ran.
#[derive(Default)]
struct Recorded(Mutex<Vec<Vec<String>>>);

impl OwnVerb for Recorded {
    fn run(&self, argv: &[String]) -> Result<(), Error> {
        self.0.lock().unwrap().push(argv.to_vec());
        Ok(())
    }
}

#[test]
fn a_row_with_its_own_verb_runs_it_when_the_writer_holds_one() {
    let ws = editable_ws();
    let own = Recorded::default();
    let writer = Writer {
        own_verb: Some(&own),
        ..Writer::default()
    };
    set_setting(&ws.db, ws.env(), KEY, "workspace.name", "Vale", T0, &writer).unwrap();
    assert_eq!(
        *own.0.lock().unwrap(),
        [words(&["rename", "--project", KEY, "--name", "Vale"])]
    );
}

#[test]
fn a_land_may_go_from_five_minutes_to_a_day_without_progress() {
    let ws = Ws::new();
    assert_eq!(
        ws.set("merge.ticket-ttl-minutes", "1441")
            .unwrap_err()
            .message(),
        "'Minutes a land may go without progress' takes a whole number from 5 to 1440, not '1441'"
    );
    assert!(ws.set("merge.ticket-ttl-minutes", "4").is_err());
    assert_eq!(
        ws.set("merge.ticket-ttl-minutes", "1440")
            .unwrap()
            .value
            .as_deref(),
        Some("1440")
    );
}

#[test]
fn a_vocabulary_override_wins_over_the_default_words_and_empty_goes_back() {
    let ws = Ws::new();
    let v0 = vocabulary(&ws.db, KEY).unwrap();
    assert_eq!(
        (
            word(&v0, TermId::Ticket, Say::MANY),
            word(&v0, TermId::MainSession, Say::ONE)
        ),
        ("tasks".to_owned(), "main session".to_owned())
    );
    assert_eq!(
        ws.row("sessions.mcp.worker").label,
        "MCP servers of the sessions"
    );
    ws.set("vocab.main-session", "regent|regents").unwrap();
    ws.set("vocab.session", "knight").unwrap();
    let v = vocabulary(&ws.db, KEY).unwrap();
    assert_eq!(word(&v, TermId::Ticket, Say::MANY), "tasks");
    assert_eq!(word(&v, TermId::MainSession, Say::MANY), "regents");
    let main_session = ws.row("vocab.main-session");
    assert_eq!(
        (main_session.source.as_str(), main_session.value.as_deref()),
        ("settings table", Some("regent"))
    );
    let ticket = ws.row("vocab.ticket");
    assert_eq!(
        (ticket.source.as_str(), ticket.value.as_deref()),
        ("default", Some("task"))
    );
    // Every other row speaks the workspace's words too.
    assert_eq!(
        ws.row("sessions.mcp.worker").label,
        "MCP servers of the knights"
    );
    ws.set("vocab.main-session", "").unwrap();
    assert_eq!(
        word(
            &vocabulary(&ws.db, KEY).unwrap(),
            TermId::MainSession,
            Say::ONE
        ),
        "main session"
    );
}

#[test]
fn a_term_that_is_no_term_is_refused_and_the_stored_words_stay() {
    let ws = Ws::new();
    for (id, value) in [
        ("vocab.preset", "default"),
        ("vocab.ticket", "a|b|c"),
        ("vocab.ticket", "|quests"),
        ("vocab.ticket", "{MAIN}"),
        ("vocab.ticket", &"x".repeat(41)),
        ("vocab.nonsense", "x"),
        ("vocab.janitor", "x"),
    ] {
        assert!(ws.set(id, value).is_err(), "{id} {value}");
    }
    assert_eq!(
        word(&vocabulary(&ws.db, KEY).unwrap(), TermId::Ticket, Say::ONE),
        "task"
    );
}

// ── settings-editable.test.ts ───────────────────────────────────────────────────────────────────────────────────────

fn editable_ws() -> Ws {
    let ws = Ws::new();
    ws.db
        .conn()
        .execute(
            "INSERT INTO role_models (workspace, role, model, effort, set_ts) VALUES (?, 'lead', 'anthropic/claude-opus-5.5', 'high', 0)",
            [KEY],
        )
        .unwrap();
    ws
}

fn has_editor(row: &Setting) -> bool {
    row.set.is_some() || row.toggle.is_some() || row.stdin_set.is_some() || row.key.is_some()
}

#[test]
fn no_two_rows_carry_the_same_id() {
    let ws = editable_ws();
    let rows = ws.rows();
    assert!(rows.len() > 50, "{}", rows.len());
    let mut ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    ids.sort_unstable();
    let twice: Vec<&str> = ids
        .windows(2)
        .filter(|w| w[0] == w[1])
        .map(|w| w[0])
        .collect();
    assert!(twice.is_empty(), "these rows show twice: {twice:?}");
}

#[test]
fn every_stored_setting_is_listed_so_its_write_answers_its_row() {
    let ws = editable_ws();
    let listed: Vec<String> = ws.rows().into_iter().map(|r| r.id).collect();
    let unlisted: Vec<&str> = crate::config::stored::STORED
        .iter()
        .map(|spec| spec.id)
        .filter(|id| !listed.iter().any(|l| l == id))
        .collect();
    assert!(
        unlisted.is_empty(),
        "stored settings `config set` writes but `config get` does not list (their write answers `vanished`): {unlisted:?}"
    );
}

#[test]
fn github_user_is_listed_under_merge_set_reads_back_and_empty_forgets_it() {
    use crate::merge::policy::{GITHUB_USER, github_user};
    let ws = Ws::new();
    let unset = ws.row(GITHUB_USER);
    assert_eq!(unset.section, Section::Merge);
    assert_eq!(unset.label, "Your GitHub login");
    assert_eq!(unset.value.as_deref(), Some(""));
    let set = ws.set(GITHUB_USER, "loup-peluso").unwrap();
    assert_eq!(set.value.as_deref(), Some("loup-peluso"));
    assert_eq!(set.source, "settings table");
    assert_eq!(set.label, "Your GitHub login");
    assert_eq!(ws.row(GITHUB_USER).value.as_deref(), Some("loup-peluso"));
    assert_eq!(
        github_user(&ws.db, KEY).unwrap().as_deref(),
        Some("loup-peluso")
    );
    let e = ws.set(GITHUB_USER, "two words").unwrap_err();
    assert!(e.message().contains("GitHub login"), "{e}");
    assert_eq!(ws.row(GITHUB_USER).value.as_deref(), Some("loup-peluso"));
    assert_eq!(ws.set(GITHUB_USER, "").unwrap().value.as_deref(), Some(""));
    assert_eq!(github_user(&ws.db, KEY).unwrap(), None);
    ws.set(GITHUB_USER, "loup-peluso").unwrap();
    assert_eq!(ws.unset(GITHUB_USER).unwrap().value.as_deref(), Some(""));
    assert_eq!(github_user(&ws.db, KEY).unwrap(), None);
}

#[test]
fn every_setting_has_an_editor() {
    let ws = editable_ws();
    let rows = ws.rows();
    assert!(rows.len() > 50, "{}", rows.len());
    let mut read_only: Vec<&str> = crate::config::settings::read_only_ids().collect();
    read_only.sort_unstable();
    let mut none: Vec<&str> = rows
        .iter()
        .filter(|r| !has_editor(r))
        .map(|r| r.id.as_str())
        .collect();
    none.sort_unstable();
    // Only the host settings no `config set` reaches go without one: the page shows them read-only.
    assert_eq!(none, read_only);
}

#[test]
fn every_setting_only_the_main_may_change_from_the_cli_is_written_by_its_callers_own_hand() {
    let ws = editable_ws();
    let rows = ws.rows();
    let gated: Vec<&Setting> = rows
        .iter()
        .filter(|r| r.set.is_some() && MAIN_ONLY.iter().any(|(prefix, _)| r.id.starts_with(prefix)))
        .collect();
    assert_ne!(gated.len(), 0);
    let undirect: Vec<&str> = gated
        .iter()
        .filter(|r| !r.direct)
        .map(|r| r.id.as_str())
        .collect();
    assert!(undirect.is_empty(), "{undirect:?}");
    assert!(!ws.row("capacity.scale-in").direct);
}

#[test]
fn every_setting_set_through_config_set_takes_its_own_value_back() {
    let mut ws = editable_ws();
    ws.with_key();
    let rows: Vec<Setting> = ws
        .rows()
        .into_iter()
        .filter(|r| {
            r.set
                .as_ref()
                .is_some_and(|s| s[0] == "config" && s[1] == "set")
                && r.draft.is_none()
                && !matches!(r.control, Control::Allowlist { .. })
        })
        .collect();
    assert!(rows.len() > 30, "{}", rows.len());
    let refused: Vec<String> = rows
        .iter()
        .filter_map(|r| {
            ws.set(&r.id, r.value.as_deref().unwrap_or(""))
                .err()
                .map(|e| format!("{}: {}", r.id, e.message()))
        })
        .collect();
    assert!(refused.is_empty(), "{refused:?}");
}

#[test]
fn a_daemon_setting_lands_in_overlordd_json_and_beats_the_environment_empty_gives_it_back() {
    let mut ws = Ws::new();
    ws.with_env("OVERLORD_JOB_CONSUMERS", "5");
    assert_eq!(ws.row("capacity.job-consumers").value.as_deref(), Some("5"));
    ws.set("capacity.job-consumers", "3").unwrap();
    let row = ws.row("capacity.job-consumers");
    let path = DaemonFile::of(ws.env())
        .path()
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        (row.source.as_str(), row.value.as_deref()),
        (path.as_str(), Some("3"))
    );
    assert!(
        ws.set("capacity.job-consumers", "-1")
            .unwrap_err()
            .message()
            .contains("whole number")
    );
    ws.set("capacity.job-consumers", "").unwrap();
    assert_eq!(ws.row("capacity.job-consumers").value.as_deref(), Some("5"));
}

#[test]
fn the_processing_queues_switch_is_off_by_default_and_takes_on_or_off_only() {
    let ws = Ws::new();
    assert_eq!(ws.row("processes.enabled").value.as_deref(), Some("off"));
    ws.set("processes.enabled", "on").unwrap();
    assert_eq!(ws.row("processes.enabled").value.as_deref(), Some("on"));
    assert!(
        ws.set("processes.enabled", "maybe")
            .unwrap_err()
            .message()
            .contains("on or off")
    );
    ws.set("processes.enabled", "").unwrap();
    assert_eq!(ws.row("processes.enabled").value.as_deref(), Some("off"));
}

#[test]
fn the_upgrade_mac_session_rows_are_refused() {
    let ws = Ws::new();
    let rows = ws.rows();
    assert!(
        ids(&rows)
            .iter()
            .all(|id| !id.starts_with("upgrade.mac-agent"))
    );
    assert!(ws.set("upgrade.mac-agent", "x").unwrap_err().is_refusal());
}

#[test]
fn a_backup_recipient_that_is_no_age_key_is_refused_and_its_row_warns_before_the_change() {
    let ws = Ws::new();
    assert!(
        ws.set("backup.recipient", "age1nope")
            .unwrap_err()
            .message()
            .contains("age public key")
    );
    let row = ws.row("backup.recipient");
    assert!(row.warning.unwrap().contains("unreadable"));
    assert!(row.direct);
}

#[test]
fn every_rows_control_is_one_its_editor_can_drive() {
    let ws = editable_ws();
    let drivable = |row: &Setting| -> bool {
        match &row.control {
            Control::Switch => row.toggle.is_some() || row.set.is_some(),
            Control::Enum { values } => {
                row.set.is_some() && values.contains(&row.value.clone().unwrap_or_default())
            }
            Control::Submenu { options } => {
                row.set.is_some() && options.iter().any(|o| Some(&o.value) == row.value.as_ref())
            }
            Control::Action { .. } => row.key.is_some(),
            Control::Secret => row.sealed.is_some(),
            Control::Prompt => row.set.is_some() && row.unset.is_some() && row.prompt.is_some(),
            _ => row.set.is_some() || row.stdin_set.is_some(),
        }
    };
    let read_only: Vec<&str> = crate::config::settings::read_only_ids().collect();
    let bad: Vec<String> = ws
        .rows()
        .iter()
        .filter(|r| !read_only.contains(&r.id.as_str()) && !drivable(r))
        .map(|r| format!("{}:{:?}", r.id, r.control))
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
}

#[test]
fn every_row_with_a_default_has_an_unset_and_every_condition_names_a_row() {
    let ws = editable_ws();
    let all = ws.rows();
    let no_unset: Vec<&str> = all
        .iter()
        .filter(|r| r.default.is_some() && r.unset.is_none())
        .map(|r| r.id.as_str())
        .collect();
    assert!(no_unset.is_empty(), "{no_unset:?}");
    let known = ids(&all);
    let dangling: Vec<&str> = all
        .iter()
        .filter(|r| {
            r.when
                .as_ref()
                .is_some_and(|w| !known.contains(&w.id.as_str()))
        })
        .map(|r| r.id.as_str())
        .collect();
    assert!(dangling.is_empty(), "{dangling:?}");
}

#[test]
fn a_missing_backup_identity_file_is_refused_not_a_crash() {
    let ws = Ws::new();
    assert!(
        ws.set("backup.identity", "/nonexistent/key.txt")
            .unwrap_err()
            .is_refusal()
    );
}

#[test]
fn a_malformed_overlordd_json_leaves_its_rows_unreadable_refuses_writes_and_keeps_the_file() {
    let ws = Ws::new();
    let path = DaemonFile::of(ws.env()).path().to_path_buf();
    std::fs::write(&path, "{").unwrap();
    let row = ws.row("capacity.job-consumers");
    assert_eq!(row.value.as_deref(), Some(""));
    assert!(row.set.is_none());
    assert!(row.note.contains("by hand"));
    // The Secrets section's key comes from the same file: one unreadable key row.
    assert_eq!(ws.row("secret.key").source, "unreadable");
    assert!(
        ws.set("capacity.job-consumers", "3")
            .unwrap_err()
            .message()
            .contains("is malformed")
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{");
}

#[test]
fn config_unset_gives_every_family_its_default_back() {
    let ws = Ws::new();
    ws.set("capacity.scale-in", "7").unwrap();
    ws.set("panel.usage-reset", "delta").unwrap();
    ws.set("vocab.main-session", "regent").unwrap();
    ws.set("capacity.job-consumers", "9").unwrap();
    ws.set("panel.section.pins", "off").unwrap();
    for id in [
        "capacity.scale-in",
        "panel.usage-reset",
        "vocab.main-session",
        "capacity.job-consumers",
        "panel.section.pins",
    ] {
        let row = ws.unset(id).unwrap();
        assert_eq!((id, row.value.clone()), (id, row.default.clone()));
    }
}

#[test]
fn config_unset_refuses_a_row_with_no_default() {
    let ws = editable_ws();
    assert!(
        ws.unset("workspace.name")
            .unwrap_err()
            .message()
            .contains("has no default")
    );
}

// ── section-flags.test.ts ───────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn every_section_flag_has_its_own_default_a_toggle_and_only_on_off_is_taken() {
    let ws = Ws::new();
    let on = |flag: PanelFlag| {
        section_flags(&ws.db, KEY)
            .unwrap()
            .into_iter()
            .find(|(f, _)| *f == flag)
            .unwrap()
            .1
    };
    // The section-visibility preferences are on until a row says off; an experimental flag is off until one says on.
    for flag in PanelFlag::SECTIONS {
        assert!(on(flag), "{flag:?}");
    }
    for flag in PanelFlag::EXPERIMENTAL {
        assert!(!on(flag), "{flag:?}");
    }
    let rows: Vec<Setting> = ws
        .rows()
        .into_iter()
        .filter(|r| r.id.starts_with("panel.section."))
        .collect();
    assert_eq!(ids(&rows), PanelFlag::ALL.map(PanelFlag::id));
    assert!(rows.iter().all(|r| {
        let flag = PanelFlag::ALL.into_iter().find(|f| f.id() == r.id).unwrap();
        let on = flag.fallback() == "on";
        r.section == Section::Panel
            && r.toggle.as_ref().is_some_and(|t| t.enabled == on)
            && r.value.as_deref() == Some(flag.fallback())
    }));
    let written = ws.set("panel.section.pins", "off").unwrap();
    assert_eq!(written.value.as_deref(), Some("off"));
    let toggle = written.toggle.unwrap();
    assert!(!toggle.enabled);
    assert_eq!(toggle.on.last().map(String::as_str), Some("on"));
    let flags: BTreeMap<_, _> = section_flags(&ws.db, KEY).unwrap().into_iter().collect();
    assert_eq!(
        (flags[&PanelFlag::Pins], flags[&PanelFlag::Todos]),
        (false, true)
    );
    // An experimental flag flips on the same way and reads back on.
    let written = ws.set("panel.section.progress", "on").unwrap();
    assert_eq!(written.value.as_deref(), Some("on"));
    assert!(written.toggle.unwrap().enabled);
    assert!(
        section_flags(&ws.db, KEY)
            .unwrap()
            .into_iter()
            .find(|(f, _)| *f == PanelFlag::Progress)
            .unwrap()
            .1
    );
    assert!(
        ws.set("panel.section.pins", "hidden")
            .unwrap_err()
            .is_refusal()
    );
    assert!(
        ws.set("panel.section.tickets", "off")
            .unwrap_err()
            .is_refusal()
    );
}

// ── config-stored.test.ts ───────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn stored_settings_read_their_default_until_set_then_the_stored_value_and_the_page_shows_which() {
    let ws = Ws::new();
    let before = ws.row("capacity.scale-in");
    assert_eq!(before.source, "settings table (unset: default 15)");
    assert_eq!(before.value.as_deref(), Some("15"));
    let row = ws.set("capacity.scale-in", "5").unwrap();
    assert_eq!(
        (row.applies, row.source.as_str(), row.value.as_deref()),
        (Applies::Live, "settings table", Some("5"))
    );
    assert!(ws.rows().iter().all(|r| r.id != "capacity.running"));
    assert_eq!(ws.row("capacity.scale-in").default.as_deref(), Some("15"));
}

#[test]
fn stored_settings_refuse_anything_but_a_whole_number_at_or_above_their_floor_and_store_nothing() {
    let ws = Ws::new();
    for (id, value) in [("capacity.scale-in", "0"), ("capacity.scale-in", "1.5")] {
        let e = ws.set(id, value).unwrap_err();
        assert!(e.message().contains("takes a whole number"), "{id}: {e:?}");
    }
    assert_eq!(
        ws.row("capacity.scale-in").source,
        "settings table (unset: default 15)"
    );
    assert!(
        ws.set("capacity.scale-in", "x")
            .unwrap_err()
            .message()
            .ends_with("takes a whole number of at least 1, not 'x'")
    );
}

#[test]
fn roles_hold_each_role_s_access_and_the_names_models_the_one_shot_models_and_sessions_the_pool() {
    let ws = Ws::new();
    for id in [
        "sessions.mcp.worker",
        "sessions.skills.lead",
        "workspace.name",
        "user.name",
    ] {
        assert_eq!((id, ws.row(id).section), (id, Section::Roles));
    }
    for id in [
        "footprint.model",
        "watchers.model",
        "navigator.model",
        "model.fallback",
        "anthropic429.mimic",
    ] {
        assert_eq!((id, ws.row(id).section), (id, Section::Models));
    }
    for id in [
        "reviewers.pool_size",
        "watchers.enabled",
        "watchers.interval",
    ] {
        assert_eq!((id, ws.row(id).section), (id, Section::Sessions));
    }
}

#[test]
fn the_watchers_model_takes_only_mimic_models() {
    let ws = Ws::new();
    for other in ["openai/gpt-5", "anthropic/claude-haiku-5-5:high"] {
        let refused = ws.set("watchers.model", other).unwrap_err();
        assert!(
            refused.message().contains("only mimic/ models"),
            "{}",
            refused.message()
        );
    }
    let refused = ws
        .set("watchers.model", "mimic/claude-haiku-5-5:minimal")
        .unwrap_err();
    assert!(
        refused.message().contains("low, medium"),
        "{}",
        refused.message()
    );
    for model in ["mimic/claude-haiku-5-5:high", "mimic/auto-eco"] {
        assert_eq!(
            ws.set("watchers.model", model).unwrap().value.as_deref(),
            Some(model)
        );
    }
}

#[test]
fn a_footprint_model_is_any_model() {
    let ws = Ws::new();
    assert_eq!(
        ws.row("footprint.model").control,
        Control::Model {
            off: None,
            enforce: None,
        }
    );
    assert_eq!(
        ws.row("model.fallback").control,
        Control::Model {
            off: Some("off".to_owned()),
            enforce: None,
        }
    );
    for model in ["mimic/auto", "mistral/x", "openai/gpt-x"] {
        ws.set("footprint.model", model).unwrap();
        assert_eq!(
            stored_text(&ws.db, KEY, "footprint.model", "").unwrap(),
            model
        );
    }
}

#[test]
fn the_429_watch_rows_are_a_mimic_switch_and_a_cooldown_of_five_minutes_or_more() {
    let ws = Ws::new();
    let mimic = ws.row("anthropic429.mimic");
    assert_eq!(mimic.control, Control::Switch);
    assert_eq!(mimic.section, Section::Models);
    assert_eq!(mimic.value.as_deref(), Some("on"));
    assert_eq!(mimic.label, "Watch Anthropic rate limits through Mimic");
    let cooldown = ws.row("anthropic429.cooldown_minutes");
    assert_eq!(cooldown.section, Section::Models);
    assert_eq!(cooldown.value.as_deref(), Some("15"));
    assert!(ws.set("anthropic429.cooldown_minutes", "4").is_err());
    assert_eq!(
        ws.set("anthropic429.cooldown_minutes", "10")
            .unwrap()
            .value
            .as_deref(),
        Some("10")
    );
    assert_eq!(
        ws.set("anthropic429.mimic", "off")
            .unwrap()
            .value
            .as_deref(),
        Some("off")
    );
    assert_eq!(
        ws.unset("anthropic429.mimic").unwrap().value.as_deref(),
        Some("on")
    );
}

// ── the dropped rows and the slots ──────────────────────────────────────────────────────────────────────────────────

const DROPPED: [&str; 10] = [
    "capacity.running",
    "roles.coordinator.enabled",
    "roles.researcher.enabled",
    "roles.pipeline.enforce",
    "janitor.scope.mac",
    "aws.region",
    "aws.role.admin",
    "aws.roles",
    "gcp.project",
    "lead.digest-minutes",
];

#[test]
fn the_dropped_rows_are_gone_refused_as_unknown_and_a_ts_row_under_one_changes_no_read() {
    let ws = Ws::new();
    let before = serde_json::to_value(ws.rows()).unwrap();
    for id in DROPPED {
        assert!(!ids(&ws.rows()).contains(&id), "{id}");
        let unknown = format!("no setting '{id}': overlord config get lists them");
        assert_eq!(ws.set(id, "on").unwrap_err().message(), unknown);
        assert_eq!(ws.unset(id).unwrap_err().message(), unknown);
        store_value(&ws.db, KEY, id, "off", T0).unwrap();
    }
    store_value(&ws.db, KEY, "vocab.janitor", "sweeper", T0).unwrap();
    store_value(&ws.db, KEY, "vocab.role.builder", "maker", T0).unwrap();
    assert_eq!(serde_json::to_value(ws.rows()).unwrap(), before);
}

#[test]
fn the_admin_merge_ladder_is_a_submenu_of_five_levels_on_by_default_and_main_only() {
    let ws = Ws::new();
    let row = ws.row("merge.admin");
    assert_eq!(row.section, Section::Merge);
    assert_eq!(row.value.as_deref(), Some("on"));
    assert_eq!(row.default.as_deref(), Some("on"));
    // The five levels, in the user's order, each described: a submenu, not a switch or a bare enum.
    let Control::Submenu { ref options } = row.control else {
        panic!("merge.admin is a submenu: {:?}", row.control);
    };
    assert_eq!(
        options.iter().map(|o| o.value.as_str()).collect::<Vec<_>>(),
        [
            "on",
            "ask-every-time",
            "ask-until-revoked",
            "ask-once",
            "off"
        ]
    );
    assert!(options.iter().all(|o| o.description.is_some()));
    // Main only (`MAIN_ONLY` names `merge.`), so the page writes it itself.
    assert!(row.direct);
    for value in ["sometimes", "", "ON"] {
        let e = ws.set("merge.admin", value).unwrap_err();
        assert!(e.message().contains("takes"), "{value:?}: {e}");
    }
    for level in ["ask-every-time", "ask-until-revoked", "ask-once", "off"] {
        assert_eq!(
            ws.set("merge.admin", level).unwrap().value.as_deref(),
            Some(level)
        );
    }
    assert_eq!(
        ws.unset("merge.admin").unwrap().value.as_deref(),
        Some("on")
    );
}

#[test]
fn node_placement_rows_sit_under_nodes_at_one_hour_and_five_gib() {
    let ws = Ws::new();
    for (id, default) in [
        ("nodes.placement.long-task-minutes", "60"),
        ("nodes.placement.min-disk-free-gib", "5"),
    ] {
        let row = ws.row(id);
        assert_eq!(row.section, Section::Nodes, "{id}");
        assert_eq!(row.value.as_deref(), Some(default), "{id}");
        assert_eq!(row.default.as_deref(), Some(default), "{id}");
    }
    assert!(ws.set("nodes.placement.long-task-minutes", "0").is_err());
    assert!(ws.set("nodes.placement.min-disk-free-gib", "-1").is_err());
    assert_eq!(
        ws.set("nodes.placement.long-task-minutes", "120")
            .unwrap()
            .value
            .as_deref(),
        Some("120")
    );
    assert_eq!(
        ws.set("nodes.placement.min-disk-free-gib", "0")
            .unwrap()
            .value
            .as_deref(),
        Some("0")
    );
    assert_eq!(
        ws.unset("nodes.placement.long-task-minutes")
            .unwrap()
            .value
            .as_deref(),
        Some("60")
    );
}

#[test]
fn the_replica_generated_list_sits_under_nodes_refuses_an_unusable_list_and_keeps_an_empty_one() {
    let ws = Ws::new();
    let id = crate::node::replica::GENERATED_SETTING;
    let row = ws.row(id);
    assert_eq!(row.section, Section::Nodes);
    assert_eq!(
        row.default.as_deref(),
        Some(crate::node::replica::GENERATED_DEFAULT)
    );
    assert!(ws.set(id, r#"[{"glob":"x/","kind":"secrets"}]"#).is_err());
    assert!(ws.set(id, "target/").is_err());
    let list = r#"[{"glob":"target/","kind":"build_output"}]"#;
    assert_eq!(ws.set(id, list).unwrap().value.as_deref(), Some(list));
    assert_eq!(
        ws.set(id, "").unwrap().value.as_deref(),
        Some(""),
        "empty is a list of its own: every file travels"
    );
}

#[test]
fn the_admin_merge_window_shows_only_beside_the_level_that_uses_it() {
    let ws = Ws::new();
    let window = ws.row("merge.admin.window-minutes");
    assert_eq!(window.section, Section::Merge);
    assert_eq!(window.value.as_deref(), Some("1440"));
    assert_eq!(window.default.as_deref(), Some("1440"));
    assert_eq!(window.label, "Ask once until revoked: minutes a yes lasts");
    let when = window.when.expect("shown beside its level alone");
    assert_eq!(
        (when.id.as_str(), &when.test),
        ("merge.admin", &WhenTest::Is("ask-until-revoked".to_owned()))
    );
    assert!(ws.set("merge.admin.window-minutes", "0").is_err());
    assert_eq!(
        ws.set("merge.admin.window-minutes", "60")
            .unwrap()
            .value
            .as_deref(),
        Some("60")
    );
}

#[test]
fn the_usage_bar_s_reset_mode_is_absolute_by_default_delta_once_set_and_refuses_any_other_word() {
    let ws = Ws::new();
    let row = ws.row("panel.usage-reset");
    assert_eq!(row.section, Section::Panel);
    assert_eq!(row.source, "settings table (unset: default absolute)");
    assert_eq!(row.value.as_deref(), Some("absolute"));
    assert_eq!(row.label, "Usage bar: next reset as");
    assert!(matches!(row.control, Control::Submenu { ref options } if options.len() == 2));
    let read = || {
        stored_choice(
            &ws.db,
            KEY,
            "panel.usage-reset",
            USAGE_RESETS,
            USAGE_RESET_DEFAULT,
        )
        .unwrap()
    };
    assert_eq!(read(), "absolute");
    for value in ["Delta", "relative", "", "1"] {
        let e = ws.set("panel.usage-reset", value).unwrap_err();
        assert!(
            e.message()
                .contains("'Usage bar: next reset as' takes absolute or delta"),
            "{value:?}: {e}"
        );
    }
    assert_eq!(
        ws.row("panel.usage-reset").source,
        "settings table (unset: default absolute)"
    );
    ws.set("panel.usage-reset", " delta ").unwrap();
    let row = ws.row("panel.usage-reset");
    assert_eq!(
        (row.source.as_str(), row.value.as_deref()),
        ("settings table", Some("delta"))
    );
    assert_eq!(read(), "delta");
}

#[test]
fn is_dropped_setting_names_the_rows_the_imports_skip() {
    for id in DROPPED.iter().chain(&[
        "vocab.janitor",
        "vocab.step.planning",
        "vocab.state.ticket.queued",
    ]) {
        assert!(is_dropped_setting(id), "{id}");
    }
    for id in [
        "vocab.main-session",
        "vocab.state.ticket.open",
        "vigie.enabled",
        "vigie.url",
        "panel.section.todos",
        "panel.usage-reset",
    ] {
        assert!(!is_dropped_setting(id), "{id}");
    }
}

/// The one merge control of the Merge section's head: no slot is called by default.
const AUTO_MERGE: &str = "merge.auto-merge";

#[test]
fn the_rows_come_in_their_fixed_order_with_the_schedules_in_their_place() {
    let ws = Ws::new();
    crate::cron::index::add(
        &ws.db,
        KEY,
        &crate::cron::index::CronRowInput {
            name: "scan",
            schedule: "0 * * * *",
            action: "backup.run",
            args: &json!({}),
        },
        T0,
    )
    .unwrap();
    let rows = ws.rows();
    let all = ids(&rows);
    let at = |id: &str| {
        all.iter()
            .position(|x| *x == id)
            .unwrap_or_else(|| panic!("no {id}"))
    };
    // Proposal A's order: the groups in page order, and in each the decisions, then free text, then the timers.
    let order = [
        "anthropic429.mimic",
        "model.fallback",
        "mimic.url",
        "anthropic429.cooldown_minutes",
        "sessions.browser.lead",
        "sessions.mcp.lead",
        "prompt.voice",
        "prompt.chat-titles",
        "workspace.name",
        "user.name",
        "watchers.enabled",
        "reviewers.pool_size",
        "capacity.scale-in",
        "watchers.interval",
        "worktree.root",
        "supervisor.stall.hung-minutes",
        "merge.callable-pin-seconds",
        AUTO_MERGE,
        "github.token-source",
        "supervisor.stuck-minutes",
        "secret.key",
        "secrets.cooldown-seconds",
        "OVERLORD_AUTH_ALLOW",
        "nodes.replica.generated",
        "memory.sessions",
        "otel.enabled",
        "cron.scan",
        "backup.target",
        "upgrade.no-result-seconds",
        "vigie.enabled",
        "plugins.enabled",
        "vigie.token",
        "browser.socket",
        "navigator.titles",
        "panel.section.roles",
        "panel.section.progress",
        "panel.interval",
        "vocab.workspace",
        "vocab.time.now",
        "processes.enabled",
        "processes.run-max-seconds",
        "OVERLORD_WEB_DIST",
    ];
    let positions: Vec<usize> = order.iter().map(|id| at(id)).collect();
    assert!(
        positions.windows(2).all(|w| w[0] < w[1]),
        "{order:?} at {positions:?}"
    );
    assert_eq!(all.last(), Some(&"OVERLORD_WEB_DIST"));
    // `merge.auto-merge` is `no` until set, takes yes, no, ask or deploys-ask, and its unset gives `no` back.
    assert_eq!(ws.row(AUTO_MERGE).value.as_deref(), Some("no"));
    for option in ["yes", "ask", "deploys-ask", "no"] {
        assert_eq!(
            ws.set(AUTO_MERGE, option).unwrap().value.as_deref(),
            Some(option)
        );
    }
    assert!(ws.set(AUTO_MERGE, "maybe").is_err());
    assert_eq!(ws.unset(AUTO_MERGE).unwrap().value.as_deref(), Some("no"));
    let mut sections: Vec<Section> = Vec::new();
    for row in &rows {
        if sections.last() != Some(&row.section) {
            sections.push(row.section);
        }
    }
    assert_eq!(sections, Section::ALL);
}

// ── telemetry/config.test.ts ────────────────────────────────────────────────────────────────────────────────────────

#[test]
fn telemetry_config_is_none_until_otel_enabled_is_on_then_reads_every_row_with_the_specs_defaults()
{
    let world = World::new();
    let env = &world.env;
    let file = DaemonFile::of(env);
    assert_eq!(telemetry_config(env, T0).unwrap(), None);
    file.write("OVERLORD_OTEL_ENABLED", "on").unwrap();
    assert_eq!(
        telemetry_config(env, T0).unwrap(),
        Some(TelemetryConfig {
            endpoint: "http://localhost:4318".to_owned(),
            protocol: "http/protobuf".to_owned(),
            service_name: "overlord".to_owned(),
            sample_ratio: 1.0,
            headers: BTreeMap::new(),
            logs: false,
        })
    );
    file.write("OTEL_EXPORTER_OTLP_PROTOCOL", "grpc").unwrap();
    file.write("OTEL_TRACES_SAMPLER_ARG", "0.25").unwrap();
    let config = telemetry_config(env, T0).unwrap().unwrap();
    assert_eq!(
        (
            config.endpoint.as_str(),
            config.protocol.as_str(),
            config.sample_ratio
        ),
        ("http://localhost:4317", "grpc", 0.25)
    );
}

#[test]
fn telemetry_config_refuses_a_protocol_the_spec_does_not_name() {
    let world = World::new();
    let file = DaemonFile::of(&world.env);
    file.write("OVERLORD_OTEL_ENABLED", "on").unwrap();
    file.write("OTEL_EXPORTER_OTLP_PROTOCOL", "udp").unwrap();
    assert!(
        telemetry_config(&world.env, T0)
            .unwrap_err()
            .message()
            .contains("otel.protocol takes")
    );
}

#[test]
fn the_headers_secret_parses_as_the_specs_k_v_list_percent_decoded() {
    let parsed = parse_headers("api-key=a%3Db, x-team = core ,").unwrap();
    assert_eq!(
        parsed,
        BTreeMap::from([
            ("api-key".to_owned(), "a=b".to_owned()),
            ("x-team".to_owned(), "core".to_owned())
        ])
    );
    assert!(
        parse_headers("novalue")
            .unwrap_err()
            .message()
            .contains("k=v pairs")
    );
}

#[test]
fn the_otel_rows_are_restart_rows_in_automation_checked_before_they_are_written_the_switch_toggles()
{
    let ws = Ws::new();
    let rows: Vec<Setting> = ws
        .rows()
        .into_iter()
        .filter(|r| r.id.starts_with("otel."))
        .collect();
    assert_eq!(
        ids(&rows),
        [
            "otel.enabled",
            "otel.logs",
            "otel.protocol",
            "otel.endpoint",
            "otel.service.name",
            "otel.sample_ratio"
        ]
    );
    assert!(
        rows.iter()
            .all(|r| r.applies == Applies::Restart && r.section == Section::Automation)
    );
    assert_eq!(rows[0].value.as_deref(), Some("off"));
    assert_eq!(
        rows[0]
            .toggle
            .as_ref()
            .unwrap()
            .on
            .last()
            .map(String::as_str),
        Some("on")
    );
    assert!(
        ws.set("otel.enabled", "yes")
            .unwrap_err()
            .message()
            .contains("on or off")
    );
    assert!(
        ws.set("otel.endpoint", "ftp://x")
            .unwrap_err()
            .message()
            .contains("http or https")
    );
    assert!(
        ws.set("otel.sample_ratio", "2")
            .unwrap_err()
            .message()
            .contains("0 to 1")
    );
    let on = ws.set("otel.enabled", "on").unwrap();
    assert_eq!(
        (on.value.as_deref(), on.toggle.unwrap().enabled),
        (Some("on"), true)
    );
}

#[test]
fn vigie_enabled_is_a_live_daemon_switch_off_by_default_that_turns_the_to_dos_on() {
    let ws = Ws::new();
    let row = ws.row("vigie.enabled");
    assert_eq!(
        (
            row.section,
            row.applies,
            row.value.as_deref(),
            row.default.as_deref()
        ),
        (
            Section::Integrations,
            Applies::Live,
            Some("off"),
            Some("off")
        )
    );
    assert_eq!(row.control, Control::Switch);
    let toggle = row.toggle.as_ref().unwrap();
    assert!(!toggle.enabled);
    assert_eq!(
        toggle.on,
        words(&[
            "config",
            "set",
            "--project",
            KEY,
            "--id",
            "vigie.enabled",
            "--value",
            "on"
        ])
    );
    assert!(!crate::vigie::config::enabled(ws.env()).unwrap());

    for bad in ["yes", "true", "1", "maybe"] {
        let refused = ws.set("vigie.enabled", bad).unwrap_err();
        assert!(
            refused.message().contains("on or off"),
            "{bad}: {refused:?}"
        );
    }
    assert!(!crate::vigie::config::enabled(ws.env()).unwrap());

    let on = ws.set("vigie.enabled", "on").unwrap();
    assert_eq!(on.value.as_deref(), Some("on"));
    assert!(on.toggle.unwrap().enabled);
    assert_eq!(
        DaemonFile::of(ws.env())
            .value("OVERLORD_VIGIE_ENABLED")
            .unwrap()
            .as_deref(),
        Some("on")
    );
    assert!(crate::vigie::config::enabled(ws.env()).unwrap());

    assert_eq!(
        ws.unset("vigie.enabled").unwrap().value.as_deref(),
        Some("off")
    );
    assert!(!crate::vigie::config::enabled(ws.env()).unwrap());
}

#[test]
fn while_vigie_is_off_integrations_holds_only_overlords_own_vigie_rows() {
    let ws = Ws::new();
    let rows = ws.rows();
    let vigie: Vec<&str> = rows
        .iter()
        .filter(|r| r.section == Section::Integrations && r.id.starts_with("vigie."))
        .map(|r| r.id.as_str())
        .collect();
    assert_eq!(
        vigie,
        [
            "vigie.enabled",
            "vigie.url",
            "vigie.home",
            "vigie.token",
            "vigie.webhook-key",
            "vigie.inbox-keep-days"
        ]
    );
    assert!(rows.iter().all(|r| r.part.as_deref() != Some("Scouts")));
    let ids = ids(&rows);
    for gone in [
        "prompt.reply-draft",
        "prompt.scout-scan",
        "prompt.calendar-order",
    ] {
        assert!(!ids.contains(&gone), "{gone}");
    }
}

#[test]
fn the_url_home_and_key_rows_of_vigie_set_and_unset_whether_it_is_on_or_off() {
    let ws = Ws::new();
    let url = ws.set("vigie.url", "http://localhost:7381/").unwrap();
    assert_eq!(url.value.as_deref(), Some("http://localhost:7381"));
    assert!(ws.set("vigie.url", "ftp://x").unwrap_err().is_refusal());
    assert!(ws.set("vigie.home", "relative").unwrap_err().is_refusal());
    assert_eq!(
        ws.set("vigie.home", "/perso/other")
            .unwrap()
            .value
            .as_deref(),
        Some("/perso/other")
    );
    assert_eq!(ws.set("vigie.home", "").unwrap().value.as_deref(), Some(""));
    assert_eq!(ws.row("vigie.token").value, None);
    assert_eq!(ws.row("vigie.webhook-key").value, None);
    assert!(ws.row("vigie.token").stdin_set.is_some());
}

#[test]
fn a_stored_setting_that_moved_to_vigie_is_an_unknown_id_to_set_and_to_unset() {
    let ws = Ws::new();
    for id in [
        "scout.model",
        "scout.fetch-limit",
        "scout.slack-max-calls",
        "scout.backfill-days",
        "todos.backend",
    ] {
        let want = format!("no setting '{id}': overlord config get lists them");
        assert_eq!(ws.set(id, "1").unwrap_err().message(), want, "set {id}");
        assert_eq!(ws.unset(id).unwrap_err().message(), want, "unset {id}");
        assert!(ws.rows().iter().all(|r| r.id != id), "{id}");
    }
}

// ── overlordd.json, as TS wrote it ──────────────────────────────────────────────────────────────────────────────────

/// `JSON.stringify(obj, null, 2)` and a newline, as TS's `writeKey` left it.
const TS_FILE: &str = "{\n  \"OVERLORD_JOB_CONSUMERS\": \"3\",\n  \"usage.name.acc-1|org-1\": \"the user perso\",\n  \"OTEL_SERVICE_NAME\": \"overlord-é\",\n  \"SOPS_AGE_KEY_FILE\": \"/k/keys.txt\"\n}\n";

#[test]
fn an_overlordd_json_written_by_ts_reads_and_a_rust_write_changes_only_its_key() {
    let world = World::new();
    let file = DaemonFile::of(&world.env);
    std::fs::write(file.path(), TS_FILE).unwrap();
    let env = world.env.clone().with("OTEL_SERVICE_NAME", "from-env");
    assert_eq!(
        crate::config::daemon_setting(&env, "OTEL_SERVICE_NAME")
            .unwrap()
            .as_deref(),
        Some("overlord-é")
    );
    assert_eq!(
        crate::config::daemon_setting(&env, "OVERLORD_JOB_CONSUMERS")
            .unwrap()
            .as_deref(),
        Some("3")
    );
    assert_eq!(crate::config::api_host(&env).unwrap(), "127.0.0.1");
    file.write("OVERLORD_JOB_CONSUMERS", "5").unwrap();
    file.write("OVERLORD_API_HOST", "0.0.0.0").unwrap();
    file.write("SOPS_AGE_KEY_FILE", "").unwrap();
    assert_eq!(
        std::fs::read_to_string(file.path()).unwrap(),
        "{\n  \"OVERLORD_JOB_CONSUMERS\": \"5\",\n  \"usage.name.acc-1|org-1\": \"the user perso\",\n  \"OTEL_SERVICE_NAME\": \"overlord-é\",\n  \"OVERLORD_API_HOST\": \"0.0.0.0\"\n}\n"
    );
    assert_eq!(crate::config::api_host(&env).unwrap(), "0.0.0.0");
    let mode = std::os::unix::fs::PermissionsExt::mode(
        &std::fs::metadata(file.path()).unwrap().permissions(),
    );
    assert_eq!(mode & 0o777, 0o600);
    assert!(
        file.write("usage.name.acc-1|org-1", "x")
            .unwrap_err()
            .message()
            .contains("not a daemon setting")
    );
}

#[test]
fn a_malformed_overlordd_json_is_refused_naming_it_and_left_unchanged() {
    let world = World::new();
    let file = DaemonFile::of(&world.env);
    for text in ["{", "[]", "{\"OVERLORD_JOB_CONSUMERS\": 3}"] {
        std::fs::write(file.path(), text).unwrap();
        let e = crate::config::daemon_setting(&world.env, "OVERLORD_JOB_CONSUMERS").unwrap_err();
        assert!(
            e.message()
                .starts_with(&format!("{} is malformed", file.path().display())),
            "{e:?}"
        );
        assert!(file.write("OVERLORD_JOB_CONSUMERS", "4").is_err());
        assert!(crate::config::api_host(&world.env).is_err());
        assert_eq!(std::fs::read_to_string(file.path()).unwrap(), text);
    }
}

#[test]
fn the_settings_json_keeps_tss_keys() {
    let ws = Ws::new();
    let row = serde_json::to_value(ws.row("panel.section.todos")).unwrap();
    assert_eq!(row["control"], json!({"k": "switch"}));
    assert_eq!(row["direct"], json!(true));
    assert!(row.get("set").is_none());
    // TS spreads `direct` last ({...row, direct: true}); the struct keeps it there.
    assert_eq!(
        row.as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>()
            .last()
            .map(String::as_str),
        Some("direct")
    );
    assert_eq!(
        row["toggle"]["on"].as_array().unwrap().last(),
        Some(&json!("on"))
    );
    let secret = serde_json::to_value(ws.row("secret.perso.NTFY_TOKEN")).unwrap();
    assert_eq!(secret["value"], json!(null));
    assert!(secret["stdinSet"].is_array());
    assert!(secret["sealed"]["usedBy"].is_array());
}

#[test]
fn concurrent_writes_to_overlordd_json_keep_every_key_and_leave_no_temporary_file() {
    let world = World::new();
    let env = &world.env;
    std::thread::scope(|scope| {
        for name in DAEMON_SETTINGS {
            scope.spawn(move || DaemonFile::of(env).write(name, "v").unwrap());
        }
    });
    let file = DaemonFile::of(env);
    for name in DAEMON_SETTINGS {
        assert_eq!(file.value(name).unwrap().as_deref(), Some("v"), "{name}");
    }
    let dir = file.path().parent().unwrap();
    let strays: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_string_lossy().ends_with(".tmp"))
        .collect();
    assert!(strays.is_empty(), "{strays:?}");
}

#[test]
fn config_set_refuses_a_secret_row_as_read_only_and_stores_nothing() {
    let ws = Ws::new();
    let id = "secret.perso.NTFY_TOKEN";
    let before = ws.row(id);
    let refused = ws.set(id, "tk_value").unwrap_err();
    assert_eq!(
        refused.message(),
        format!("{id} is read-only here ({})", before.source)
    );
    assert_eq!(ws.row(id), before);
}

// ── the timeout policy ──────────────────────────────────────────────────────────────────────────────────────────────

/// The idleness rows (docs/specs/2026-12-17-agent-idleness.md): counts and a list beside durations, so they are not
/// timeout-policy rows (`TIMEOUT_STORED`), and have their own table.
const IDLENESS_ROWS: [(&str, &str); 8] = [
    ("idleness.gate-grace-seconds", "20"),
    ("idleness.review-check-minutes", "15"),
    ("idleness.review-nudges", "3"),
    ("idleness.review-stuck-minutes", "15"),
    ("idleness.probe-timeout-seconds", "60"),
    ("idleness.probe-broken-runs", "2"),
    ("idleness.local-jobs-bound-minutes", "120"),
    ("idleness.rescue-models", "deepseek*flash, glm*flash"),
];

#[test]
fn the_idleness_rows_show_their_defaults_take_a_value_and_reset() {
    let ws = Ws::new();
    for (id, default) in IDLENESS_ROWS {
        assert_eq!(ws.row(id).default.as_deref(), Some(default), "{id}");
        assert_eq!(ws.row(id).section, Section::Supervision, "{id}");
        let changed = if id == "idleness.rescue-models" {
            "x*y"
        } else {
            "7"
        };
        ws.set(id, changed).unwrap();
        assert_eq!(ws.row(id).value.as_deref(), Some(changed), "{id}");
        assert_eq!(
            ws.unset(id).unwrap().value.as_deref(),
            Some(default),
            "{id}"
        );
        if id != "idleness.rescue-models" {
            assert!(ws.set(id, "0").is_err(), "{id} took 0");
        }
    }
}

/// The 17 timeout-policy rows stored per workspace, each with its code default in the unit its id names.
pub(crate) const TIMEOUT_STORED: [(&str, i64); 17] = {
    use crate::config::stored::*;
    [
        (NO_TURN_SETTING, NO_TURN_SECONDS),
        (NO_TURN_RED_SETTING, NO_TURN_RED_SECONDS),
        (INCIDENT_WINDOW_SETTING, INCIDENT_WINDOW_SECONDS),
        (STALL_HUNG_SESSION_SETTING, STALL_HUNG_SESSION_SECONDS),
        (TOOL_CALL_GRACE_SETTING, TOOL_CALL_GRACE_SECONDS),
        (RESUME_SETTLE_SETTING, RESUME_SETTLE_SECONDS),
        (RESUME_SETTLE_POLL_SETTING, RESUME_SETTLE_POLL_MS),
        (CALLABLE_NUDGE_SETTING, CALLABLE_NUDGE_SECONDS),
        (CALLABLE_PIN_SETTING, CALLABLE_PIN_SECONDS),
        (CI_STALE_AFTER_SETTING, CI_STALE_AFTER_SECONDS),
        (SPAWN_BACKOFF_SETTING, SPAWN_BACKOFF_SECONDS),
        (STARVED_BACKOFF_SETTING, STARVED_BACKOFF_SECONDS),
        (NOTE_TTL_SETTING, NOTE_TTL_DAYS),
        (DOC_TTL_SETTING, DOC_TTL_DAYS),
        (PR_TTL_SETTING, PR_TTL_DAYS),
        (WATCHER_HISTORY_SETTING, WATCHER_HISTORY_DAYS),
        (LAVISH_KEEP_SETTING, LAVISH_KEEP_SECONDS),
    ]
};

/// The 16 host-wide timeout-policy rows (`overlordd.json`), each with its code default in the unit its id names.
pub(crate) const TIMEOUT_DAEMON: [(&str, i64); 16] = {
    use crate::config::daemon::*;
    [
        (MCP_CHECK_EVERY, MCP_CHECK_EVERY_DEFAULT),
        (MCP_RELOAD_LIMIT, MCP_RELOAD_LIMIT_DEFAULT),
        (VERB_TIMEOUT, VERB_TIMEOUT_DEFAULT),
        (APPROVAL_REQUEST_TTL, APPROVAL_REQUEST_TTL_DEFAULT),
        (APPROVAL_RUN, APPROVAL_RUN_DEFAULT),
        (RELEASE_POLL, RELEASE_POLL_DEFAULT),
        (UPGRADE_NO_RESULT, UPGRADE_NO_RESULT_DEFAULT),
        (QUEUE_WAIT, QUEUE_WAIT_DEFAULT),
        (RUN, RUN_DEFAULT),
        (RUN_MAX, RUN_MAX_DEFAULT),
        (SECRET_COOLDOWN, SECRET_COOLDOWN_DEFAULT),
        (SECRET_AUTHORIZATION_TTL, SECRET_AUTHORIZATION_TTL_DEFAULT),
        (INBOX_KEEP, INBOX_KEEP_DEFAULT),
        (BACKUP_KEEP, BACKUP_KEEP_DEFAULT),
        (CAPABILITY_TTL, CAPABILITY_TTL_DEFAULT),
        (COMPACT_TIMEOUT, COMPACT_TIMEOUT_DEFAULT),
    ]
};

/// The 3 timeout rows whose reader runs once, when a daemon starts, rather than at each use: it reads its value then,
/// so the page must say `restart` and not `live`.
const TIMEOUT_RESTART: [&str; 3] = [
    "nodes.approval-request-ttl-seconds",
    "nodes.approval-run-seconds",
    "rpc.compact-timeout-seconds",
];

/// What a test sets a timeout row to: its default plus 7, so no reader can pass by returning the default.
fn timeout_changed(default: i64) -> i64 {
    default + 7
}

fn whole(n: i64) -> f64 {
    f64::from(i32::try_from(n).unwrap())
}

fn whole_secs(d: std::time::Duration) -> f64 {
    f64::from(u32::try_from(d.as_secs()).unwrap())
}

#[test]
fn every_timeout_row_shows_its_code_default_refuses_less_than_one_and_reads_back_what_is_set() {
    let ws = Ws::new();
    for (id, default) in TIMEOUT_STORED.into_iter().chain(TIMEOUT_DAEMON) {
        let shown = default.to_string();
        assert_eq!(
            ws.row(id).default.as_deref(),
            Some(shown.as_str()),
            "{id}'s default"
        );
        // `live` is a claim the page shows: only a row its reader re-reads at each use may make it.
        let expected = if TIMEOUT_RESTART.contains(&id) {
            Applies::Restart
        } else {
            Applies::Live
        };
        assert_eq!(ws.row(id).applies, expected, "{id}'s applies");
        // The page shows this as the row's description: the artifact's `rnote` where it has one, its `desc`
        // otherwise, never nothing.
        let note = ws.row(id).note;
        assert!(note.len() > 10, "{id} carries no reason at all: {note:?}");
        for bad in ["0", "-3", "x"] {
            assert!(ws.set(id, bad).is_err(), "{id} took {bad:?}");
        }
        let changed = timeout_changed(default).to_string();
        ws.set(id, &changed).unwrap();
        assert_eq!(
            ws.row(id).value.as_deref(),
            Some(changed.as_str()),
            "{id} once set"
        );
    }
    for (id, default) in TIMEOUT_STORED {
        assert_eq!(
            crate::store::stored::stored_int(&ws.db, KEY, id, default).unwrap(),
            timeout_changed(default),
            "{id}"
        );
    }
    for (id, default) in TIMEOUT_DAEMON {
        assert_eq!(
            crate::config::daemon::daemon_number(ws.env(), id, default).unwrap(),
            timeout_changed(default),
            "{id}"
        );
    }
}

#[test]
fn resetting_a_timeout_row_reads_its_code_default_again() {
    let ws = Ws::new();
    let default_of = |id: &str| {
        TIMEOUT_STORED
            .iter()
            .chain(TIMEOUT_DAEMON.iter())
            .find(|(i, _)| *i == id)
            .unwrap()
            .1
    };
    for id in [
        "ci-main.stale-after-seconds",
        "upgrade.release-poll-seconds",
    ] {
        let default = default_of(id);
        ws.set(id, &timeout_changed(default).to_string()).unwrap();
        ws.unset(id).unwrap();
        assert_eq!(
            ws.row(id).value.as_deref(),
            Some(default.to_string().as_str()),
            "{id} after reset"
        );
    }
    // A stored row reads through to its reader again, not only the page.
    assert_eq!(
        crate::store::stored::stored_int(
            &ws.db,
            KEY,
            "ci-main.stale-after-seconds",
            crate::config::stored::CI_STALE_AFTER_SECONDS
        )
        .unwrap(),
        crate::config::stored::CI_STALE_AFTER_SECONDS
    );
    // A host-wide row too: what the daemon would read is the default again.
    assert_eq!(
        crate::config::daemon::daemon_number(
            ws.env(),
            crate::config::daemon::RELEASE_POLL,
            crate::config::daemon::RELEASE_POLL_DEFAULT
        )
        .unwrap(),
        crate::config::daemon::RELEASE_POLL_DEFAULT
    );
    assert_eq!(
        ws.row("ci-main.stale-after-seconds").source,
        format!(
            "settings table (unset: default {})",
            crate::config::stored::CI_STALE_AFTER_SECONDS
        )
    );
}

/// Each stored row's reader, in the unit the row's id names.
fn stored_timeout_readings(ws: &Ws) -> Vec<(&'static str, f64)> {
    use crate::config::stored::*;
    let clocks = crate::swarm::reconcile::Clocks::read(&ws.db, KEY).unwrap();
    let hung = crate::swarm::hung::HungClocks::read(&ws.db, KEY).unwrap();
    let callable = crate::merge::callable::CallableClocks::read(&ws.db, KEY).unwrap();
    let settle = crate::swarm::restart::Settle::read(&ws.db, KEY).unwrap();
    let pins = crate::pins::Lifetimes::read(&ws.db, KEY).unwrap();
    vec![
        (NO_TURN_SETTING, clocks.no_turn),
        (NO_TURN_RED_SETTING, clocks.no_turn_red),
        (TOOL_CALL_GRACE_SETTING, hung.tool_call_grace),
        (STALL_HUNG_SESSION_SETTING, hung.stall),
        (CALLABLE_NUDGE_SETTING, callable.nudge),
        (CALLABLE_PIN_SETTING, callable.pin),
        (
            RESUME_SETTLE_POLL_SETTING,
            f64::from(u32::try_from(settle.poll.as_millis()).unwrap()),
        ),
        (RESUME_SETTLE_SETTING, whole_secs(settle.limit)),
        (NOTE_TTL_SETTING, whole(pins.note) / 86_400.0),
        (DOC_TTL_SETTING, whole(pins.doc) / 86_400.0),
        (PR_TTL_SETTING, whole(pins.pr) / 86_400.0),
    ]
}

#[test]
fn the_stored_timeout_readers_take_the_workspace_value_over_their_code_default() {
    let ws = Ws::new();
    let default_of = |id: &str| TIMEOUT_STORED.iter().find(|(i, _)| *i == id).unwrap().1;
    for (id, read) in stored_timeout_readings(&ws) {
        assert_eq!(read, whole(default_of(id)), "{id} unset");
        ws.set(id, &timeout_changed(default_of(id)).to_string())
            .unwrap();
    }
    for (id, read) in stored_timeout_readings(&ws) {
        assert_eq!(read, whole(timeout_changed(default_of(id))), "{id} set");
    }
}

/// Each host-wide row's reader, in the unit the row's id names.
fn daemon_timeout_readings(env: &Env) -> Vec<(&'static str, f64)> {
    use crate::config::daemon::*;
    let run = crate::processes::runner::RunClocks::read(env);
    vec![
        (MCP_CHECK_EVERY, crate::mcp_auth::check_every(env).unwrap()),
        (
            MCP_RELOAD_LIMIT,
            whole_secs(crate::mcp_auth::reload_limit(env).unwrap()),
        ),
        (VERB_TIMEOUT, whole_secs(crate::client::verb_timeout(env))),
        (
            APPROVAL_REQUEST_TTL,
            whole_secs(crate::node::approval::request_ttl(env)),
        ),
        (
            APPROVAL_RUN,
            whole_secs(crate::node::approval::run_for(env)),
        ),
        (UPGRADE_NO_RESULT, crate::upgrade::advise::no_result(env)),
        (RELEASE_POLL, crate::upgrade::advise::poll_seconds(env)),
        (QUEUE_WAIT, run.queued_s),
        (RUN, run.run_s),
        (RUN_MAX, run.max_s),
        (
            SECRET_COOLDOWN,
            whole(crate::secrets::self_service::cooldown(env)),
        ),
        (
            SECRET_AUTHORIZATION_TTL,
            whole(crate::secrets::self_service::authorization_ttl(env)),
        ),
        (INBOX_KEEP, crate::vigie::events::inbox_keep(env) / 86_400.0),
        (CAPABILITY_TTL, crate::capability::ttl(env)),
    ]
}

#[test]
fn the_host_wide_timeout_readers_take_overlordd_json_over_their_code_default() {
    let ws = Ws::new();
    let default_of = |id: &str| TIMEOUT_DAEMON.iter().find(|(i, _)| *i == id).unwrap().1;
    for (id, read) in daemon_timeout_readings(ws.env()) {
        assert_eq!(read, whole(default_of(id)), "{id} unset");
        ws.set(id, &timeout_changed(default_of(id)).to_string())
            .unwrap();
    }
    for (id, read) in daemon_timeout_readings(ws.env()) {
        assert_eq!(read, whole(timeout_changed(default_of(id))), "{id} set");
    }
}

#[test]
fn backup_keep_keeps_two_days_of_hourlies_at_most_and_one_daily_per_day_it_covers() {
    use crate::backup::naming::Retention;
    let ws = Ws::new();
    assert_eq!(
        crate::backup::retention(ws.env()),
        Retention {
            hourly: 48,
            daily: 30
        }
    );
    ws.set(crate::config::daemon::BACKUP_KEEP, "259200")
        .unwrap();
    assert_eq!(
        crate::backup::retention(ws.env()),
        Retention {
            hourly: 48,
            daily: 3
        }
    );
    ws.set(crate::config::daemon::BACKUP_KEEP, "7200").unwrap();
    assert_eq!(
        crate::backup::retention(ws.env()),
        Retention {
            hourly: 2,
            daily: 1
        }
    );
}

#[test]
fn every_refusing_guard_rule_has_a_switch_on_by_default_that_config_set_turns_off_and_unset_back_on()
 {
    use overlord_core::guard::Rule;
    let ws = Ws::new();
    let rows = ws.rows();
    let switches: Vec<&str> = rows
        .iter()
        .filter(|r| r.id.starts_with("guard.rule."))
        .map(|r| r.id.as_str())
        .collect();
    let expected: Vec<String> = Rule::refusing()
        .map(|r| format!("guard.rule.{}", r.as_str()))
        .collect();
    assert_eq!(switches, expected);
    assert!(!switches.contains(&"guard.rule.process-queue"));
    let row = ws.row("guard.rule.opaque-script");
    assert_eq!(row.section, Section::Security);
    assert_eq!(row.part.as_deref(), Some("Guard rules"));
    assert_eq!(row.control, Control::Switch);
    assert_eq!(
        (row.value.as_deref(), row.default.as_deref()),
        (Some("on"), Some("on"))
    );
    assert!(row.note.contains("opaque-script"), "{}", row.note);
    assert!(crate::config::user_decides(&row.id));
    assert!(
        MAIN_ONLY
            .iter()
            .any(|(prefix, _)| row.id.starts_with(prefix))
    );

    assert_eq!(
        ws.set("guard.rule.opaque-script", "off")
            .unwrap()
            .value
            .as_deref(),
        Some("off")
    );
    assert_eq!(
        crate::guard::rule_grants::switched_off(&ws.db, KEY).unwrap(),
        vec![Rule::OpaqueScript]
    );
    assert!(ws.set("guard.rule.opaque-script", "maybe").is_err());
    assert_eq!(
        ws.unset("guard.rule.opaque-script")
            .unwrap()
            .value
            .as_deref(),
        Some("on")
    );
    assert_eq!(
        crate::guard::rule_grants::switched_off(&ws.db, KEY).unwrap(),
        Vec::<Rule>::new()
    );
}
