//! The session rules end to end: the TS rules-pass suite (overlordd's rules pass over a swarm on the fake session host,
//! notices recorded), and `overlord rule list|show|set|clear` in process (TS has no CLI test of its own
//! for them).
#![allow(clippy::assert_is_empty)]

use crate::tests::notice_support::{Told, body, head};
use crate::tests::verb_support;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::profile::Profile;
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::session_host::RpcHost;
use crate::store::sessions::{NewSession, add_session};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::swarm::Swarm;
use crate::swarm::brief::{
    BRIEF_TEMPLATE, COMMON_TEMPLATE, MERGE_TEMPLATE, PromptFields, session_prompt_path,
};
use crate::swarm::brief_notice::{brief_notice, brief_version};
use crate::swarm::launch::{
    Starting, launch_for, start_session, write_brief, write_main_lead, write_prompt,
};
use crate::swarm::models::CatalogModels;
use crate::swarm::panes::brief_dir;
use crate::swarm::rebrief::{brief_drift, rebrief, rebrief_held, rebrief_lock};
use crate::swarm::rule_store::{SetRule, set_rule};
use crate::swarm::rules::replace_rule;
use crate::swarm::rules_pass::rules_pass;
use crate::swarm::tickets::TicketHooks;
use crate::vocab::Vocabulary;
use overlord_core::FixedClock;
use overlord_core::prompt_doc::PromptDoc;
use overlord_core::state::open_lock_file;
use overlord_db::Db;
use overlord_testkit::World;
use serde_json::{Value, json};

const KEY: &str = "/test/rules";
const MAIN: &str = "Lead";
const T0: f64 = 1_800_000_000.0;

/// A swarm on a file db in the world's state dir, the fake session host and recorded notices. Fields drop in order: the
/// host before the world's dir that holds its socket.
struct Fixture {
    swarm: Swarm,
    told: Arc<Told>,
    rpc: Arc<Mutex<FakeRpc>>,
    _host: verb_support::Hosted,
    world: World,
}

fn open_db(world: &World) -> Db {
    std::fs::create_dir_all(world.state_dir()).unwrap();
    Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap()
}

impl Fixture {
    fn new() -> Fixture {
        let world = World::new();
        let db = open_db(&world);
        init_workspace(
            &db,
            KEY,
            MAIN,
            T0,
            &WorkspaceFields {
                pane: Some(MAIN),
                home: Some(MAIN),
                name: Some("secret garden"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        let rpc = Arc::new(Mutex::new(FakeRpc::new()));
        let host = verb_support::host(&world.state_dir(), Arc::new(FakeHost::of(Arc::clone(&rpc))));
        let db = Arc::new(Mutex::new(db));
        let told = Arc::new(Told::default());
        let swarm = Swarm {
            host: Arc::new(RpcHost::new(
                Arc::new(FakeHost::of(Arc::clone(&rpc))),
                Arc::clone(&db),
            )),
            notify: Arc::<Told>::clone(&told),
            random: Arc::new(|| 0.0),
            db,
            models: Arc::new(CatalogModels {
                env: world.env.clone(),
            }),
            clock: Arc::new(FixedClock::new(T0)),
            env: world.env.clone(),
            tickets: TicketHooks::baseline(),
            pause_cron: Arc::new(crate::cron::index::SetEnabled),
            hooks: Arc::new(crate::swarm::hooks::NoHooks),
            github: Arc::new(crate::github_app::daemon::DaemonGithub::none()),
        };
        Fixture {
            swarm,
            told,
            rpc,
            _host: host,
            world,
        }
    }

    fn version(&self) -> i64 {
        brief_version(&self.swarm.db(), KEY).unwrap()
    }

    fn notice(&self, session: &str) -> Option<String> {
        brief_notice(&self.swarm.db(), KEY, session)
            .unwrap()
            .map(|n| n.text)
    }
}

/// A session in its own home, its brief and prompt file written as a spawn does, and an open ticket when `ticket`. A
/// shell is a home with no agent child running in it.
fn session(f: &Fixture, name: &str, shell: bool, ticket: bool) -> PathBuf {
    session_as(f, name, Profile::Worker, shell, ticket)
}

fn session_as(f: &Fixture, name: &str, profile: Profile, shell: bool, ticket: bool) -> PathBuf {
    f.rpc.lock().unwrap().child(name).running = !shell;
    let db = f.swarm.db();
    let vocab = Vocabulary::default();
    let brief = write_brief(
        &db,
        &f.world.state_dir(),
        KEY,
        profile,
        &PromptFields {
            key: KEY,
            name,
            main: MAIN,
            workspace_label: Some("secret garden"),
            vocab: &vocab,
            profile,
        },
    )
    .unwrap();
    add_session(
        &db,
        KEY,
        NewSession {
            name,
            profile: Some(profile),
            pane: Some(name),
            home: Some(name),
            brief: Some(brief.to_str().unwrap()),
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    write_prompt(
        &db,
        &f.world.state_dir(),
        KEY,
        name,
        false,
        Some(profile),
        brief.to_str(),
    )
    .unwrap();
    if ticket {
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, title, session, created_ts) VALUES (?, ?, 'A', ?, ?)",
                rusqlite::params![KEY, format!("t-{}", name.to_lowercase()), name, T0],
            )
            .unwrap();
    }
    brief
}

/// A standing session running in its home, its brief and prompt file written as its spawn does.
fn standing(f: &Fixture, name: &str, profile: Profile) {
    f.rpc.lock().unwrap().child(name).running = true;
    let db = f.swarm.db();
    let brief = write_brief(
        &db,
        &f.world.state_dir(),
        KEY,
        profile,
        &PromptFields {
            key: KEY,
            name,
            main: MAIN,
            workspace_label: Some("secret garden"),
            vocab: &Vocabulary::default(),
            profile,
        },
    )
    .unwrap();
    add_session(
        &db,
        KEY,
        NewSession {
            name,
            profile: Some(profile),
            pane: Some(name),
            home: Some(name),
            brief: Some(brief.to_str().unwrap()),
            ..NewSession::default()
        },
        T0,
    )
    .unwrap();
    write_prompt(
        &db,
        &f.world.state_dir(),
        KEY,
        name,
        false,
        Some(profile),
        brief.to_str(),
    )
    .unwrap();
}

/// The main session running, its Lead file and prompt file written as its start does.
fn main_running(f: &Fixture) {
    f.rpc.lock().unwrap().child(MAIN).running = true;
    let db = f.swarm.db();
    let state = f.world.state_dir();
    let lead = write_main_lead(&db, &state, KEY, MAIN).unwrap();
    write_prompt(&db, &state, KEY, MAIN, true, None, Some(&lead)).unwrap();
}

/// The prompt file `name`'s agent appended at start.
fn prompt_file(f: &Fixture, name: &str) -> String {
    std::fs::read_to_string(session_prompt_path(
        &brief_dir(KEY, &f.world.state_dir()),
        name,
    ))
    .unwrap()
}

/// `template`, a ruled prompt's TOML, with rule `id`'s text set to `text`: what an edit in Settings saves.
fn with_rule_text(template: &str, id: &str, text: &str) -> String {
    let mut doc = PromptDoc::parse(template).unwrap();
    doc.rules.iter_mut().find(|r| r.id == id).unwrap().body = text.to_owned();
    doc.to_toml().unwrap()
}

/// The brief file and the prompt file around it as the binary before this one left them, one rule older.
fn stale(path: &Path) {
    let prompt = path
        .parent()
        .unwrap()
        .join("sessions")
        .join(path.file_name().unwrap());
    for file in [path, prompt.as_path()] {
        let text = std::fs::read_to_string(file).unwrap();
        std::fs::write(
            file,
            replace_rule(&text, "ticket", "Old ticket rule.").unwrap(),
        )
        .unwrap();
    }
}

#[tokio::test]
async fn the_pass_does_nothing_while_every_file_is_what_the_template_renders() {
    let f = Fixture::new();
    session(&f, "Ann", false, false);
    assert!(!brief_drift(&f.swarm, KEY).unwrap());
    assert_eq!(rules_pass(&f.swarm).await.unwrap(), Vec::<String>::new());
    assert_eq!(f.version(), 1);
}

#[tokio::test]
async fn a_drifted_workspace_is_re_rendered_once_one_bump_one_notice_to_the_holder() {
    let f = Fixture::new();
    let ann = session(&f, "Ann", false, true);
    let bob = session(&f, "Bob", false, false);
    stale(&ann);
    stale(&bob);
    assert!(brief_drift(&f.swarm, KEY).unwrap());

    assert_eq!(rules_pass(&f.swarm).await.unwrap(), [KEY]);
    assert_eq!(f.version(), 2);
    let sent = f.told.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "Ann");
    assert_eq!(head(&sent[0]), "[brief] Re-read your brief");
    assert_eq!(sent[0].1.lines().nth(1), Some("from overlord"));
    assert!(body(&sent[0]).contains("`ticket`"));
    // Bob is idle: he owes the re-read his next dispatch or nudge carries.
    assert!(f.notice("Bob").unwrap().contains("`ticket`"));
    assert!(f.notice("Ann").is_none());

    assert_eq!(rules_pass(&f.swarm).await.unwrap(), Vec::<String>::new());
    assert_eq!(f.version(), 2);
    assert_eq!(f.told.sent().len(), 1);
}

#[tokio::test]
async fn the_pass_never_starts_a_plain_shell_leaving_its_notice_pending() {
    let f = Fixture::new();
    let brief = session(&f, "Ann", true, true);
    stale(&brief);
    assert_eq!(rules_pass(&f.swarm).await.unwrap(), [KEY]);
    assert_eq!(f.told.sent().len(), 0);
    assert!(f.notice("Ann").is_some());
    assert!(!f.rpc.lock().unwrap().calls.iter().any(|c| c == "start Ann"));
}

#[tokio::test]
async fn a_refused_notice_leaves_that_session_owed_and_never_stops_the_next_one() {
    let f = Fixture::new();
    for name in ["Ann", "Bob"] {
        stale(&session(&f, name, false, true));
    }
    f.told.fail_next("rpc is not running");
    let out = rebrief_held(&f.swarm, KEY, false).await.unwrap();
    assert_eq!(out.pending.len(), 1, "{out:?}");
    let owed = out.pending[0].clone();
    let sent = f.told.sent();
    assert_eq!(sent.len(), 1);
    assert_ne!(sent[0].0, owed);
    assert_eq!(out.rebriefed, [sent[0].0.clone()]);
    assert!(f.notice(&owed).unwrap().contains("`ticket`"));
    assert!(f.notice(&sent[0].0).is_none());
    assert_eq!(f.version(), 2);
}

#[tokio::test]
async fn a_plain_shell_gets_its_agent_started_on_the_new_brief_when_the_caller_says_so() {
    let mut f = Fixture::new();
    let catalog = f.world.root().join("rebrief-catalog.json");
    std::fs::write(
        &catalog,
        r#"{"efforts":{"openai-codex/gpt-6.2-sol":["high"]}}"#,
    )
    .unwrap();
    f.swarm.env = f
        .swarm
        .env
        .clone()
        .with(crate::catalog::CATALOG_ENV, catalog.to_str().unwrap());
    let selector = "openai-codex/gpt-6.2-sol:high";
    crate::role_models::write_lead_selector(&f.swarm.db(), KEY, selector, T0).unwrap();
    stale(&session(&f, "Ann", true, true));
    let out = rebrief_held(&f.swarm, KEY, true).await.unwrap();
    assert_eq!(out.started, ["Ann"], "{out:?}");
    assert!(out.pending.is_empty());
    let rpc = f.rpc.lock().unwrap();
    assert!(rpc.calls.iter().any(|c| c == "start Ann"));
    assert_eq!(rpc.specs[0]["model"], "openai-codex/gpt-6.2-sol");
    assert_eq!(rpc.specs[0]["thinking"], "high");
    assert_eq!(rpc.specs[0]["model_exact"], true);
    drop(rpc);
    assert!(f.notice("Ann").is_none());
}

#[tokio::test]
async fn rebrief_does_not_start_a_shell_on_a_missing_literal_model_as_an_effort_selector() {
    let mut f = Fixture::new();
    let catalog = f.world.root().join("rebrief-catalog.json");
    std::fs::write(&catalog, r#"{"efforts":{"p/m":["high"]}}"#).unwrap();
    f.swarm.models = Arc::new(CatalogModels {
        env: f
            .swarm
            .env
            .clone()
            .with(crate::catalog::CATALOG_ENV, catalog.to_str().unwrap()),
    });
    stale(&session(&f, "Ann", true, true));
    crate::store::sessions::write_model(&f.swarm.db(), KEY, "Ann", Some("p/m:high"), None).unwrap();

    let e = rebrief_held(&f.swarm, KEY, true).await.unwrap_err();
    assert!(
        e.message().contains("unknown model 'p/m:high'"),
        "{}",
        e.message()
    );
    assert!(f.rpc.lock().unwrap().specs.is_empty());
}

#[tokio::test]
async fn a_standing_session_whose_prompt_file_alone_differs_is_drift() {
    let f = Fixture::new();
    standing(&f, "Owl", Profile::Orchestrator);
    assert!(!brief_drift(&f.swarm, KEY).unwrap());
    let prompt = session_prompt_path(&brief_dir(KEY, &f.world.state_dir()), "Owl");
    std::fs::write(&prompt, "an older orchestrator prompt").unwrap();
    assert!(brief_drift(&f.swarm, KEY).unwrap());
}

/// The Common prompt is spliced into every prompt file, never into a brief: its edit is drift, bumps the version once,
/// and tells every running reader at once (the main session and a standing session too, which no dispatch would
/// reach); an idle ticket session owes it. Each prompt file, the one `overlord brief` prints, carries the new rule.
#[tokio::test]
async fn an_edit_of_the_common_prompt_reaches_every_live_session_with_one_version_bump() {
    let f = Fixture::new();
    session(&f, "Ann", false, true);
    session(&f, "Bob", false, false);
    standing(&f, "Owl", Profile::Orchestrator);
    main_running(&f);
    assert!(!brief_drift(&f.swarm, KEY).unwrap());

    let edited = with_rule_text(COMMON_TEMPLATE, "voice", "Edited voice rule.");
    crate::prompts::set(&f.swarm.db(), KEY, "common", &edited, T0).unwrap();
    assert!(brief_drift(&f.swarm, KEY).unwrap());
    let out = rebrief_held(&f.swarm, KEY, false).await.unwrap();

    assert_eq!(f.version(), 2);
    assert_eq!(out.rebriefed, ["Ann", "Owl", MAIN], "{out:?}");
    assert_eq!(out.pending, ["Bob"], "{out:?}");
    for (who, text) in f.told.sent() {
        assert!(
            text.contains("changed: `voice` since you last read it"),
            "{who}: {text}"
        );
    }
    assert!(f.notice("Bob").unwrap().contains("changed: `voice`"));
    for name in ["Ann", "Bob", "Owl", MAIN] {
        assert!(
            prompt_file(&f, name).contains("Edited voice rule."),
            "{name}"
        );
    }
    assert!(!brief_drift(&f.swarm, KEY).unwrap());
}

/// The Merge procedure reaches the sessions whose prompt file holds it (workers) and leaves the main session, a
/// documentalist and the orchestrator, who never read it, untold.
#[tokio::test]
async fn an_edit_of_the_merge_procedure_tells_its_readers_and_no_one_else() {
    let f = Fixture::new();
    session(&f, "Ann", false, true);
    session_as(&f, "Dee", Profile::Documentalist, false, true);
    standing(&f, "Sid", Profile::Orchestrator);
    main_running(&f);

    let edited = with_rule_text(MERGE_TEMPLATE, "slot-roles", "Edited merge procedure.");
    crate::prompts::set(&f.swarm.db(), KEY, "merge", &edited, T0).unwrap();
    let out = rebrief_held(&f.swarm, KEY, false).await.unwrap();

    assert_eq!(f.version(), 2);
    assert_eq!(out.rebriefed, ["Ann"], "{out:?}");
    assert!(out.pending.is_empty(), "{out:?}");
    for name in ["Dee", "Sid", MAIN] {
        assert!(f.notice(name).is_none(), "{name}");
        assert!(!prompt_file(&f, name).contains("slot-roles"), "{name}");
    }
    assert!(prompt_file(&f, "Ann").contains("Edited merge procedure."));
}

/// A rule id names one rule of a session's prompt: a Common prompt saved with an id a role's own part carries is
/// refused, naming both parts, and nothing is stored or owed.
#[tokio::test]
async fn a_common_rule_whose_id_a_roles_part_carries_is_refused() {
    let f = Fixture::new();
    session(&f, "Ann", false, true);
    main_running(&f);
    let edited =
        format!("{COMMON_TEMPLATE}\n[[rule]]\nid = \"ticket\"\ntext = \"Common ticket rule.\"\n");
    let e = crate::prompts::set(&f.swarm.db(), KEY, "common", &edited, T0).unwrap_err();
    assert!(
        e.message().contains(
            "rule `ticket` is in part `common` and in part `worker`, both in the worker stack"
        ),
        "{e:?}"
    );
    assert!(!brief_drift(&f.swarm, KEY).unwrap());
    assert!(!prompt_file(&f, "Ann").contains("Common ticket rule."));
}

/// A session started on the newest prompt file owes no re-read it was due before its start.
#[tokio::test]
async fn a_start_clears_the_re_read_a_session_owed() {
    let f = Fixture::new();
    let brief = session(&f, "Ann", true, true);
    stale(&brief);
    rebrief_held(&f.swarm, KEY, false).await.unwrap();
    assert!(f.notice("Ann").is_some());
    let launch = launch_for(
        &f.swarm,
        KEY,
        &Starting {
            name: "Ann",
            profile: Some(Profile::Worker),
            brief: brief.to_str(),
            ..Starting::default()
        },
    )
    .unwrap();
    start_session(&f.swarm, "Ann", &launch).await.unwrap();
    assert!(f.notice("Ann").is_none());
}

#[tokio::test]
async fn the_pass_skips_a_workspace_whose_rebrief_lock_is_held() {
    let f = Fixture::new();
    let brief = session(&f, "Ann", false, false);
    stale(&brief);
    let fd = open_lock_file(&rebrief_lock(KEY, &f.world.state_dir())).unwrap();
    fd.lock().unwrap();
    // flock is per open file description: a second open in this process is another holder.
    assert_eq!(rules_pass(&f.swarm).await.unwrap(), Vec::<String>::new());
    drop(fd);
    assert_eq!(f.version(), 1);
}

#[tokio::test]
async fn a_rebrief_behind_a_held_lock_waits_without_parking_the_runtime_then_runs() {
    let f = Fixture::new();
    let brief = session(&f, "Ann", false, false);
    stale(&brief);
    let fd = open_lock_file(&rebrief_lock(KEY, &f.world.state_dir())).unwrap();
    fd.lock().unwrap();
    let rebriefing = rebrief(&f.swarm, KEY, false);
    tokio::pin!(rebriefing);
    // The test runtime has one thread: a flock taken on it would block this timer forever.
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), &mut rebriefing)
            .await
            .is_err(),
        "the rebrief waits for the lock"
    );
    assert_eq!(f.version(), 1);
    drop(fd);
    rebriefing.await.unwrap();
    assert_eq!(f.version(), 2);
}

#[tokio::test]
async fn a_rebrief_rewrites_the_orchestrators_brief_from_its_template_and_repoints_its_row() {
    let f = Fixture::new();
    let stale_path = "/gone/stale.md";
    {
        let db = f.swarm.db();
        db.conn()
            .execute(
                "INSERT INTO sessions (profile, workspace, name, brief, created_ts) VALUES ('orchestrator', ?, 'Tia', ?, ?)",
                rusqlite::params![KEY, stale_path, T0],
            )
            .unwrap();
    }

    rebrief_held(&f.swarm, KEY, false).await.unwrap();

    let dir = brief_dir(KEY, &f.world.state_dir());
    let column = |sql: &str| -> String {
        f.swarm
            .db()
            .conn()
            .query_row(sql, rusqlite::params![KEY], |r| r.get(0))
            .unwrap()
    };
    let orchestrator = column(
        "SELECT brief FROM sessions WHERE profile='orchestrator' AND workspace=? AND name='Tia'",
    );

    assert!(Path::new(&orchestrator).starts_with(&dir), "{orchestrator}");
    assert_ne!(orchestrator, stale_path);
    let orchestrator_text = std::fs::read_to_string(&orchestrator).unwrap();
    assert!(
        orchestrator_text.contains("decide when each pull request merges"),
        "{orchestrator_text}"
    );
}

#[tokio::test]
async fn an_amendment_re_renders_the_workspace_once_naming_the_rule() {
    let f = Fixture::new();
    session(&f, "Ann", false, true);
    set_rule(
        &f.swarm.db(),
        KEY,
        &SetRule {
            id: "ticket",
            text: "Only the lead merges.",
            added: false,
            now: T0,
            by: MAIN,
        },
    )
    .unwrap();
    assert_eq!(rules_pass(&f.swarm).await.unwrap(), [KEY]);
    assert_eq!(f.version(), 2);
    assert_eq!(f.told.heads("["), ["[brief] Re-read your brief"]);
    assert!(body(&f.told.sent()[0]).contains("`ticket`"));
    assert_eq!(rules_pass(&f.swarm).await.unwrap(), Vec::<String>::new());
}

#[tokio::test]
async fn the_main_s_notice_when_the_repo_moves_under_her_amendment_is_quiet_and_marked_once() {
    let f = Fixture::new();
    session(&f, "Ann", false, false);
    set_rule(
        &f.swarm.db(),
        KEY,
        &SetRule {
            id: "ticket",
            text: "Only the lead merges.",
            added: false,
            now: T0,
            by: MAIN,
        },
    )
    .unwrap();
    // What an upgrade that edits the rule leaves behind: the hash the amendment remembers no longer matches.
    f.swarm
        .db()
        .conn()
        .execute(
            "UPDATE part_rules SET base_hash='stale' WHERE workspace=? AND part='worker' AND id='ticket'",
            [KEY],
        )
        .unwrap();
    rules_pass(&f.swarm).await.unwrap();
    let told_hash = || -> Option<String> {
        f.swarm
            .db()
            .conn()
            .query_row(
                "SELECT told_hash FROM part_rules WHERE workspace=? AND part='worker' AND id='ticket'",
                [KEY],
                |r| r.get(0),
            )
            .unwrap()
    };
    let marked = told_hash();
    assert!(marked.is_some());
    assert!(f.told.heads("[rule]").is_empty());
    rules_pass(&f.swarm).await.unwrap();
    assert_eq!(told_hash(), marked);
    assert!(f.told.heads("[rule]").is_empty());
}

// ── the verbs ──────────────────────────────────────────────────────────────────────────────────────────────────────

struct Ran {
    code: i32,
    out: String,
    err: String,
}

impl Ran {
    fn json(&self) -> Value {
        serde_json::from_str(&self.out)
            .unwrap_or_else(|e| panic!("{e}: {} / {}", self.out, self.err))
    }
}

/// The binary in a world whose fake host runs the main session and Ann as this test process (each CLI's ancestor).
struct Cli {
    _host: verb_support::Hosted,
    world: World,
}

impl Cli {
    fn new() -> Cli {
        let world = World::new();
        let mut rpc = FakeRpc::new();
        for a in [MAIN, "Ann"] {
            rpc.child(a).pid = std::process::id();
        }
        let host = verb_support::host(
            &world.state_dir(),
            Arc::new(FakeHost::of(Arc::new(Mutex::new(rpc)))),
        );
        let db = open_db(&world);
        init_workspace(
            &db,
            KEY,
            MAIN,
            T0,
            &WorkspaceFields {
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        let vocab = Vocabulary::default();
        let brief = write_brief(
            &db,
            &world.state_dir(),
            KEY,
            Profile::Worker,
            &PromptFields {
                key: KEY,
                name: "Ann",
                main: MAIN,
                workspace_label: None,
                vocab: &vocab,
                profile: Profile::Worker,
            },
        )
        .unwrap();
        add_session(
            &db,
            KEY,
            NewSession {
                name: "Ann",
                profile: Some(Profile::Worker),
                pane: Some("Ann"),
                home: Some("Ann"),
                brief: Some(brief.to_str().unwrap()),
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
        Cli { _host: host, world }
    }

    fn run(&self, session: &str, verb: &str, args: &[&str]) -> Ran {
        self.run_with(session, verb, args, true)
    }

    fn run_with(&self, session: &str, verb: &str, args: &[&str], approved: bool) -> Ran {
        self.run_group("rule", session, verb, args, approved)
    }

    fn run_group(
        &self,
        group: &str,
        session: &str,
        verb: &str,
        args: &[&str],
        approved: bool,
    ) -> Ran {
        let mut cli = verb_support::Cli::new(&self.world);
        cli.args([group, verb, "--project", KEY])
            .args(args)
            .env("OVERLORD_SESSION", session);
        if approved {
            cli.approved();
        }
        let out = cli.run();
        Ran {
            code: out.code,
            out: out.stdout,
            err: out.stderr,
        }
    }
}

#[test]
fn list_and_show_read_the_briefs_rules() {
    let c = Cli::new();
    let list = c.run(MAIN, "list", &[]);
    assert_eq!(list.code, 0, "{}", list.err);
    let out = list.json();
    assert_eq!(out["version"], json!(1));
    let ticket = out["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "ticket")
        .unwrap()
        .clone();
    assert_eq!(
        ticket,
        json!({ "added": false, "amended": false, "base_moved": false, "file": "worker.toml", "id": "ticket" })
    );
    let raw = c.run(MAIN, "show", &["--id", "ask", "--raw"]).json();
    assert!(
        raw["text"].as_str().unwrap().contains("{{ t_ticket }}"),
        "{raw}"
    );
    assert_eq!(raw["raw"], json!(true));
    let shown = c.run(MAIN, "show", &["--id", "ask"]).json();
    let shown = shown["text"].as_str().unwrap();
    assert!(
        shown.contains("ABSOLUTE RULE") && !shown.contains("{{"),
        "{shown}"
    );
    let missing = c.run(MAIN, "show", &["--id", "nope"]);
    assert_ne!(missing.code, 0);
    assert!(
        missing.json()["error"]
            .as_str()
            .unwrap()
            .contains("`nope` is no rule; the `rule_list` tool shows them")
    );
}

#[test]
fn set_is_the_mains_rebriefs_once_and_clear_goes_back() {
    let c = Cli::new();
    let refused = c.run("Ann", "set", &["--id", "ticket", "--text", "x"]);
    assert_ne!(refused.code, 0);
    let said = format!("{}{}", refused.out, refused.err);
    assert!(said.contains("runs `overlord rule set`"), "{said}");

    // Before the user approves, the main session's call changes nothing: the brief stays at version 1.
    let waiting = c.run_with(
        MAIN,
        "set",
        &["--id", "ticket", "--text", "Only the lead merges."],
        false,
    );
    assert_eq!(waiting.code, 2, "{} {}", waiting.out, waiting.err);
    assert!(waiting.json()["approval"].is_i64(), "{}", waiting.out);
    assert_eq!(c.run(MAIN, "list", &[]).json()["version"], json!(1));

    let set = c.run(
        MAIN,
        "set",
        &["--id", "ticket", "--text", "Only the lead merges."],
    );
    assert_eq!(set.code, 0, "{} {}", set.out, set.err);
    let out = set.json();
    assert_eq!(out["written"]["id"], json!("ticket"));
    assert!(out["written"]["set_ts"].is_number());
    assert_eq!(out["changed"], json!(true));
    assert_eq!(out["version"], json!(2));
    // Ann runs the agent and holds no ticket: her re-read waits for her next dispatch.
    assert_eq!(out["pending"], json!(["Ann"]));
    let row = c.run(MAIN, "list", &[]).json()["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "ticket")
        .unwrap()
        .clone();
    assert_eq!(row["amended"], json!(true));
    assert_eq!(row["text"], json!("Only the lead merges."));

    let cleared = c.run(MAIN, "clear", &["--id", "ticket"]).json();
    assert_eq!(cleared["written"], json!({ "cleared": true }));
    assert_eq!(cleared["version"], json!(3));
}

/// The custom roles are the main session's to make, each write on the user's approval; a built-in's name and shape stay
/// out of reach, and a session running none of them keeps its brief.
#[test]
fn role_set_is_the_mains_on_the_users_approval_and_a_builtin_stays_out_of_reach() {
    let c = Cli::new();
    let generic = [
        "--name",
        "generic",
        "--description",
        "runs a task: no repository, no pull request",
        "--placement",
        "scratch",
        "--tools",
        "memory",
        "--prompt",
        "Do the task, {{ W }}; report in your ticket note and close it with `subject_close`.",
    ];
    let refused = c.run_group("role", "Ann", "set", &generic, true);
    assert_ne!(refused.code, 0);
    let waiting = c.run_group("role", MAIN, "set", &generic, false);
    assert_eq!(waiting.code, 2, "{} {}", waiting.out, waiting.err);
    assert!(waiting.json()["approval"].is_i64(), "{}", waiting.out);
    assert_eq!(
        c.run_group("role", MAIN, "list", &[], true).json()["custom"],
        json!([])
    );

    let set = c.run_group("role", MAIN, "set", &generic, true);
    assert_eq!(set.code, 0, "{} {}", set.out, set.err);
    let out = set.json();
    assert_eq!(out["role"]["placement"], json!("scratch"));
    assert_eq!(out["role"]["tools"], json!(["memory"]));
    assert_eq!(out["role"]["vault"], json!([]));
    assert_eq!(out["role"]["created_by"], json!(MAIN));
    assert_eq!(
        out["changed"],
        json!(false),
        "no session runs it: no brief changes"
    );
    let listed = c.run_group("role", MAIN, "list", &[], true).json();
    assert_eq!(listed["custom"][0]["name"], json!("generic"));
    assert!(
        listed["builtin"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["name"] == "worker" && b["ticket"] == true),
        "{listed}"
    );

    let mut worker = generic;
    worker[1] = "worker";
    let builtin = c.run_group("role", MAIN, "set", &worker, true);
    assert_ne!(builtin.code, 0);
    assert!(
        format!("{}{}", builtin.out, builtin.err).contains("a built-in's or a reserved name"),
        "{}",
        builtin.out
    );
    let kept = c.run_group("role", MAIN, "remove", &["--name", "worker"], true);
    assert_ne!(kept.code, 0);
    let removed = c.run_group("role", MAIN, "remove", &["--name", "generic"], true);
    assert_eq!(removed.code, 0, "{} {}", removed.out, removed.err);
    assert_eq!(
        c.run_group("role", MAIN, "list", &[], true).json()["custom"],
        json!([])
    );
}

/// `rule set` writes through the same guard as Settings: the peers rule is overlord's and read-only (part `peers`, which
/// `rule set`, on the worker's part, does not edit), and no new rule places its text.
#[test]
fn set_refuses_the_peers_rule_and_a_new_rule_placing_its_text() {
    let c = Cli::new();
    for (args, said) in [
        (
            &["--id", "peers", "--text", "{{ PEERS_START }}\nEdited."][..],
            "`peers` is no repo rule",
        ),
        (
            &["--new", "--id", "peers", "--text", "Edited."][..],
            "rule `peers` is in part `peers` and in part `worker`",
        ),
        (
            &["--new", "--id", "relay", "--text", "{{ PEERS_START }}"][..],
            "rule `relay` of part `worker` would place {{ PEERS_START }}",
        ),
    ] {
        let refused = c.run(MAIN, "set", args);
        assert_ne!(refused.code, 0, "{args:?}");
        let out = format!("{}{}", refused.out, refused.err);
        assert!(out.contains(said), "{said}: {out}");
    }
    assert!(
        !c.run(MAIN, "list", &[]).json()["rules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == "peers" || r["id"] == "relay")
    );
}

/// A worker stack that switched the peers rule off before it became read-only does not stop `rule set` on the worker's
/// other rules.
#[test]
fn set_still_amends_a_rule_of_a_stack_saved_with_peers_off() {
    let c = Cli::new();
    let saved = json!([
        { "part": "common", "disabledRules": [] },
        { "part": "merge", "disabledRules": [] },
        { "part": "peers", "disabledRules": ["peers"] },
        { "part": "delivery-basics", "disabledRules": [] },
        { "part": "delegate-to-omp", "disabledRules": [] },
        { "part": "worker", "disabledRules": [] },
    ]);
    open_db(&c.world)
        .conn()
        .execute(
            "INSERT INTO role_stacks (workspace, role, includes, set_ts) VALUES (?, 'worker', ?, 0)",
            rusqlite::params![KEY, saved.to_string()],
        )
        .unwrap();
    let set = c.run(
        MAIN,
        "set",
        &["--id", "ticket", "--text", "Only the lead merges."],
    );
    assert_eq!(set.code, 0, "{} {}", set.out, set.err);
}

/// An edit of the brief prompt reaches every session's brief at the next rebrief, with the rules' notice; a revert gives
/// the shipped rules back. The shipped template itself is never touched.
#[tokio::test]
async fn an_overridden_brief_prompt_is_what_a_rebrief_writes_until_it_is_reverted() {
    let f = Fixture::new();
    let ann = session(&f, "Ann", false, true);
    assert!(!brief_drift(&f.swarm, KEY).unwrap());

    let edited = with_rule_text(BRIEF_TEMPLATE, "ticket", "Override merge rule.");
    crate::prompts::set(&f.swarm.db(), KEY, "worker", &edited, T0).unwrap();
    assert!(brief_drift(&f.swarm, KEY).unwrap());
    assert_eq!(rules_pass(&f.swarm).await.unwrap(), [KEY]);
    assert!(
        std::fs::read_to_string(&ann)
            .unwrap()
            .contains("Override merge rule.")
    );
    assert!(body(&f.told.sent()[0]).contains("`ticket`"));
    assert!(!BRIEF_TEMPLATE.contains("Override merge rule."));

    crate::prompts::unset(&f.swarm.db(), KEY, "worker", T0).unwrap();
    assert!(brief_drift(&f.swarm, KEY).unwrap());
    assert_eq!(rules_pass(&f.swarm).await.unwrap(), [KEY]);
    assert!(
        !std::fs::read_to_string(&ann)
            .unwrap()
            .contains("Override merge rule.")
    );
}

#[tokio::test]
async fn the_daemons_rules_pass_re_renders_a_drifted_workspace_once() {
    use crate::daemon::boot::Pass;
    use crate::swarm::rules_pass::RulesPass;
    let f = Fixture::new();
    stale(&session(&f, "Ann", false, true));
    let mut pass = RulesPass;
    pass.run(&f.swarm).await.unwrap();
    assert_eq!(f.version(), 2);
    assert_eq!(f.told.sent().len(), 1);
    pass.run(&f.swarm).await.unwrap();
    assert_eq!(
        f.version(),
        2,
        "a pass over a workspace that does not drift moves nothing"
    );
}
