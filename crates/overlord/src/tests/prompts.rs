//! The Prompts store: the shipped defaults are never touched, an override wins until it is reverted and survives a
//! restart, an override that loses what a template needs is refused, and a default that changed under an override is
//! flagged. `overlord prompt` through the built binary, the main session refused its writes, the user's shell allowed them.

use crate::tests::verb_support;

use std::sync::{Arc, Mutex};

use crate::config::settings;
use crate::prompts::{self, DEFS, Reach, State, def};
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use overlord_db::{Db, testdb};
use overlord_testkit::World;
use serde_json::Value;

const KEY: &str = "/test/prompts";
const T0: f64 = 1_800_000_000.0;

/// A db with the workspace a part of a session's stack is edited in.
fn world() -> Db {
    let db = testdb();
    init_workspace(&db, KEY, "Q", T0, &WorkspaceFields::default()).unwrap();
    db
}

fn text(db: &Db, id: &str) -> String {
    prompts::effective(db, id).unwrap()
}

#[test]
fn an_override_wins_a_revert_gives_the_default_back_and_the_default_is_never_touched() {
    let db = world();
    let shipped = def("footprint-rank").unwrap().default.to_owned();
    assert_eq!(text(&db, "footprint-rank"), shipped);
    assert_eq!(
        prompts::state_of(&db, KEY, "footprint-rank").unwrap().state,
        State::Default
    );

    let set = prompts::set(&db, KEY, "footprint-rank", "Short. Direct.", T0).unwrap();
    assert_eq!(set.state, State::Overridden);
    assert_eq!(text(&db, "footprint-rank"), "Short. Direct.");
    assert_eq!(def("footprint-rank").unwrap().default, shipped);
    assert_eq!(set.default, shipped);
    // Another prompt is untouched.
    assert_eq!(
        prompts::state_of(&db, KEY, "chat-titles").unwrap().state,
        State::Default
    );

    assert!(prompts::unset(&db, KEY, "footprint-rank", T0).unwrap());
    assert_eq!(text(&db, "footprint-rank"), shipped);
    assert!(
        !prompts::unset(&db, KEY, "footprint-rank", T0).unwrap(),
        "nothing left to revert"
    );
    assert_eq!(def("footprint-rank").unwrap().default, shipped);
}

#[test]
fn text_equal_to_the_default_is_no_override() {
    let db = world();
    let shipped = def("chat-titles").unwrap().default;
    prompts::set(
        &db,
        KEY,
        "chat-titles",
        "{{ OPEN }} {{ CLOSE }} {{ MESSAGES }}",
        T0,
    )
    .unwrap();
    let back = prompts::set(&db, KEY, "chat-titles", shipped, T0).unwrap();
    assert_eq!(back.state, State::Default);
}

#[test]
fn an_empty_override_a_huge_one_and_an_unknown_prompt_are_refused() {
    let db = world();
    for blank in ["", "  \n "] {
        let e = prompts::set(&db, KEY, "footprint-rank", blank, T0).unwrap_err();
        assert!(e.message().contains("cannot be empty"), "{}", e.message());
    }
    let huge = "x".repeat(prompts::TEXT_MAX + 1);
    assert!(
        prompts::set(&db, KEY, "footprint-rank", &huge, T0)
            .unwrap_err()
            .message()
            .contains("longest override")
    );
    let e = prompts::set(&db, KEY, "nope", "x", T0).unwrap_err();
    assert!(e.message().contains("no prompt"), "{}", e.message());
    assert_eq!(
        prompts::state_of(&db, KEY, "footprint-rank").unwrap().state,
        State::Default
    );
}

/// A ruled prompt's override as TOML whose header is `text`.
fn header(text: &str) -> String {
    format!("[header]\ntext = '''\n{text}\n'''\n")
}

#[test]
fn a_template_override_must_keep_its_required_placeholders_and_read_only_known_ones() {
    let db = world();
    let e = prompts::set(
        &db,
        KEY,
        "reviewer",
        &header("You review. Nothing else."),
        T0,
    )
    .unwrap_err();
    assert!(e.message().contains("{{ KEY }}"), "{}", e.message());
    assert!(e.message().contains("{{ MAIN }}"), "{}", e.message());
    let e = prompts::set(
        &db,
        KEY,
        "peers",
        "[[rule]]\nid = \"peers\"\ntext = \"Mine.\"\n",
        T0,
    )
    .unwrap_err();
    assert!(e.message().contains("{{ PEERS_START }}"), "{}", e.message());

    let unknown = header("{{ KEY }} {{ MAIN }} {{ nope }}");
    let e = prompts::set(&db, KEY, "reviewer", &unknown, T0).unwrap_err();
    assert!(e.message().contains("nope"), "{}", e.message());

    // A name read in a branch the check's sample does not take is refused all the same: a run taking that branch
    // would fail on it.
    let base = def("worker").unwrap().default;
    let hidden = format!(
        "{base}\n[[rule]]\nid = \"typo\"\ntext = \"{{% if user_named %}}{{{{ TYPO }}}}{{% endif %}}\"\n"
    );
    let e = prompts::set(&db, KEY, "worker", &hidden, T0).unwrap_err();
    assert!(e.message().contains("TYPO"), "{}", e.message());
    let draft = def("chat-titles").unwrap().default;
    for branch in [
        "{% if not TITLE_MAX %}{{ BOGUS }}{% endif %}",
        "{% if TITLE_MAX %}x{% elif BOGUS %}y{% endif %}",
    ] {
        let e =
            prompts::set(&db, KEY, "chat-titles", &format!("{draft}\n{branch}"), T0).unwrap_err();
        assert!(e.message().contains("BOGUS"), "{branch}: {}", e.message());
    }
    // Every shipped default passes its own check.
    for d in DEFS {
        d.check(d.default)
            .unwrap_or_else(|e| panic!("{}: {}", d.id, e.message()));
    }

    // The peers text is overlord's and read-only: an override keeps the shipped rule placing it, and places it nowhere
    // else.
    let moved = header("{{ KEY }} {{ MAIN }} {{ PEERS_START }} for {{ t_main_session }}");
    let e = prompts::set(&db, KEY, "reviewer", &moved, T0).unwrap_err();
    assert!(
        e.message().contains("overlord's generated peers text"),
        "{}",
        e.message()
    );
    let peers = crate::swarm::parts::repo_part("peers")
        .unwrap()
        .shipped_doc()
        .unwrap()
        .rules
        .into_iter()
        .find(|r| r.id == "peers")
        .unwrap()
        .body;
    let ok = format!(
        "[header]\ntext = '''\nHow {{{{ MAIN }}}}'s {{{{ t_session_many }}}} reach each other.\n'''\n\n[[rule]]\nid = \"peers\"\ntext = '''\n{peers}\n'''\n"
    );
    prompts::set(&db, KEY, "peers", &ok, T0).unwrap();
    assert_eq!(
        overlord_core::prompt_doc::PromptDoc::parse(
            &prompts::state_of(&db, KEY, "peers").unwrap().text
        )
        .unwrap(),
        overlord_core::prompt_doc::PromptDoc::parse(&ok).unwrap()
    );

    // A ruled prompt must read as its TOML document: the main session's amendments name its rules by id.
    let free = "{{ KEY }} {{ MAIN }} {{ PEERS_START }}, free text as before";
    let e = prompts::set(&db, KEY, "reviewer", free, T0).unwrap_err();
    assert!(
        e.message()
            .starts_with("the Reviewer prompt does not parse: "),
        "{}",
        e.message()
    );
    let twice = format!(
        "{}\n[[rule]]\nid = \"ask\"\ntext = \"Again.\"\n",
        def("worker").unwrap().default
    );
    let e = prompts::set(&db, KEY, "worker", &twice, T0).unwrap_err();
    assert!(
        e.message().contains("rule `ask` appears twice"),
        "{}",
        e.message()
    );
    assert_eq!(
        prompts::state_of(&db, KEY, "worker").unwrap().state,
        State::Default
    );
}

#[test]
fn a_default_that_changed_since_the_override_was_written_is_flagged_until_it_is_reverted() {
    let db = world();
    prompts::set(&db, KEY, "footprint-rank", "Mine.", T0).unwrap();
    assert!(
        !prompts::state_of(&db, KEY, "footprint-rank")
            .unwrap()
            .default_changed
    );
    // A release shipped another default: the override's remembered hash no longer matches.
    db.conn()
        .execute(
            "UPDATE prompt_overrides SET default_sha='from-an-older-release' WHERE id='footprint-rank'",
            [],
        )
        .unwrap();
    let state = prompts::state_of(&db, KEY, "footprint-rank").unwrap();
    assert!(state.default_changed);
    assert_eq!(state.text, "Mine.", "the override still runs");
    // Saving it again against the current default clears the flag.
    prompts::set(&db, KEY, "footprint-rank", "Mine.", T0).unwrap();
    assert!(
        !prompts::state_of(&db, KEY, "footprint-rank")
            .unwrap()
            .default_changed
    );
    // Every shipped prompt's own default passes its own check.
    for d in DEFS {
        d.check(d.default)
            .unwrap_or_else(|e| panic!("{}: {}", d.id, e.message()));
    }
}

struct Cli {
    _host: verb_support::Hosted,
    world: World,
}

impl Cli {
    fn new() -> Cli {
        let world = World::new();
        let mut rpc = FakeRpc::new();
        rpc.child("Q").pid = std::process::id();
        let host = verb_support::host(
            &world.state_dir(),
            Arc::new(FakeHost::of(Arc::new(Mutex::new(rpc)))),
        );
        let cli = Cli { _host: host, world };
        let (code, out, err) = cli.run(&["init", "--project", KEY, "--main", "Q"], None);
        assert_eq!(code, 0, "{out}{err}");
        cli
    }

    /// `overlord <args>`: as the main session `Q`, or with no session name (the user's shell). Exit code, stdout, stderr.
    fn run(&self, args: &[&str], session: Option<&str>) -> (i32, String, String) {
        let mut cli = verb_support::Cli::new(&self.world);
        cli.args(args);
        match session {
            Some(a) => cli.env("OVERLORD_SESSION", a),
            None => cli.env_remove("OVERLORD_SESSION"),
        };
        let out = cli.approved().run();
        (out.code, out.stdout, out.stderr)
    }

    /// As [`run`](Self::run), but the user approves nothing: what a gated verb answers its first call.
    fn run_unapproved(&self, args: &[&str], session: Option<&str>) -> (i32, String, String) {
        let mut cli = verb_support::Cli::new(&self.world);
        cli.args(args);
        match session {
            Some(a) => cli.env("OVERLORD_SESSION", a),
            None => cli.env_remove("OVERLORD_SESSION"),
        };
        let out = cli.run();
        (out.code, out.stdout, out.stderr)
    }
}

/// An edit of a part of a session's stack is its workspace's alone (Q1 of the Prompts & Roles study): only that
/// workspace is rebriefed, and another, even one whose rebrief would fail, keeps the shipped part.
#[test]
fn editing_a_part_rewrites_its_workspaces_briefs_alone() {
    let cli = Cli::new();
    let blocked = "/test/blocked";
    let (code, out, err) = cli.run(&["init", "--project", blocked, "--main", "Z"], None);
    assert_eq!(code, 0, "{out}{err}");
    // A file where the workspace's brief directory belongs: its rebrief cannot take its lock.
    let dir = crate::swarm::panes::brief_dir(blocked, &cli.world.state_dir());
    std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
    std::fs::write(&dir, "in the way").unwrap();

    let edited = format!(
        "{}\n[[rule]]\nid = \"one-more\"\ntext = \"One more line.\"\n",
        def("worker").unwrap().default
    );
    let (code, out, err) = cli.run(
        &[
            "prompt",
            "set",
            "--project",
            KEY,
            "--id",
            "worker",
            "--text",
            &edited,
        ],
        None,
    );
    assert_eq!(code, 0, "{out}{err}");
    let state: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(state["state"], "overridden");
    let briefs = state["briefs"].as_array().unwrap();
    assert_eq!(briefs.len(), 1, "{state}");
    assert_eq!(briefs[0]["workspace"], KEY, "{state}");
    assert!(briefs[0]["changed"].is_boolean(), "{state}");
    assert!(briefs[0].get("error").is_none(), "{state}");

    let (code, shown, err) = cli.run(
        &["prompt", "show", "--project", KEY, "--id", "worker"],
        Some("Q"),
    );
    assert_eq!(code, 0, "{err}");
    let shown = overlord_core::prompt_doc::PromptDoc::parse(&shown).unwrap();
    assert_eq!(
        shown,
        overlord_core::prompt_doc::PromptDoc::parse(&edited).unwrap()
    );
    let (code, other, err) = cli.run(
        &["prompt", "show", "--project", blocked, "--id", "worker"],
        Some("Z"),
    );
    assert_eq!(code, 0, "{err}");
    assert_eq!(other.trim_end(), def("worker").unwrap().default.trim_end());
}

#[test]
fn the_verbs_show_the_override_over_the_default_and_only_the_user_writes() {
    let cli = Cli::new();
    let shipped = def("footprint-rank").unwrap().default;
    let show = |extra: &[&str]| {
        let mut args = vec!["prompt", "show", "--project", KEY, "--id", "footprint-rank"];
        args.extend_from_slice(extra);
        let (code, out, err) = cli.run(&args, Some("Q"));
        assert_eq!(code, 0, "{err}");
        out
    };
    assert_eq!(show(&[]).trim_end(), shipped.trim_end());

    // The main session is refused a write, however it asks.
    let (code, out, err) = cli.run(
        &[
            "prompt",
            "set",
            "--project",
            KEY,
            "--id",
            "footprint-rank",
            "--text",
            "x",
        ],
        Some("Q"),
    );
    assert_eq!(code, 1, "{out}{err}");
    assert!(
        format!("{out}{err}").contains("only the user"),
        "{out}{err}"
    );
    assert_eq!(show(&[]).trim_end(), shipped.trim_end());

    // the user's token waits for the user's approval first and changes nothing.
    let (code, out, err) = cli.run_unapproved(
        &[
            "prompt",
            "set",
            "--project",
            KEY,
            "--id",
            "footprint-rank",
            "--text",
            "Short.",
        ],
        None,
    );
    assert_eq!(code, 2, "{out}{err}");
    let waiting: Value = serde_json::from_str(out.trim()).unwrap();
    assert!(waiting["approval"].is_i64(), "{out}");
    assert_eq!(show(&[]).trim_end(), shipped.trim_end());

    // once approved, the user's shell writes; a restart (each verb is a new process) keeps it.
    let (code, out, err) = cli.run(
        &[
            "prompt",
            "set",
            "--project",
            KEY,
            "--id",
            "footprint-rank",
            "--text",
            "Short.",
        ],
        None,
    );
    assert_eq!(code, 0, "{err}");
    let state: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(state["state"], "overridden");
    assert_eq!(show(&[]).trim_end(), "Short.");
    assert_eq!(show(&["--default"]).trim_end(), shipped.trim_end());

    // A text that opens like a flag (a bullet list, front matter) goes in the explicit form, as the settings page sends it.
    let (code, _, err) = cli.run(
        &[
            "prompt",
            "set",
            "--project",
            KEY,
            "--id",
            "footprint-rank",
            "--text=- short\n---",
        ],
        None,
    );
    assert_eq!(code, 0, "{err}");
    assert_eq!(show(&[]).trim_end(), "- short\n---");
    let (code, _, err) = cli.run(
        &[
            "prompt",
            "set",
            "--project",
            KEY,
            "--id",
            "footprint-rank",
            "--text",
            "Short.",
        ],
        None,
    );
    assert_eq!(code, 0, "{err}");

    let (_, list, _) = cli.run(&["prompt", "list", "--project", KEY], Some("Q"));
    let list: Value = serde_json::from_str(&list).unwrap();
    let footprint = list["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "footprint-rank")
        .unwrap();
    assert_eq!(footprint["state"], "overridden");
    assert_eq!(
        footprint["rules"],
        Value::Null,
        "a tool prompt has no rules"
    );
    let worker = list["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "worker")
        .unwrap();
    assert_eq!(worker["rules"]["total"], 11);
    assert_eq!(worker["rules"]["withExamplePair"], 1);

    let (code, out, err) = cli.run(
        &[
            "prompt",
            "unset",
            "--project",
            KEY,
            "--id",
            "footprint-rank",
        ],
        Some("Q"),
    );
    assert_eq!(code, 1);
    assert!(
        format!("{out}{err}").contains("only the user"),
        "{out}{err}"
    );
    let (code, _, err) = cli.run(
        &[
            "prompt",
            "unset",
            "--project",
            KEY,
            "--id",
            "footprint-rank",
        ],
        None,
    );
    assert_eq!(code, 0, "{err}");
    assert_eq!(show(&[]).trim_end(), shipped.trim_end());

    let (code, out, err) = cli.run(
        &[
            "prompt",
            "set",
            "--project",
            KEY,
            "--id",
            "footprint-rank",
            "--text",
            " ",
        ],
        None,
    );
    assert_eq!(code, 1);
    assert!(
        format!("{out}{err}").contains("cannot be empty"),
        "{out}{err}"
    );
}

#[test]
fn the_settings_page_lists_every_prompt_read_at_each_use_changed_only_while_overridden() {
    let world = World::new();
    std::fs::create_dir_all(world.state_dir()).unwrap();
    let db = Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
    init_workspace(
        &db,
        KEY,
        "Q",
        T0,
        &WorkspaceFields {
            ..WorkspaceFields::default()
        },
    )
    .unwrap();
    let rows = |db: &Db| {
        settings(db, &world.env, KEY)
            .unwrap()
            .into_iter()
            .filter(|r| r.id.starts_with("prompt."))
            .collect::<Vec<_>>()
    };
    let before = rows(&db);
    let live: Vec<_> = DEFS.iter().filter(|d| d.reach == Reach::Live).collect();
    assert_eq!(before.len(), live.len());
    for (row, d) in before.iter().zip(live) {
        assert_eq!(row.id, format!("prompt.{}", d.id));
        assert_eq!(row.default.as_deref(), Some(d.default));
        assert_eq!(row.value.as_deref(), Some(d.default));
        assert!(!row.prompt.as_ref().unwrap().overridden);
    }
    prompts::set(&db, KEY, "footprint-rank", "Mine.", T0).unwrap();
    let row = rows(&db)
        .into_iter()
        .find(|r| r.id == "prompt.footprint-rank")
        .unwrap();
    assert_eq!(row.value.as_deref(), Some("Mine."));
    assert_eq!(
        row.default.as_deref(),
        Some(def("footprint-rank").unwrap().default)
    );
    assert!(row.prompt.unwrap().overridden);
    assert_eq!(row.unset.unwrap()[..2], ["prompt", "unset"]);
}

#[test]
fn the_prompts_vigie_owns_are_refused_while_vigie_is_off_and_listed_nowhere_locally() {
    let cli = Cli::new();
    for id in ["reply-draft", "scout-scan", "calendar-order"] {
        assert!(def(id).is_err(), "{id} is not a local prompt");
        for (args, who) in [
            (
                vec!["prompt", "show", "--project", KEY, "--id", id],
                Some("Q"),
            ),
            (
                vec!["prompt", "set", "--project", KEY, "--id", id, "--text", "x"],
                None,
            ),
            (vec!["prompt", "unset", "--project", KEY, "--id", id], None),
        ] {
            let (code, out, err) = cli.run(&args, who);
            assert_eq!(code, 1, "{args:?}: {out}{err}");
            assert!(
                format!("{out}{err}").contains("to-dos are off"),
                "{args:?}: {out}{err}"
            );
        }
    }
    let (_, list, _) = cli.run(&["prompt", "list", "--project", KEY], Some("Q"));
    let list: Value = serde_json::from_str(&list).unwrap();
    let listed: Vec<&str> = list["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(listed, DEFS.iter().map(|d| d.id).collect::<Vec<_>>());
}

#[test]
fn voice_prints_the_rules_then_the_default_until_the_user_saves_a_text_and_again_after_a_reset() {
    let cli = Cli::new();
    let voice = |who: Option<&str>| {
        let args: &[&str] = if who.is_some() {
            &["voice"]
        } else {
            &["voice", "--project", KEY]
        };
        let (code, out, err) = cli.run(args, who);
        assert_eq!(code, 0, "{out}{err}");
        out
    };
    let default = format!(
        "{}\n\nVoice:\n{}\n",
        prompts::voice::RULES,
        prompts::voice::DEFAULT.trim_end()
    );
    // A fresh install: the neutral default, to the main session, a worker's name and the user's shell alike.
    assert_eq!(voice(Some("Q")).trim_end(), default.trim_end());
    assert_eq!(voice(None).trim_end(), default.trim_end());
    assert!(prompts::voice::RULES.contains("Send only when your task asks you to send"));
    assert!(prompts::voice::RULES.contains("Never state a fact you did not check"));

    // An edit is what the very next call prints; the rules stay.
    let (code, out, err) = cli.run(
        &[
            "prompt",
            "set",
            "--project",
            KEY,
            "--id",
            "voice",
            "--text",
            "Dry. Lowercase. Sign: z.",
        ],
        None,
    );
    assert_eq!(code, 0, "{out}{err}");
    let edited = voice(Some("Q"));
    assert!(edited.starts_with(prompts::voice::RULES), "{edited}");
    assert!(
        edited.contains("Voice:\nDry. Lowercase. Sign: z."),
        "{edited}"
    );
    assert!(
        !edited.contains(prompts::voice::DEFAULT.trim_end()),
        "{edited}"
    );
    let (code, out, err) = cli.run(
        &[
            "prompt",
            "set",
            "--project",
            KEY,
            "--id",
            "voice",
            "--text",
            "Warm. French.",
        ],
        None,
    );
    assert_eq!(code, 0, "{out}{err}");
    assert!(voice(Some("Q")).contains("Voice:\nWarm. French."));

    // A reset gives the default back.
    let (code, out, err) = cli.run(
        &["prompt", "unset", "--project", KEY, "--id", "voice"],
        None,
    );
    assert_eq!(code, 0, "{out}{err}");
    assert_eq!(voice(Some("Q")).trim_end(), default.trim_end());
}

/// Overrides written before the prompts were TOML, as Settings saved them (a shipped default edited in place: its
/// `<rule id>` blocks, the Lead System's `{% if not user_named %}` around a rule, the worker's closing `start`, text
/// between rules) or as free prose. Migration 80 makes each a TOML prompt that passes its check and reads, line for line,
/// what the old text rendered to; only rule tags and blank lines differ.
#[test]
fn an_override_from_before_the_toml_prompts_still_reads_the_same_after_migration_80() {
    use overlord_core::template::{TemplateValue, render};

    let common = "Opening line, {{ W }}.\n\n<rule id=\"session\">\nYou are {{ W }}; the main session is {{ MAIN }}.\n</rule>\nBetween two rules.\n\n<rule id=\"voice\">\nCall the voice tool.\n</rule>\n\nClosing line.\n";
    let worker = "<rule id=\"ask\">\nNever ask; {{ MAIN }} decides.\n- Do: pick 3.\n- Don't: ask \"3 or 5?\".\n</rule>\n\n<rule id=\"peers\">\n{{ PEERS_START }}\n</rule>\n\n<rule id=\"start\">\nA task reaches you as a prompt: start it.\n</rule>\n";
    let lead = "<rule id=\"role\">\nYou are the main session, {{ MAIN }}.\n</rule>\n{% if not user_named %}\n<rule id=\"user-name\">\nAsk for the name.\n</rule>\n{% endif %}\n<rule id=\"delegate\">\nYou delegate.\n</rule>\n";
    let orchestrator = "You are {{ S }}, {{ KEY }}, {{ MAIN }}.\n\n1. {{ PEERS_START }}\n2. It's ''' and \"\"\" here.\n";
    let olds = [
        ("common", common),
        ("worker", worker),
        ("lead-system", lead),
        ("orchestrator", orchestrator),
    ];

    let c = rusqlite::Connection::open_in_memory().unwrap();
    overlord_db::migrate(&c, &overlord_db::MIGRATIONS[..79]).unwrap();
    for (id, text) in olds {
        c.execute(
            "INSERT INTO prompt_overrides (id, text, default_sha, set_ts) VALUES (?, ?, 's', 0)",
            [id, text],
        )
        .unwrap();
    }
    overlord_db::migrate(&c, &overlord_db::MIGRATIONS[..85]).unwrap();

    let lines = |text: &str| -> Vec<String> {
        text.split('\n')
            .filter(|l| !l.trim().is_empty() && !l.starts_with("<rule id=\"") && *l != "</rule>")
            .map(str::to_owned)
            .collect()
    };
    for (id, old) in olds {
        let new: String = c
            .query_row(
                "SELECT text FROM prompt_overrides WHERE id = ?",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        let d = def(id).unwrap();
        d.check(&new)
            .unwrap_or_else(|e| panic!("{id}: {}\n{new}", e.message()));
        for named in [false, true] {
            let mut values =
                crate::swarm::brief::prompt_values(&crate::swarm::brief::PromptFields {
                    key: "/k",
                    name: "Ann",
                    main: "Ada",
                    workspace_label: None,
                    vocab: &crate::vocab::Vocabulary::default(),
                    profile: crate::profile::Profile::Worker,
                    instance: None,
                });
            values.insert("user_named".to_owned(), TemplateValue::Flag(named));
            let was = render(old, &values, id).unwrap();
            let now = d.render(&new, &values).unwrap();
            // The worker's `- Do:`/`- Don't:` lines stay text of its rule: only the shipped prompt has examples.
            assert_eq!(lines(&now), lines(&was), "{id}, user named: {named}\n{new}");
        }
    }
    let worker = overlord_core::prompt_doc::PromptDoc::parse(
        &c.query_row(
            "SELECT text FROM prompt_overrides WHERE id = 'worker'",
            [],
            |r| r.get::<_, String>(0),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(worker.footer, "A task reaches you as a prompt: start it.");
    assert_eq!(
        worker
            .rules
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        ["ask", "peers"]
    );
    let lead = overlord_core::prompt_doc::PromptDoc::parse(
        &c.query_row(
            "SELECT text FROM prompt_overrides WHERE id = 'lead-system'",
            [],
            |r| r.get::<_, String>(0),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        lead.rules
            .iter()
            .map(|r| (r.id.as_str(), r.when.is_some()))
            .collect::<Vec<_>>(),
        [("role", false), ("user-name", true), ("delegate", false)]
    );
}
