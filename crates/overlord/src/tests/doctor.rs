//! The doctor's cases from the TS suite, through the built binary in a world of its own. The copy check runs on a db
//! made here; the live db (`$HOME`'s state dir) is never created.
//!
//! Translated: "checks the copy it is given and never opens the default db" (its stale-migration setup goes: a Rust db
//! has no migration history to lag, so the default db's absence is asserted instead), "refuses the live db before
//! opening it", the refusal of a missing copy, `--repair`, `--json`'s 20-diff cut, and the usage errors.
//! Left out: the subject entity's rows of the TS case (`addSubject`): the subject entity is gone (10's Decision 15),
//! and the queue entity with the merge queue, so the copy holds one upgrade row instead.

use std::path::PathBuf;

use crate::doctor::{DoctorArgs, doctor};
use crate::tests::verb_support::{Cli, CliOut};
use overlord_db::state::seed_new;
use overlord_db::{Db, live_db_path};
use overlord_testkit::World;
use serde_json::Value;

const TARGET: &str = "deadbeef";
const T0: f64 = 1_800_000_000.0;

/// A copy of overlord.db under the world, with one workspace.
fn copy_of(world: &World) -> (PathBuf, Db) {
    let path = world.root().join("copy").join("state.db");
    let db = Db::open(&path, &world.env).unwrap();
    db.conn()
        .execute(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/g/w', ?1, ?1)",
            [T0],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO sessions (workspace, name, profile, main, pane, created_ts) VALUES ('/g/w', 'Lead', 'lead', 1, 'p0', ?1)",
            [T0],
        )
        .unwrap();
    (path, db)
}

fn add_upgrade_rows(db: &Db, n: i64) {
    for id in 1..=n {
        db.conn()
            .execute(
                "INSERT INTO upgrades (id, target, by, requested_ts) VALUES (?1, ?2, 'Lead', ?3)",
                rusqlite::params![id, TARGET, T0],
            )
            .unwrap();
    }
}

/// Make every shadow row vanish, as a writer that bypasses the projector would leave it: the guard triggers allow it
/// only under the projector's token.
fn forget_the_shadow(db: &Db) {
    db.tx(|_| {
        overlord_db::state::with_token(db, || {
            db.conn().execute("DELETE FROM upgrade_view_shadow", [])?;
            Ok(())
        })
    })
    .unwrap();
}

fn run(world: &World, args: &[&str]) -> CliOut {
    Cli::new(world).args(["doctor"]).args(args).run_local()
}

fn json(out: &CliOut) -> Value {
    serde_json::from_str(&out.stdout)
        .unwrap_or_else(|e| panic!("{e}: {} / {}", out.stdout, out.stderr))
}

fn text(out: &CliOut) -> String {
    out.stderr.clone()
}

fn env_default_db(world: &World) -> PathBuf {
    world.state_dir().join("state.db")
}

#[test]
fn checks_the_copy_it_is_given_and_never_opens_the_default_db() {
    let world = World::new();
    let (copy, db) = copy_of(&world);
    add_upgrade_rows(&db, 1);
    drop(db);
    let out = run(&world, &["--db", copy.to_str().unwrap(), "--seed"]);
    assert_eq!(text(&out), "");
    assert_eq!(out.code, 0);
    let got = json(&out);
    assert_eq!(got["seeded"], serde_json::json!({"upgrade": 1}));
    assert_eq!(got["replay"]["ok"], true);
    assert_eq!(got["replay"]["entities"], 1);
    assert_eq!(got["replay"]["facts"], 1);
    assert_eq!(
        got["shadow"]["byOwner"],
        serde_json::json!({"unowned": 0, "upgrade": 0})
    );
    assert!(
        !env_default_db(&world).exists(),
        "the default db was opened"
    );
}

#[test]
fn refuses_the_live_db_before_opening_it() {
    let world = World::new();
    let live = live_db_path(&world.env);
    let out = run(&world, &["--db", live.to_str().unwrap(), "--seed"]);
    assert_eq!(out.code, 1);
    let message = json(&out)["error"].as_str().unwrap().to_owned();
    assert_eq!(
        message,
        format!(
            "overlord doctor runs on a copy of overlord.db in this slice, not on {}: copy it with sqlite3 \".backup\", then pass the copy to --db",
            live.display()
        )
    );
    assert!(!live.exists());
}

#[test]
fn refuses_an_alias_of_the_live_db() {
    let world = World::new();
    let live = live_db_path(&world.env);
    std::fs::create_dir_all(live.parent().unwrap()).unwrap();
    std::fs::write(&live, []).unwrap();
    let alias = world.root().join("alias.db");
    std::fs::hard_link(&live, &alias).unwrap();

    let ran = run(&world, &["--db", alias.to_str().unwrap()]);
    assert_eq!(ran.code, 1);
    assert!(
        json(&ran)["error"]
            .as_str()
            .unwrap()
            .contains("overlord doctor runs on a copy")
    );
    assert_eq!(std::fs::read(&live).unwrap(), Vec::<u8>::new());
}

#[test]
fn refuses_a_copy_that_does_not_exist_and_never_makes_one() {
    let world = World::new();
    let missing = world.root().join("nope.db");
    let out = run(&world, &["--db", missing.to_str().unwrap()]);
    assert_eq!(out.code, 1);
    assert_eq!(
        json(&out)["error"],
        Value::from(format!(
            "{} does not exist: overlord doctor checks a copy of overlord.db, never a new db",
            missing.display()
        ))
    );
    assert!(!missing.exists());
}

#[test]
fn repair_rebuilds_a_shadow_that_no_longer_follows_the_log() {
    let world = World::new();
    let (copy, db) = copy_of(&world);
    add_upgrade_rows(&db, 2);
    seed_new(&db, T0, "test").unwrap();
    forget_the_shadow(&db);
    drop(db);
    let path = copy.to_str().unwrap();
    let broken = json(&run(&world, &["--db", path]));
    assert_eq!(broken["repaired"], false);
    assert_eq!(broken["replay"]["ok"], false);
    assert_eq!(broken["replay"]["diffs"].as_array().unwrap().len(), 2);
    assert_eq!(broken["replay"]["diffs"][0]["field"], "missing");
    let repaired = json(&run(&world, &["--db", path, "--repair"]));
    assert_eq!(repaired["repaired"], true);
    assert_eq!(repaired["replay"]["ok"], true);
    assert_eq!(repaired["replay"]["diffs"], serde_json::json!([]));
}

#[test]
fn without_json_the_first_twenty_diffs_and_cells_show_and_json_shows_all() {
    let world = World::new();
    let (copy, db) = copy_of(&world);
    add_upgrade_rows(&db, 25);
    seed_new(&db, T0, "test").unwrap();
    forget_the_shadow(&db);
    drop(db);
    let path = copy.to_str().unwrap();
    let short = json(&run(&world, &["--db", path]));
    assert_eq!(short["replay"]["diffs"].as_array().unwrap().len(), 20);
    assert_eq!(short["replay"]["entities"], 25);
    assert_eq!(short["shadow"]["liveOnly"].as_array().unwrap().len(), 25);
    let full = json(&run(&world, &["--db", path, "--json"]));
    assert_eq!(full["replay"]["diffs"].as_array().unwrap().len(), 25);
}

#[test]
fn a_copy_db_with_no_seed_flag_reports_seeded_null_and_leaves_rows_unseeded() {
    let world = World::new();
    let (copy, db) = copy_of(&world);
    add_upgrade_rows(&db, 1);
    drop(db);
    let got = json(&run(&world, &["--db", copy.to_str().unwrap()]));
    assert_eq!(got["seeded"], Value::Null);
    assert_eq!(got["replay"]["facts"], 0);
    assert_eq!(got["shadow"]["liveOnly"], serde_json::json!(["upgrade:1"]));
}

/// A live session token whose session has no row is named, with the day it was minted and where; a token of a session
/// whose row is merely retired is not one — retiring a session is deliberate — and neither is a revoked token.
#[test]
fn names_the_live_session_tokens_whose_session_has_no_row() {
    let world = World::new();
    let (copy, db) = copy_of(&world);
    db.conn()
        .execute(
            "INSERT INTO sessions (workspace, name, profile, main, created_ts, retired_ts)
               VALUES ('/g/w', 'Retired', 'worker', 0, ?1, ?1)",
            [T0],
        )
        .unwrap();
    for (hash, session, revoked) in [
        ("live", "Lead", false),
        ("orphan", "TangledGauss", false),
        ("orphan-revoked", "StickyTharp", true),
        ("retired", "Retired", false),
    ] {
        db.conn()
            .execute(
                "INSERT INTO client_tokens (hash, kind, workspace, session, created_ts, revoked_ts)
                 VALUES (?1, 'session', '/g/w', ?2, ?3, CASE WHEN ?4 THEN ?3 END)",
                rusqlite::params![hash, session, T0, revoked],
            )
            .unwrap();
    }
    drop(db);
    let got = json(&run(&world, &["--db", copy.to_str().unwrap()]));
    assert_eq!(got["orphanedTokens"]["count"], 1);
    assert_eq!(
        got["orphanedTokens"]["sessions"],
        serde_json::json!([format!("TangledGauss {T0}")])
    );
}

#[test]
fn bare_doctor_is_a_usage_error_naming_the_missing_option() {
    let world = World::new();
    let out = run(&world, &[]);
    assert_eq!(out.code, 2);
    let said = text(&out);
    assert!(
        said.starts_with("error: the following arguments are required: --db (or --host)\n"),
        "{said}"
    );
    assert!(said.contains("Usage: overlord doctor [OPTIONS]"), "{said}");
}

#[test]
fn host_takes_no_other_option() {
    let world = World::new();
    let out = run(&world, &["--host", "--seed"]);
    assert_eq!(out.code, 2);
    assert!(text(&out).starts_with("error: --host takes no other option\n"));
}

#[test]
fn host_prints_the_tool_table_and_exits_by_its_verdict() {
    let world = World::new();
    // No tool on PATH: the table is deterministic and nothing real runs.
    let no_tools = world.root().join("empty");
    std::fs::create_dir_all(&no_tools).unwrap();
    let out = Cli::new(&world)
        .args(["doctor", "--host"])
        .env("PATH", no_tools.to_str().unwrap())
        .env("HOME", world.root().join("home").to_str().unwrap())
        .run_local();
    assert_eq!(out.code, 1);
    let stdout = out.stdout.clone();
    assert!(stdout.starts_with("tool"), "{stdout}");
    for hard in ["git", "gh", "just", "omp"] {
        assert!(
            stdout
                .lines()
                .any(|l| l.starts_with(hard) && l.contains("hard") && l.ends_with("MISSING")),
            "{hard}: {stdout}"
        );
    }
    assert!(
        !stdout.lines().any(|l| l.starts_with("launchctl")),
        "{stdout}"
    );
    assert!(
        stdout.contains(&format!("\nomp: {}\n", crate::omp::OMP_INSTALL)),
        "{stdout}"
    );
    assert!(stdout.contains("git: apt install git"), "{stdout}");
    assert!(
        stdout.contains("provider: not ready: ") && stdout.contains("Mimic is not set up"),
        "{stdout}"
    );
    assert!(!stdout.contains("raven"), "{stdout}");
    assert!(
        stdout.contains("\nlavish: stopped (starts on demand)\n"),
        "{stdout}"
    );
    // Nothing of the doctor's own execs is on that PATH either: every runtime program is named, `rsync` first.
    let last = stdout.lines().last().unwrap_or_default();
    assert!(
        last.starts_with("runtime: rsync is not on PATH (needed by backup)"),
        "{stdout}"
    );
}

#[test]
fn janitor_has_left_the_tree() {
    let world = World::new();
    let out = Cli::new(&world).args(["janitor", "show"]).run_local();
    assert_eq!(out.code, 2);
    let said = text(&out);
    assert!(said.contains("unrecognized subcommand 'janitor'"), "{said}");
}

/// `doctor` called directly, as the handler calls it: the live path refused, the copy checked.
#[test]
fn the_function_refuses_the_live_path_it_is_given() {
    let world = World::new();
    let live = world.root().join("live.db");
    let err = doctor(
        &DoctorArgs {
            db: live.clone(),
            seed: true,
            repair: false,
            json: false,
        },
        T0,
        &world.env,
        &live,
    )
    .unwrap_err();
    assert!(err.message().contains("runs on a copy of overlord.db"));
    assert!(!live.exists());
}
