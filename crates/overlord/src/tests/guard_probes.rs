//! The host the guard reads: `HostProbe` (a live session: git and gh through their CLIs, the rc snapshot, merge
//! slots from overlordd). overlordd is a verb server over a world with the workspace `KEY`, its main session `Q` and a
//! worker `Ann` holding a called slot for `o/r#5`.

use std::cell::RefCell;

use overlord_core::Env;
use overlord_core::exec::{FakeExec, Ran};
use overlord_core::guard::{Defs, Probe, RepoForm, RowRef, Standing};
use overlord_core::http::HttpRoute;
use overlord_db::Db;
use overlord_testkit::World;

use super::verb_support::{Cli, VerbServer};
use crate::guard::facts::forget;
use crate::guard::host::HostProbe;
use crate::store::sessions::{NewSession, add_worker};

const KEY: &str = "/test/guard-probes";
const NOW: f64 = 1_764_000_000.0;

/// A world with the workspace `KEY` (main `Q`, worker `Ann`), and Ann's called merge slot #1 for `o/r#5`.
fn world() -> World {
    let mut world = World::new();
    world.env = world.env.clone().with("OVERLORD_NOW", "1764000000");
    let out = Cli::new(&world)
        .args(["init", "--project", KEY, "--main", "Q"])
        .env_remove("OVERLORD_SESSION")
        .run();
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    let db = Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
    add_worker(
        &db,
        KEY,
        NewSession {
            name: "Ann",
            ..NewSession::default()
        },
        1.0,
    )
    .unwrap();
    // A slot is a ticket's work (`merge_slot` names it): Ann's ticket `s`, the slug every slot row here carries.
    db.conn()
        .execute(
            "INSERT INTO subjects (workspace, slug, title, session, created_ts) VALUES (?1, 's', '', 'Ann', ?2)",
            rusqlite::params![KEY, NOW],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO merge_slot (workspace, slot_no, repo, pr, base, slug, session, head_sha, state, ordered_ts, called_ts, expires_ts, updated_ts)
             VALUES (?1, 1, 'o/r', 5, 'main', 's', 'Ann', 'abc', 'called', ?2, ?2, ?3, ?2)",
            rusqlite::params![KEY, NOW, NOW + 600.0],
        )
        .unwrap();
    world
}

/// `session`'s environment toward a verb server over `world`.
fn client_env(world: &World, server: &VerbServer, session: &str) -> Env {
    world
        .env
        .clone()
        .with("OVERLORD_URL", &server.url)
        .with("OVERLORD_TOKEN", server.token(Some(session), Some(KEY)))
}

fn row(repo: &str, pr: i64) -> RowRef {
    RowRef {
        repo: Some(repo.to_owned()),
        pr: Some(pr),
        ..RowRef::default()
    }
}

fn slot(no: i64) -> RowRef {
    RowRef {
        slot: Some(no),
        ..RowRef::default()
    }
}

fn words(w: &[&str]) -> Vec<String> {
    w.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn a_slot_s_owner_and_the_callers_call_are_overlordds_answer() {
    forget();
    let world = world();
    let server = VerbServer::start(&world.env);
    let exec = FakeExec::new();
    let rc = RefCell::new(None);
    let ann_env = client_env(&world, &server, "Ann");
    let ann = HostProbe::new(&ann_env, &exec, Some(KEY), &rc);
    assert_eq!(ann.owner(&row("o/r", 5)), Ok(Some("Ann".to_owned())));
    assert_eq!(ann.owner(&row("o/r", 6)), Ok(None));
    assert_eq!(ann.owner(&slot(1)), Ok(Some("Ann".to_owned())));
    assert_eq!(ann.owner(&slot(2)), Ok(None));
    assert_eq!(ann.holds_call("o/r", 5), Ok(true));
    assert_eq!(ann.holds_call("o/r", 6), Ok(false));
    assert_eq!(ann.holds_call("other/r", 5), Ok(false));

    forget();
    let main_env = client_env(&world, &server, "Q");
    let main = HostProbe::new(&main_env, &exec, Some(KEY), &rc);
    assert_eq!(main.owner(&row("o/r", 5)), Ok(Some("Ann".to_owned())));
    assert_eq!(main.holds_call("o/r", 5), Ok(false), "Q holds no call");

    forget();
    let keyless = HostProbe::new(&ann_env, &exec, None, &rc);
    assert_eq!(keyless.owner(&row("o/r", 5)), Ok(None));
    assert_eq!(keyless.holds_call("o/r", 5), Ok(false));
    assert_eq!(
        keyless.admin_merge("o/r", Some(5)),
        Ok(false),
        "no workspace, no ladder"
    );
}

#[test]
fn the_ladder_and_its_yes_are_overlordds_answer_at_each_check() {
    forget();
    let world = world();
    let server = VerbServer::start(&world.env);
    let exec = FakeExec::new();
    let rc = RefCell::new(None);
    let ann_env = client_env(&world, &server, "Ann");
    // The default level, `on`: refused, whatever the pull request.
    let ann = HostProbe::new(&ann_env, &exec, Some(KEY), &rc);
    assert_eq!(ann.admin_merge("o/r", Some(5)), Ok(false));
    assert_eq!(ann.admin_merge("o/r", None), Ok(false));
    // `off`: every pull request of every repository, named or not.
    let db = Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
    crate::store::stored::store_value(&db, KEY, crate::config::stored::ADMIN_MERGE, "off", NOW)
        .unwrap();
    forget();
    let ann = HostProbe::new(&ann_env, &exec, Some(KEY), &rc);
    assert_eq!(ann.admin_merge("o/r", Some(5)), Ok(true));
    assert_eq!(ann.admin_merge("o/r", Some(6)), Ok(true));
    assert_eq!(ann.admin_merge("o/r", None), Ok(true));
    // An asking level answers for its own pull request once Ann's ask is stored.
    crate::store::stored::store_value(
        &db,
        KEY,
        crate::config::stored::ADMIN_MERGE,
        "ask-every-time",
        NOW,
    )
    .unwrap();
    forget();
    let ann = HostProbe::new(&ann_env, &exec, Some(KEY), &rc);
    assert_eq!(ann.admin_merge("o/r", Some(5)), Ok(false), "no yes yet");
    crate::merge::admin_grants::grant(&db, KEY, "o/r", 5, "Ann", "Lead", NOW).unwrap();
    forget();
    let ann = HostProbe::new(&ann_env, &exec, Some(KEY), &rc);
    assert_eq!(ann.admin_merge("o/r", Some(5)), Ok(true), "Ann's yes");
    assert_eq!(ann.admin_merge("o/r", Some(6)), Ok(false), "not another's");
    assert_eq!(
        ann.admin_merge("o/r", None),
        Ok(false),
        "a yes names a pull request"
    );
}

/// A merge the guard lets through with `--admin` is recorded by overlordd as the caller its token proves, on the pull
/// request's ticket, and an `ask-every-time` yes is spent on it.
#[test]
fn an_admin_merge_the_guard_lets_through_is_recorded_as_the_session_its_token_proves() {
    forget();
    let world = world();
    let server = VerbServer::start(&world.env);
    let exec = FakeExec::new();
    let rc = RefCell::new(None);
    let db = Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
    crate::store::stored::store_value(
        &db,
        KEY,
        crate::config::stored::ADMIN_MERGE,
        "ask-every-time",
        NOW,
    )
    .unwrap();
    crate::merge::admin_grants::grant(&db, KEY, "o/r", 5, "Ann", "Lead", NOW).unwrap();
    let ann_env = client_env(&world, &server, "Ann");
    let ann = HostProbe::new(&ann_env, &exec, Some(KEY), &rc);
    assert_eq!(ann.record_admin_merge("o/r", 5), Ok(()));
    let (kind, text, by): (String, String, Option<String>) = db
        .conn()
        .query_row(
            "SELECT kind, text, author FROM ticket_history
              WHERE workspace=?1 AND slug='s' AND kind='pr_merged'",
            [KEY],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(kind, "pr_merged");
    assert!(text.contains("merged with `--admin`"), "{text}");
    assert_eq!(by.as_deref(), Some("Ann"), "the caller the token proves");
    forget();
    assert_eq!(
        ann.admin_merge("o/r", Some(5)),
        Ok(false),
        "the yes is spent"
    );
    // A caller whose token proves no session records nothing, and is no refusal either.
    let user_env = world.env.clone();
    let nobody = HostProbe::new(&user_env, &exec, Some(KEY), &rc);
    assert_eq!(nobody.record_admin_merge("o/r", 6), Ok(()));
    let logged: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM admin_merge_event WHERE workspace=?1 AND kind='merged'",
            [KEY],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(logged, 1);
}

/// The `guard.push` ladder is overlordd's answer at each check, bound to a repository, a branch and the session its
/// token proves; the push the guard lets through is recorded, and an `ask-every-time` yes is spent on it.
#[test]
fn the_push_ladder_is_overlordds_answer_and_a_push_the_guard_lets_through_is_recorded() {
    forget();
    let world = world();
    let server = VerbServer::start(&world.env);
    let exec = FakeExec::new();
    let rc = RefCell::new(None);
    let ann_env = client_env(&world, &server, "Ann");
    let ann = HostProbe::new(&ann_env, &exec, Some(KEY), &rc);
    assert_eq!(
        ann.protected_push("o/r", "main"),
        Ok(false),
        "on by default"
    );
    let db = Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
    let level = |value: &str| {
        crate::store::stored::store_value(
            &db,
            KEY,
            crate::config::stored::PROTECTED_PUSH,
            value,
            NOW,
        )
        .unwrap();
        forget();
    };
    level("ask-every-time");
    let ann = HostProbe::new(&ann_env, &exec, Some(KEY), &rc);
    assert_eq!(ann.protected_push("o/r", "main"), Ok(false), "no yes yet");
    crate::merge::push_grants::grant(&db, KEY, "o/r", "main", "Ann", "Lead", NOW).unwrap();
    forget();
    let ann = HostProbe::new(&ann_env, &exec, Some(KEY), &rc);
    assert_eq!(ann.protected_push("o/r", "main"), Ok(true), "Ann's yes");
    assert_eq!(
        ann.protected_push("o/r", "master"),
        Ok(false),
        "not another branch"
    );
    assert_eq!(
        ann.protected_push("o/other", "main"),
        Ok(false),
        "not another repository"
    );
    assert_eq!(ann.record_protected_push("o/r", "main"), Ok(()));
    forget();
    assert_eq!(
        ann.protected_push("o/r", "main"),
        Ok(false),
        "the yes is spent"
    );
    let pushed: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM protected_push_event WHERE workspace=?1 AND kind='pushed' AND repo='o/r' AND branch='main'",
            [KEY],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(pushed, 1);
    // A caller whose token proves no session records nothing, and is no refusal either.
    let user_env = world.env.clone();
    let nobody = HostProbe::new(&user_env, &exec, Some(KEY), &rc);
    assert_eq!(nobody.record_protected_push("o/r", "main"), Ok(()));
    level("off");
    let ann = HostProbe::new(&ann_env, &exec, Some(KEY), &rc);
    assert_eq!(
        ann.protected_push("o/r", "anything"),
        Ok(true),
        "off lets every branch through"
    );
    let keyless = HostProbe::new(&ann_env, &exec, None, &rc);
    assert_eq!(
        keyless.protected_push("o/r", "main"),
        Ok(false),
        "no workspace, no ladder"
    );
}

#[test]
fn an_overlordd_nobody_answers_owns_no_slot_and_calls_nothing() {
    forget();
    let env = Env::empty()
        .with("OVERLORD_URL", "http://127.0.0.1:1")
        .with("OVERLORD_TOKEN", "ovl_a_none")
        .with_http_route("http://127.0.0.1:1", HttpRoute::Refused);
    let exec = FakeExec::new();
    let rc = RefCell::new(None);
    let probe = HostProbe::new(&env, &exec, Some(KEY), &rc);
    assert_eq!(probe.owner(&row("o/r", 5)), Ok(None));
    assert_eq!(probe.holds_call("o/r", 5), Ok(false));
    let e = probe.known_remote_paths().unwrap_err();
    assert_eq!(e.0, "overlordd's known repositories could not be read");
}

#[test]
fn the_known_remote_paths_are_the_local_remotes_of_every_repository_overlordd_knows() {
    forget();
    let world = world();
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let repo = root.join("clone");
    std::fs::create_dir(&repo).unwrap();
    std::fs::create_dir(root.join("origin.git")).unwrap();
    let db = Db::open(&overlord_db::path_in(&world.state_dir()), &world.env).unwrap();
    db.conn()
        .execute(
            "UPDATE workspaces SET cwd=?1 WHERE key=?2",
            rusqlite::params![repo.to_string_lossy(), KEY],
        )
        .unwrap();
    let server = VerbServer::start(&world.env);
    let env = client_env(&world, &server, "Ann");
    let config = "remote.origin.url ../origin.git\nremote.origin.pushurl ../origin.git\nremote.web.url https://h/x.git\n";
    let exec = FakeExec::new().on("config --get-regexp", Ran::ok(config));
    let rc = RefCell::new(None);
    let probe = HostProbe::new(&env, &exec, Some(KEY), &rc);
    assert_eq!(
        probe.known_remote_paths(),
        Ok(vec![root.join("origin.git").to_string_lossy().into_owned()]),
        "the push URL and the fetch URL name one path, and a network URL none"
    );
    forget();
    let none = HostProbe::new(&env, &exec, None, &rc);
    assert_eq!(none.known_remote_paths(), Ok(Vec::new()));
}

#[test]
fn the_default_branch_is_the_remote_head_without_its_remote() {
    let env = Env::empty();
    let rc = RefCell::new(None);
    let exec = FakeExec::new()
        .on("refs/remotes/origin/HEAD", Ran::ok("origin/main\n"))
        .on("refs/remotes/up/HEAD", Ran::ok("up/release/1\n"))
        .on("refs/remotes/bare/HEAD", Ran::ok("trunk\n"))
        .otherwise(Ran::code(1));
    let probe = HostProbe::new(&env, &exec, None, &rc);
    assert_eq!(
        probe.default_branch("/w", "origin"),
        Ok(Some("main".to_owned()))
    );
    assert_eq!(
        probe.default_branch("/w", "up"),
        Ok(Some("release/1".to_owned()))
    );
    assert_eq!(
        probe.default_branch("/w", "bare"),
        Ok(Some("trunk".to_owned()))
    );
    assert_eq!(probe.default_branch("/w", "gone"), Ok(None));
    assert_eq!(
        exec.calls()[0].argv,
        [
            "git",
            "-C",
            "/w",
            "symbolic-ref",
            "--short",
            "-q",
            "refs/remotes/origin/HEAD"
        ]
    );
}

#[test]
fn gh_aliases_are_the_named_lines_of_gh_alias_list() {
    let env = Env::empty();
    let rc = RefCell::new(None);
    let listing = "co:\tpr checkout\nmerge: pr merge --squash\n: nameless\nno colon here\n\n";
    let exec = FakeExec::new().on("gh alias list", Ran::ok(listing));
    let probe = HostProbe::new(&env, &exec, None, &rc);
    assert_eq!(
        probe.gh_aliases().unwrap().into_iter().collect::<Vec<_>>(),
        [
            ("co".to_owned(), "pr checkout".to_owned()),
            ("merge".to_owned(), "pr merge --squash".to_owned()),
        ]
    );
    let none = FakeExec::new().on("gh alias list", Ran::code(1));
    let probe = HostProbe::new(&env, &none, None, &rc);
    assert!(probe.gh_aliases().unwrap().is_empty());
}

#[test]
fn the_rc_snapshot_is_kept_until_an_rc_file_changes() {
    let home = tempfile::tempdir().unwrap();
    let env = Env::empty().with("HOME", home.path().to_string_lossy());
    let dump = format!(
        "banner\n\n{}\nalias m='gh pr merge'\n",
        crate::guard::DEFS_MARKER
    );
    let exec = FakeExec::new().on("bash -ic", Ran::ok(dump));
    let rc = RefCell::new(None);
    let probe = HostProbe::new(&env, &exec, None, &rc);
    let bash_calls = || exec.calls().iter().filter(|c| c.argv[0] == "bash").count();

    std::fs::write(home.path().join(".bashrc"), "alias m='gh pr merge'\n").unwrap();
    let first = probe.shell_defs().unwrap();
    assert_eq!(
        first.aliases.get("m").map(String::as_str),
        Some("gh pr merge")
    );
    assert_eq!(probe.shell_defs().unwrap().aliases, first.aliases);
    assert_eq!(bash_calls(), 1, "an unchanged rc file is not read again");
    let stamp = rc.borrow().as_ref().unwrap().stamp.clone();
    assert!(stamp.starts_with(|c: char| c.is_ascii_digit()), "{stamp}");
    assert_eq!(stamp.split(':').count(), 4);
    assert_eq!(stamp.split(':').filter(|s| *s == "-").count(), 3);

    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    std::fs::File::options()
        .write(true)
        .open(home.path().join(".bashrc"))
        .unwrap()
        .set_modified(later)
        .unwrap();
    probe.shell_defs().unwrap();
    assert_eq!(bash_calls(), 2, "a changed rc file is read again");

    let silent = FakeExec::new().on("bash -ic", Ran::ok("no marker at all\n"));
    let rc = RefCell::new(None);
    let probe = HostProbe::new(&env, &silent, None, &rc);
    assert_eq!(probe.shell_defs().unwrap(), Defs::empty());
}

#[test]
fn a_repository_form_git_answers_in_no_known_shape_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().to_string_lossy().into_owned();
    let exec = FakeExec::new().on("rev-parse", Ran::ok("false\n/only/one\n"));
    let e = crate::guard::host::repo_form(&exec, &path).unwrap_err();
    assert_eq!(
        e.0,
        format!(
            "git rev-parse in {path} answered \"false\\n/only/one\", not bare/git-dir/common-dir"
        )
    );
    let rc = RefCell::new(None);
    let env = Env::empty();
    let probe = HostProbe::new(&env, &exec, None, &rc);
    assert_eq!(probe.repo_form(&path), Err(e));
    assert_eq!(probe.repo_form("/no/such/dir"), Ok(RepoForm::None));
}

#[test]
fn the_probe_answers_the_environment_the_state_dir_and_the_physical_path_of_its_session() {
    let dir = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    std::fs::create_dir(root.join("real")).unwrap();
    std::os::unix::fs::symlink(root.join("real"), root.join("link")).unwrap();
    let file = root.join("note.txt");
    std::fs::write(&file, "hello").unwrap();
    let env = Env::empty()
        .with("OVERLORD_STATE_DIR", "/the/state")
        .with("OVERLORD_SESSION", "Ann");
    let exec = FakeExec::new().on(
        "rev-parse --show-toplevel",
        Ran::ok(format!("{}\n", root.display())),
    );
    let rc = RefCell::new(None);
    let probe = HostProbe::new(&env, &exec, None, &rc);
    assert_eq!(probe.env("OVERLORD_SESSION"), Ok(Some("Ann".to_owned())));
    assert_eq!(probe.env("OVERLORD_NOPE"), Ok(None));
    assert_eq!(probe.state_dir(), Ok("/the/state".to_owned()));
    assert_eq!(
        probe.physical_path(&root.join("link/x").to_string_lossy()),
        Ok(root.join("real/x").to_string_lossy().into_owned())
    );
    assert_eq!(
        probe.read_file(&file.to_string_lossy()),
        Ok(Some("hello".to_owned()))
    );
    assert_eq!(
        probe.repo_root(&root.to_string_lossy()),
        Ok(Some(root.to_string_lossy().into_owned()))
    );
}

#[test]
fn the_overlord_tool_of_a_role_is_named_by_the_verb_words() {
    let env = Env::empty();
    let exec = FakeExec::new();
    let rc = RefCell::new(None);
    let probe = HostProbe::new(&env, &exec, None, &rc);
    let worker = Standing::new(Some("worker"), false);
    let main = Standing::new(Some("lead"), true);
    assert_eq!(
        probe.overlord_tool(Some(&worker), &words(&["subject", "note"])),
        Some("subject_note".to_owned())
    );
    assert_eq!(
        probe.overlord_tool(Some(&main), &words(&["pin", "add"])),
        Some("pin_add".to_owned())
    );
    assert_eq!(
        probe.overlord_tool(Some(&worker), &words(&["pin", "add"])),
        None
    );
    assert_eq!(probe.overlord_tool(None, &words(&["whoami"])), None);
}
