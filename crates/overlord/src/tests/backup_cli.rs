//! `overlord backup run|list|status|restore` through the CLI and its verb server in this process, on a local target:
//! the answers each verb prints and the `backup: <why>` refusal each failure is.

use std::fs;
use std::path::{Path, PathBuf};

use overlord_testkit::World;
use serde_json::{Value, json};

use super::verb_support::{Cli, CliOut};

struct Setup {
    world: World,
    target: PathBuf,
    keys: PathBuf,
    recipient: String,
}

fn setup() -> Setup {
    let world = World::new();
    let root = world.root().to_path_buf();
    let target = root.join("nas");
    let agent = root.join("agent");
    fs::create_dir_all(&target).unwrap();
    fs::create_dir_all(agent.join("sessions")).unwrap();
    fs::write(agent.join("mcp-auth.json"), r#"{"gmail":"refresh"}"#).unwrap();
    #[expect(
        deprecated,
        reason = "the code under test opens X25519 identities only, so test keys are X25519"
    )]
    let identity = age::x25519::Identity::generate();
    let keys = root.join("keys.txt");
    fs::write(
        &keys,
        format!(
            "{}\n",
            age::secrecy::ExposeSecret::expose_secret(&identity.to_string())
        ),
    )
    .unwrap();
    let mut setup = Setup {
        world,
        target,
        keys,
        recipient: identity.to_public().to_string(),
    };
    setup.world.env = setup
        .world
        .env
        .clone()
        .with("OVERLORD_AGENT_DIR", agent.to_string_lossy());
    setup
}

impl Setup {
    fn backup(&self, at: &str, args: &[&str]) -> CliOut {
        Cli::new(&self.world)
            .args(["backup"])
            .args(args)
            .env("OVERLORD_NOW", at)
            .env("OVERLORD_BACKUP_TARGET", self.target.to_string_lossy())
            .env("OVERLORD_BACKUP_RECIPIENT", &self.recipient)
            .run()
    }
}

fn json_of(out: &CliOut) -> Value {
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    serde_json::from_str(&out.stdout).unwrap()
}

#[test]
fn a_backup_runs_lists_newest_first_reports_its_status_and_restores() {
    let s = setup();
    let first = json_of(&s.backup("1764000000", &["run"]));
    let second = json_of(&s.backup("1764003600", &["run"]));
    let (a, b) = (
        first["file"].as_str().unwrap(),
        second["file"].as_str().unwrap(),
    );
    assert_ne!(a, b);
    assert!(Path::new(b).is_file() && b.ends_with(".tar.gz.age"), "{b}");
    assert!(second["bytes"].as_u64().unwrap() > 0);

    fs::write(s.target.join("notes.txt"), "not an archive").unwrap();
    let listed = json_of(&s.backup("1764003600", &["list"]));
    let names: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n.as_str().unwrap())
        .collect();
    let base = |p: &str| {
        Path::new(p)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    };
    assert_eq!(names, [base(b), base(a)], "newest first, archives only");

    let status = json_of(&s.backup("1764003600", &["status"]));
    assert_eq!(status["last"]["file"], json!(b));
    assert_eq!(status["last_error"], Value::Null);

    let to = s.world.root().join("restored");
    let restored = json_of(&s.backup(
        "1764003600",
        &[
            "restore",
            "--from",
            b,
            "--to",
            &to.to_string_lossy(),
            "--identity",
            &s.keys.to_string_lossy(),
        ],
    ));
    assert_eq!(restored["to"], json!(to.to_string_lossy()));
    assert_eq!(restored["integrity"]["state/overlord.db"], "ok");
    assert_eq!(
        fs::read_to_string(to.join("agent/mcp-auth.json")).unwrap(),
        r#"{"gmail":"refresh"}"#
    );
}

#[test]
fn a_backup_that_cannot_land_or_unpack_is_a_backup_refusal() {
    let s = setup();
    // A target that is a file, not a directory: the archive has nowhere to land.
    let file = s.world.root().join("not-a-dir");
    fs::write(&file, "x").unwrap();
    let out = Cli::new(&s.world)
        .args(["backup", "run"])
        .env("OVERLORD_BACKUP_TARGET", file.to_string_lossy())
        .env("OVERLORD_BACKUP_RECIPIENT", &s.recipient)
        .run();
    assert_eq!(out.code, 1, "{}", out.stdout);
    let error = serde_json::from_str::<Value>(&out.stdout).unwrap()["error"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(error.starts_with("backup: "), "{error}");

    // A restore from a file that is no archive names the file.
    let bogus = s.world.root().join("bogus.tar.gz.age");
    fs::write(&bogus, "nothing").unwrap();
    let to = s.world.root().join("restored");
    let out = s.backup(
        "1764000000",
        &[
            "restore",
            "--from",
            &bogus.to_string_lossy(),
            "--to",
            &to.to_string_lossy(),
            "--identity",
            &s.keys.to_string_lossy(),
        ],
    );
    assert_eq!(out.code, 1, "{}", out.stdout);
    let error = serde_json::from_str::<Value>(&out.stdout).unwrap()["error"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(error.starts_with("backup: "), "{error}");
    assert!(!to.join("state").exists(), "nothing was unpacked");
}
