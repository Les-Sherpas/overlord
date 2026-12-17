//! The secrets store, from the TS store, settings and CLI secrets tests: sealing and framing (with TS's own sealed
//! fixture), the journal and the read stamp; `config get`'s Secrets section; `overlord secret` as a shell runs it
//! (a throwaway age key), `import` in-process with `sops` scripted on a `FakeExec`.

use crate::tests::verb_support::Cli;

use std::path::PathBuf;
use std::sync::Arc;

use crate::cli::registry;
use crate::cli::secret::{Names, RawIo, RawVerb, get_or_env};
use crate::config::row::{Applies, NAME, SCOPE, Setting};
use crate::config::settings;
use crate::secrets::age::{identities, open_with, recipient_of};
use crate::secrets::inventory::KeyStanding;
use crate::secrets::store::{EventKind, FRAME, hint_of, valid_name, valid_value};
use crate::secrets::{
    OVERLORD_SECRETS, PutKind, PutOutcome, Scope, SecretStore, command_value, read_secret,
    require_secret,
};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use overlord_core::exec::Ran;
use overlord_core::{Env, Error, FakeExec};
use overlord_db::{Db, testdb};
use overlord_testkit::World;
use serde_json::{Value, json};

const T0: f64 = 1_800_000_000.0;
const TRICKY: &str = "it's $HOME `id`\nsecond line — é ü 鍵";

/// A world with a throwaway key (`keys.txt`) it seals to and opens with, and a second key (`other.txt`).
struct Keys {
    world: World,
    other: PathBuf,
}

fn identity_file(path: &std::path::Path) -> String {
    #[expect(
        deprecated,
        reason = "the code under test opens X25519 identities only, so test keys are X25519"
    )]
    let identity = age::x25519::Identity::generate();
    std::fs::write(
        path,
        format!(
            "# test key\n{}\n",
            age::secrecy::ExposeSecret::expose_secret(&identity.to_string())
        ),
    )
    .unwrap();
    identity.to_public().to_string()
}

impl Keys {
    fn new() -> Keys {
        let mut world = World::new();
        let keys = world.root().join("keys.txt");
        let recipient = identity_file(&keys);
        let other = world.root().join("other.txt");
        identity_file(&other);
        world.env = world
            .env
            .clone()
            .with("SOPS_AGE_KEY_FILE", keys.to_string_lossy())
            .with("OVERLORD_BACKUP_RECIPIENT", recipient)
            .with(
                "OVERLORD_AGENT_DIR",
                world.root().join("agent").to_string_lossy(),
            );
        Keys { world, other }
    }

    fn env(&self) -> &Env {
        &self.world.env
    }

    fn other_env(&self) -> Env {
        self.env()
            .clone()
            .with("SOPS_AGE_KEY_FILE", self.other.to_string_lossy())
    }

    fn recipient(&self) -> String {
        self.env()
            .get("OVERLORD_BACKUP_RECIPIENT")
            .unwrap()
            .to_owned()
    }

    /// The state dir's own db, as a verb opens it.
    fn state_db(&self) -> Db {
        let path = overlord_db::path_in(&self.world.state_dir());
        Db::open(&path, self.env()).unwrap()
    }
}

// ── secrets-store.test.ts: sealing ──────────────────────────────────────────────────────────────────────────────────

#[test]
fn a_secret_ts_sealed_opens_in_rust_and_one_rust_seals_opens_with_the_same_identity() {
    let fixture: Value = serde_json::from_str(
        &std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/secrets/ts-age-encryption.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let text = |k: &str| fixture[k].as_str().unwrap().to_owned();
    let hex = text("sealed_hex");
    let sealed: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect();
    let world = World::new();
    let keys = world.root().join("fixture-keys.txt");
    std::fs::write(&keys, format!("{}\n", text("identity"))).unwrap();
    let env = world
        .env
        .clone()
        .with("SOPS_AGE_KEY_FILE", keys.to_string_lossy())
        .with("OVERLORD_BACKUP_RECIPIENT", text("recipient"));
    let db = testdb();
    db.conn()
        .execute(
            "INSERT INTO secrets (scope, name, sealed, hint, set_ts, rotated_ts) VALUES ('perso', 'FOO', ?, NULL, 1, 1)",
            [&sealed],
        )
        .unwrap();
    let store = SecretStore::new(&db, &env);
    let row = store.stored_one(Scope::Perso, "FOO").unwrap().unwrap();
    assert_eq!(store.open(&row).unwrap(), text("value"));
    // Rust's own seal: one binary age file to the same recipient, the framing inside it.
    let mine = store.seal(Scope::Perso, "FOO", "bar").unwrap();
    assert!(mine.starts_with(b"age-encryption.org/v1\n-> X25519 "));
    let plain = open_with(&identities(&env, None).unwrap(), &mine).unwrap();
    assert_eq!(plain, format!("{FRAME}\nperso\nFOO\nbar").as_bytes());
}

#[test]
fn it_opens_what_it_sealed_quotes_backticks_newlines_and_non_ascii_alike() {
    let keys = Keys::new();
    let db = testdb();
    let store = SecretStore::new(&db, keys.env());
    store
        .put(Scope::Perso, "FOO", TRICKY, T0, PutKind::Set, false)
        .unwrap();
    let row = store.stored_one(Scope::Perso, "FOO").unwrap().unwrap();
    assert_eq!(store.open(&row).unwrap(), TRICKY);
}

#[test]
fn a_sealed_value_is_one_binary_age_file_that_does_not_carry_the_value() {
    let keys = Keys::new();
    let db = testdb();
    let value = "x7Kq9mN2pL4vR8tW1zY6";
    let sealed = SecretStore::new(&db, keys.env())
        .seal(Scope::Perso, "FOO", value)
        .unwrap();
    assert_eq!(&sealed[..21], b"age-encryption.org/v1");
    assert!(!sealed.windows(value.len()).any(|w| w == value.as_bytes()));
}

#[test]
fn a_blob_under_another_name_or_scope_or_another_key_does_not_open() {
    let keys = Keys::new();
    let db = testdb();
    let store = SecretStore::new(&db, keys.env());
    store
        .put(Scope::Perso, "FOO", "value", T0, PutKind::Set, false)
        .unwrap();
    let row = store.stored_one(Scope::Perso, "FOO").unwrap().unwrap();
    for (scope, name) in [(Scope::Perso, "BAR"), (Scope::Work, "FOO")] {
        let moved = crate::secrets::StoredRow {
            scope,
            name: name.to_owned(),
            ..row.clone()
        };
        assert_eq!(
            store.open(&moved).unwrap_err().0,
            "sealed for another secret"
        );
    }
    let other = keys.other_env();
    assert!(
        SecretStore::new(&db, &other)
            .open(&row)
            .unwrap_err()
            .0
            .starts_with("not sealed to this key")
    );
    let absent = keys
        .env()
        .clone()
        .with("SOPS_AGE_KEY_FILE", "/nonexistent/keys.txt");
    assert!(
        SecretStore::new(&db, &absent)
            .open(&row)
            .unwrap_err()
            .0
            .contains("is missing")
    );
}

// ── secrets-store.test.ts: rules ────────────────────────────────────────────────────────────────────────────────────

#[test]
fn hints_the_last_4_characters_of_a_value_of_20_or_more_counted_in_characters() {
    assert_eq!(hint_of(&"a".repeat(19)), None);
    assert_eq!(
        hint_of(&format!("{}wxyz", "a".repeat(16))).as_deref(),
        Some("wxyz")
    );
    assert_eq!(
        hint_of(&format!("{}鍵鍵鍵鍵", "é".repeat(16))).as_deref(),
        Some("鍵鍵鍵鍵")
    );
}

#[test]
fn takes_names_as_a_var_does_and_never_echoes_a_refused_one() {
    assert_eq!(valid_name("A_1").unwrap(), "A_1");
    let long = format!("A{}", "B".repeat(64));
    for bad in ["foo", "1A", "A-B", long.as_str(), ""] {
        assert!(
            valid_name(bad)
                .unwrap_err()
                .message()
                .contains("A-Z, 0-9 and _"),
            "{bad}"
        );
    }
    assert!(
        !valid_name("sk-live-not-a-name")
            .unwrap_err()
            .message()
            .contains("sk-live")
    );
}

#[test]
fn takes_1_byte_to_64_kib() {
    assert!(valid_value("").unwrap_err().message().contains("empty"));
    assert_eq!(
        valid_value(&"x".repeat(64 * 1024)).unwrap().len(),
        64 * 1024
    );
    assert!(
        valid_value(&"x".repeat(64 * 1024 + 1))
            .unwrap_err()
            .message()
            .contains("65537 bytes")
    );
}

// ── secrets-store.test.ts: put, remove, reads ───────────────────────────────────────────────────────────────────────

fn kinds(store: &SecretStore<'_>) -> Vec<(EventKind, i64, Option<String>)> {
    store
        .events(None, None)
        .unwrap()
        .into_iter()
        .map(|e| (e.kind, e.ts, e.hint))
        .collect()
}

#[test]
fn adds_then_records_nothing_for_the_same_value_then_rotates_on_a_set() {
    let keys = Keys::new();
    let db = testdb();
    let store = SecretStore::new(&db, keys.env());
    let first = "first-value-long-enough-AAAA";
    assert_eq!(
        store
            .put(Scope::Perso, "FOO", first, T0 + 0.7, PutKind::Set, false)
            .unwrap(),
        PutOutcome::Added
    );
    assert_eq!(
        store
            .put(Scope::Perso, "FOO", first, T0 + 10.0, PutKind::Set, false)
            .unwrap(),
        PutOutcome::Unchanged
    );
    assert_eq!(store.events(None, None).unwrap().len(), 1);
    assert_eq!(
        store
            .put(
                Scope::Perso,
                "FOO",
                "second-value-long-enough-BBBB",
                T0 + 20.0,
                PutKind::Set,
                false
            )
            .unwrap(),
        PutOutcome::Rotated
    );
    let row = store.stored_one(Scope::Perso, "FOO").unwrap().unwrap();
    assert_eq!(
        (row.set_ts, row.rotated_ts, row.hint.as_deref()),
        (1_800_000_000, 1_800_000_020, Some("BBBB"))
    );
    assert_eq!(
        kinds(&store),
        [
            (EventKind::Rotate, 1_800_000_020, Some("BBBB".to_owned())),
            (EventKind::Set, 1_800_000_000, Some("AAAA".to_owned())),
        ]
    );
}

#[test]
fn an_import_keeps_a_differing_or_unreadable_value_unless_told_to_overwrite() {
    let keys = Keys::new();
    let db = testdb();
    let store = SecretStore::new(&db, keys.env());
    store
        .put(Scope::Perso, "FOO", "old", T0, PutKind::Import, false)
        .unwrap();
    assert_eq!(
        store
            .put(Scope::Perso, "FOO", "new", T0 + 1.0, PutKind::Import, false)
            .unwrap(),
        PutOutcome::Differs
    );
    let row = store.stored_one(Scope::Perso, "FOO").unwrap().unwrap();
    assert_eq!(store.open(&row).unwrap(), "old");
    let other = keys.other_env();
    let blind = SecretStore::new(&db, &other);
    assert_eq!(
        blind
            .put(Scope::Perso, "FOO", "new", T0 + 2.0, PutKind::Import, false)
            .unwrap(),
        PutOutcome::Unreadable
    );
    assert_eq!(
        blind
            .put(Scope::Perso, "FOO", "new", T0 + 3.0, PutKind::Import, true)
            .unwrap(),
        PutOutcome::Rotated
    );
    let kinds: Vec<EventKind> = store
        .events(None, None)
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect();
    assert_eq!(kinds, [EventKind::Rotate, EventKind::Import]);
}

#[test]
fn keeps_one_value_per_scope_under_one_name_and_journals_who_acted() {
    let keys = Keys::new();
    let db = testdb();
    let store = SecretStore::new(&db, keys.env());
    store
        .put(
            Scope::Perso,
            "ARGOCD_API_TOKEN",
            "perso-token",
            T0,
            PutKind::Set,
            false,
        )
        .unwrap();
    store
        .put(
            Scope::Work,
            "ARGOCD_API_TOKEN",
            "work-token",
            T0,
            PutKind::Set,
            false,
        )
        .unwrap();
    for (scope, value) in [(Scope::Perso, "perso-token"), (Scope::Work, "work-token")] {
        let row = store
            .stored_one(scope, "ARGOCD_API_TOKEN")
            .unwrap()
            .unwrap();
        assert_eq!(store.open(&row).unwrap(), value);
    }
    let session = keys.env().clone().with("OVERLORD_SESSION", "BeigeWolf");
    SecretStore::new(&db, &session)
        .put(
            Scope::Perso,
            "ARGOCD_API_TOKEN",
            "two",
            T0 + 1.0,
            PutKind::Set,
            false,
        )
        .unwrap();
    let by: Vec<String> = store
        .events(Some(Scope::Perso), None)
        .unwrap()
        .into_iter()
        .map(|e| e.by)
        .collect();
    assert_eq!(by, ["BeigeWolf", "user"]);
}

#[test]
fn leaves_no_value_in_the_db_or_its_wal_while_the_handle_is_open() {
    let keys = Keys::new();
    let db = keys.state_db();
    let value = format!("wal-{}", std::process::id());
    SecretStore::new(&db, keys.env())
        .put(Scope::Perso, "WAL", &value, T0, PutKind::Set, false)
        .unwrap();
    let path = db.path().to_path_buf();
    let wal = PathBuf::from(format!("{}-wal", path.display()));
    assert!(wal.exists());
    for file in [path, wal] {
        let bytes = std::fs::read(&file).unwrap();
        assert!(
            !bytes.windows(value.len()).any(|w| w == value.as_bytes()),
            "{}",
            file.display()
        );
    }
}

#[test]
fn remove_deletes_the_row_and_keeps_its_events_and_a_read_is_stamped_at_most_once_a_minute() {
    let keys = Keys::new();
    let db = testdb();
    let store = SecretStore::new(&db, keys.env());
    store
        .put(Scope::Perso, "FOO", "value", T0, PutKind::Set, false)
        .unwrap();
    assert!(store.remove(Scope::Perso, "FOO", T0 + 5.0).unwrap());
    assert!(!store.remove(Scope::Perso, "FOO", T0 + 6.0).unwrap());
    assert!(store.stored_one(Scope::Perso, "FOO").unwrap().is_none());
    let journal: Vec<(EventKind, Option<String>)> = store
        .events(Some(Scope::Perso), Some("FOO"))
        .unwrap()
        .into_iter()
        .map(|e| (e.kind, e.hint))
        .collect();
    assert_eq!(journal, [(EventKind::Delete, None), (EventKind::Set, None)]);

    let db = testdb();
    let store = SecretStore::new(&db, keys.env());
    store
        .put(Scope::Perso, "FOO", "value", T0, PutKind::Set, false)
        .unwrap();
    let stamp = || {
        store
            .stored_one(Scope::Perso, "FOO")
            .unwrap()
            .unwrap()
            .last_read_ts
    };
    store.mark_read(Scope::Perso, "FOO", T0 + 100.0);
    store.mark_read(Scope::Perso, "FOO", T0 + 130.0);
    assert_eq!(stamp(), Some(1_800_000_100));
    store.mark_read(Scope::Perso, "FOO", T0 + 161.0);
    assert_eq!(stamp(), Some(1_800_000_161));
}

#[test]
fn read_secret_reads_a_registry_secret_and_tells_never_set_from_cannot_be_opened() {
    let keys = Keys::new();
    let r = &OVERLORD_SECRETS.ntfy_token;
    assert_eq!(read_secret(keys.env(), r, T0).unwrap(), None);
    assert_eq!(
        require_secret(keys.env(), r, T0).unwrap_err(),
        Error::Skipped("perso/NTFY_TOKEN not set".to_owned())
    );
    {
        let db = keys.state_db();
        SecretStore::new(&db, keys.env())
            .put(
                Scope::Perso,
                "NTFY_TOKEN",
                "tk_value",
                T0,
                PutKind::Set,
                false,
            )
            .unwrap();
    }
    assert_eq!(
        read_secret(keys.env(), r, T0).unwrap().as_deref(),
        Some("tk_value")
    );
    let db = keys.state_db();
    assert!(
        SecretStore::new(&db, keys.env())
            .stored_one(Scope::Perso, "NTFY_TOKEN")
            .unwrap()
            .unwrap()
            .last_read_ts
            .is_some()
    );
    let e = read_secret(&keys.other_env(), r, T0).unwrap_err();
    assert!(
        matches!(&e, Error::Skipped(m) if m.starts_with("perso/NTFY_TOKEN cannot be opened")),
        "{e:?}"
    );
}

#[test]
fn the_otlp_headers_secret_reaches_the_telemetry_config() {
    let keys = Keys::new();
    {
        let db = keys.state_db();
        SecretStore::new(&db, keys.env())
            .put(
                Scope::Perso,
                "OTEL_EXPORTER_OTLP_HEADERS",
                "api-key=a%3Db",
                T0,
                PutKind::Set,
                false,
            )
            .unwrap();
    }
    crate::config::DaemonFile::of(keys.env())
        .write("OVERLORD_OTEL_ENABLED", "on")
        .unwrap();
    let config = crate::telemetry::config::telemetry_config(keys.env(), T0)
        .unwrap()
        .unwrap();
    assert_eq!(
        config.headers.get("api-key").map(String::as_str),
        Some("a=b")
    );
}

#[test]
fn a_bang_value_resolves_through_its_command_and_a_failing_one_is_skipped_naming_it() {
    let exec = FakeExec::new()
        .on("echo tok", Ran::ok(" tok \n"))
        .otherwise(Ran::code(1).with_err("nope"));
    let timeout = crate::secrets::COMMAND_TIMEOUT;
    let exe = "/bin/overlord";
    assert_eq!(
        command_value(&exec, "plain", "x", exe, timeout).unwrap(),
        "plain"
    );
    assert_eq!(
        command_value(&exec, "!echo tok", "x", exe, timeout).unwrap(),
        "tok"
    );
    assert_eq!(
        command_value(&exec, "!false", "the header", exe, timeout).unwrap_err(),
        Error::Skipped("the header command failed: nope".to_owned())
    );
    assert_eq!(exec.calls()[0].argv, ["/bin/sh", "-c", "echo tok"]);
}

// ── secrets-settings.test.ts ────────────────────────────────────────────────────────────────────────────────────────

const KEY: &str = "/test/workspace";
const WHATSAPP: &str = "whatsapp-token-value-0123456789abcd";
const ANTHROPIC: &str = "anthropic-api-key-value-99887766";

fn settings_world() -> (Keys, Db) {
    let keys = Keys::new();
    std::fs::create_dir_all(keys.world.root().join("agent")).unwrap();
    let db = testdb();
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
    let store = SecretStore::new(&db, keys.env());
    store
        .put(
            Scope::Perso,
            "WHATSAPP_MCP_TOKEN",
            WHATSAPP,
            T0,
            PutKind::Set,
            false,
        )
        .unwrap();
    store
        .put(
            Scope::Perso,
            "ANTHROPIC_API_KEY",
            ANTHROPIC,
            T0 + 60.0,
            PutKind::Set,
            false,
        )
        .unwrap();
    (keys, db)
}

fn refs(keys: &Keys, rows: &Value) {
    std::fs::write(
        keys.world.root().join("agent/mcp-secret-refs.json"),
        rows.to_string(),
    )
    .unwrap();
}

fn secret_rows(env: &Env, db: &Db) -> Vec<Setting> {
    settings(db, env, KEY)
        .unwrap()
        .into_iter()
        .filter(|r| {
            r.section == crate::config::Section::Security
                && (r.id.starts_with("secret.")
                    || r.id.starts_with("secrets.")
                    || r.id == crate::api::auth::google::CLIENT_ID_ROW)
        })
        .collect()
}

fn secret_row(env: &Env, db: &Db, id: &str) -> Setting {
    secret_rows(env, db)
        .into_iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("no {id}"))
}

#[test]
fn the_key_row_is_always_there_with_the_add_argv_and_says_ok_missing_empty_or_mismatch() {
    let (keys, db) = settings_world();
    let key = secret_row(keys.env(), &db, "secret.key").key.unwrap();
    assert_eq!(key.add, ["secret", "set", "--scope", SCOPE, NAME]);
    assert_eq!(key.path, keys.env().get("SOPS_AGE_KEY_FILE").unwrap());
    assert_eq!(
        (key.recipient, key.state),
        (keys.recipient(), KeyStanding::Ok)
    );
    let state = |env: Env| secret_row(&env, &db, "secret.key").key.unwrap().state;
    assert_eq!(
        state(
            keys.env()
                .clone()
                .with("SOPS_AGE_KEY_FILE", "/nonexistent/absent.txt")
        ),
        KeyStanding::Missing
    );
    for (file, text) in [
        ("empty.txt", "# no identity here\n"),
        ("bogus.txt", "AGE-SECRET-KEY-1NOTAKEY\n"),
    ] {
        let path = keys.world.root().join(file);
        std::fs::write(&path, text).unwrap();
        let env = keys
            .env()
            .clone()
            .with("SOPS_AGE_KEY_FILE", path.to_string_lossy());
        assert_eq!(state(env.clone()), KeyStanding::Empty, "{file}");
        let row = secret_row(&env.without("OVERLORD_BACKUP_RECIPIENT"), &db, "secret.key");
        assert!(
            row.note.contains("`age-keygen >>`") && !row.note.contains("age-keygen -o"),
            "{file}: {}",
            row.note
        );
    }
    assert_eq!(state(keys.other_env()), KeyStanding::Mismatch);
}

#[test]
fn secrets_sealed_to_another_key_read_mismatch_though_the_key_file_names_the_recipient() {
    let (keys, db) = settings_world();
    let theirs = recipient_of(
        identities(&keys.other_env(), None)
            .unwrap()
            .first()
            .unwrap(),
    )
    .unwrap();
    SecretStore::new(
        &db,
        &keys.env().clone().with("OVERLORD_BACKUP_RECIPIENT", theirs),
    )
    .put(
        Scope::Perso,
        "FOO",
        "value",
        T0 + 120.0,
        PutKind::Set,
        false,
    )
    .unwrap();
    // Recipient unset: the key file names it, so only the stored value tells the file is not the key it was sealed to.
    let unset = keys.env().clone().without("OVERLORD_BACKUP_RECIPIENT");
    let state = |env: &Env| secret_row(env, &db, "secret.key").key.unwrap();
    let key = state(&unset);
    assert_eq!(
        (key.recipient, key.state),
        (keys.recipient(), KeyStanding::Mismatch)
    );
    // The newest value is the one checked: one sealed to the file's own key reads ok.
    SecretStore::new(&db, &unset)
        .put(
            Scope::Perso,
            "BAR",
            "value",
            T0 + 180.0,
            PutKind::Set,
            false,
        )
        .unwrap();
    assert_eq!(state(&unset).state, KeyStanding::Ok);
}

#[test]
fn a_stored_secrets_row_says_who_reads_it_through_which_path_and_when_a_change_lands() {
    let (keys, db) = settings_world();
    refs(
        &keys,
        &json!([
            {"name": "WHATSAPP_MCP_TOKEN", "scope": "perso", "server": "whatsapp", "via": "header"},
            {"name": "*", "scope": "perso", "server": "argocd-perso", "via": "env"},
            {"name": "FLOCK_API_KEY", "scope": "work", "server": "flock", "via": "header"},
        ]),
    );
    let row = secret_row(keys.env(), &db, "secret.perso.WHATSAPP_MCP_TOKEN");
    assert_eq!(row.applies, Applies::Live);
    assert_eq!(
        row.history.unwrap(),
        [
            "secret",
            "history",
            "--scope",
            "perso",
            "WHATSAPP_MCP_TOKEN",
            "--json"
        ]
    );
    assert_eq!(row.label, "WHATSAPP_MCP_TOKEN");
    assert_eq!(
        row.remove.unwrap(),
        ["secret", "rm", "--scope", "perso", "WHATSAPP_MCP_TOKEN"]
    );
    assert!(row.secret);
    assert_eq!(
        row.stdin_set.unwrap(),
        ["secret", "set", "--scope", "perso", "WHATSAPP_MCP_TOKEN"]
    );
    assert_eq!(row.value, None);
    assert_eq!(
        serde_json::to_value(row.sealed.unwrap()).unwrap(),
        json!({
            "hint": "abcd",
            "lastReadTs": null,
            "refs": true,
            "rotatedBy": "user",
            "rotatedTs": 1_800_000_000,
            "scope": "perso",
            "scopeWide": ["argocd-perso"],
            "setTs": 1_800_000_000,
            "stored": true,
            "usedBy": [{
                "active": true,
                "applies": "live",
                "consumer": "whatsapp",
                "note": "next connect; a running session keeps the old value until it reconnects",
                "via": "header",
            }],
        })
    );
}

#[test]
fn a_referenced_name_never_set_is_listed_as_not_stored_from_the_refs_file_and_the_registry() {
    let (keys, db) = settings_world();
    refs(
        &keys,
        &json!([{"name": "FLOCK_API_KEY", "scope": "work", "server": "flock", "via": "header"}]),
    );
    let flock = secret_row(keys.env(), &db, "secret.work.FLOCK_API_KEY");
    let sealed = flock.sealed.clone().unwrap();
    assert_eq!(
        (sealed.hint, sealed.stored, sealed.set_ts),
        (None, false, None)
    );
    assert!(flock.remove.is_none());
    assert_eq!(
        flock.stdin_set.unwrap(),
        ["secret", "set", "--scope", "work", "FLOCK_API_KEY"]
    );
    let slack = secret_row(keys.env(), &db, "secret.perso.SCOUT_SLACK_USER_TOKEN")
        .sealed
        .unwrap();
    assert!(!slack.stored);
    let used: Vec<(&str, &str, bool)> = slack
        .used_by
        .iter()
        .map(|u| (u.consumer.as_str(), u.via.name(), u.active))
        .collect();
    assert_eq!(
        used,
        [
            ("scout", "overlord", false),
            ("todo replies", "overlord", false)
        ]
    );
    let anthropic = secret_row(keys.env(), &db, "secret.perso.ANTHROPIC_API_KEY")
        .sealed
        .unwrap();
    assert!(anthropic.used_by.iter().all(|u| u.active));
}

#[test]
fn the_scout_and_ntfy_secrets_are_never_needed_here_since_vigie_reads_them() {
    let (keys, db) = settings_world();
    let used = |name: &str| {
        secret_row(keys.env(), &db, name)
            .sealed
            .unwrap()
            .used_by
            .iter()
            .map(|u| u.active)
            .collect::<Vec<_>>()
    };
    assert_eq!(used("secret.perso.SCOUT_SLACK_USER_TOKEN"), [false, false]);
    assert_eq!(used("secret.perso.NTFY_TOKEN"), [false]);
    let scout = keys.world.root().join("scout.json");
    std::fs::write(&scout, r#"{"ntfy":{"url":"https://ntfy.example"}}"#).unwrap();
    assert_eq!(used("secret.perso.NTFY_TOKEN"), [false]);
}

#[test]
fn a_row_restarts_when_one_consumer_reads_a_change_only_on_its_next_generation() {
    let (keys, db) = settings_world();
    refs(
        &keys,
        &json!([{"name": "WHATSAPP_MCP_TOKEN", "scope": "perso", "server": "slack", "via": "oauth"}]),
    );
    assert_eq!(
        secret_row(keys.env(), &db, "secret.perso.WHATSAPP_MCP_TOKEN").applies,
        Applies::Restart
    );
    assert_eq!(
        secret_row(keys.env(), &db, "secret.perso.NTFY_TOKEN").applies,
        Applies::Live
    );
}

#[test]
fn every_row_says_refs_false_when_there_is_no_refs_file() {
    let (keys, db) = settings_world();
    let rows: Vec<Setting> = secret_rows(keys.env(), &db)
        .into_iter()
        .filter(|r| r.id.starts_with("secret.") && r.id != "secret.key")
        .collect();
    assert_ne!(rows.len(), 0);
    assert!(rows.iter().all(|r| !r.sealed.as_ref().unwrap().refs));
    assert_eq!(
        secret_row(keys.env(), &db, "secret.perso.WHATSAPP_MCP_TOKEN").note,
        "Which MCP servers read it is unknown."
    );
}

#[test]
fn the_secret_rows_sit_after_backup_and_carry_no_value_anywhere() {
    let (keys, db) = settings_world();
    refs(
        &keys,
        &json!([{"name": "WHATSAPP_MCP_TOKEN", "scope": "perso", "server": "whatsapp", "via": "header"}]),
    );
    let all = settings(&db, keys.env(), KEY).unwrap();
    let sealed: Vec<&Setting> = all.iter().filter(|r| r.id.starts_with("secret.")).collect();
    assert!(sealed.len() > 1);
    assert!(
        sealed
            .iter()
            .all(|r| r.section == crate::config::Section::Security)
    );
    let text = serde_json::to_string(&all).unwrap();
    assert!(!text.contains(WHATSAPP) && !text.contains(ANTHROPIC));
}

// ── secrets-cli.test.ts ─────────────────────────────────────────────────────────────────────────────────────────────

struct Ran2 {
    code: i32,
    out: String,
    err: String,
}

/// `overlord <args>` as a shell runs it, `stdin` piped in.
fn overlord(env: &Env, args: &[&str], stdin: &str) -> Ran2 {
    let ran = Cli::over(env).args(args).stdin(stdin).approved().run();
    Ran2 {
        code: ran.code,
        out: ran.stdout,
        err: ran.stderr,
    }
}

fn set(env: &Env, scope: &str, name: &str, value: &str) -> Ran2 {
    overlord(
        env,
        &["secret", "set", "--scope", scope, name],
        &format!("{value}\n"),
    )
}

fn get(env: &Env, scope: &str, name: &str) -> Ran2 {
    overlord(env, &["secret", "get", "--scope", scope, name], "")
}

fn parsed(ran: &Ran2) -> Value {
    serde_json::from_str(&ran.out).unwrap_or_else(|e| panic!("{e}: {} / {}", ran.out, ran.err))
}

#[test]
fn set_and_get_through_the_client() {
    let keys = Keys::new();
    let env = keys.env();
    let long = format!("Zq{}9x", "0123456789abcdef".repeat(2));
    // Sent by the user's token, the first call waits for the user's approval: nothing is stored, and the card
    // carries the words typed, never the value read on stdin.
    let waiting = Cli::over(env)
        .args(["secret", "set", "--scope", "perso", "FOO"])
        .stdin(format!("{long}\n"))
        .run();
    assert_eq!(waiting.code, 2, "{}{}", waiting.stdout, waiting.stderr);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    let cards = crate::approvals::list(&keys.state_db(), now).unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].verb, "secret set");
    assert!(!serde_json::to_string(&cards[0]).unwrap().contains(&long));
    assert_eq!(get(env, "perso", "FOO").code, 1);
    let stored = set(env, "perso", "FOO", &long);
    assert_eq!(stored.code, 0, "{}", stored.err);
    assert_eq!(
        parsed(&stored),
        json!({"hint": &long[long.len() - 4..], "name": "FOO", "result": "set", "scope": "perso"})
    );
    let db_file = overlord_db::path_in(&keys.world.state_dir());
    assert!(
        !std::fs::read(&db_file)
            .unwrap()
            .windows(long.len())
            .any(|w| w == long.as_bytes())
    );
    // The value, to a pipe, no trailing newline; an absent name exits 1 with stdout empty.
    let got = get(env, "perso", "FOO");
    assert_eq!(
        (got.code, got.err.as_str(), got.out.as_str()),
        (0, "", long.as_str())
    );
    let absent = get(env, "perso", "ABSENT");
    assert_eq!((absent.code, absent.out.as_str()), (1, ""));
    assert!(absent.err.contains("perso/ABSENT"));
    // set, then rotated, then unchanged, which records nothing.
    assert_eq!(parsed(&set(env, "perso", "ROT", "first"))["result"], "set");
    assert_eq!(
        parsed(&set(env, "perso", "ROT", TRICKY))["result"],
        "rotated"
    );
    let history = || {
        parsed(&overlord(env, &["secret", "history", "--json"], ""))
            .as_array()
            .unwrap()
            .len()
    };
    let before = history();
    assert_eq!(
        parsed(&set(env, "perso", "ROT", TRICKY))["result"],
        "unchanged"
    );
    assert_eq!(history(), before);
    assert_eq!(get(env, "perso", "ROT").out, TRICKY);
    // One value per scope under one name.
    set(env, "perso", "ARGOCD_API_TOKEN", "argo-perso");
    set(env, "work", "ARGOCD_API_TOKEN", "argo-work");
    assert_eq!(get(env, "perso", "ARGOCD_API_TOKEN").out, "argo-perso");
    assert_eq!(get(env, "work", "ARGOCD_API_TOKEN").out, "argo-work");
    // A sealed blob copied onto another name's row does not open: exit 2.
    set(env, "perso", "COPY", "copy-target-value");
    {
        let db = keys.state_db();
        db.conn()
            .execute(
                "UPDATE secrets SET sealed=(SELECT sealed FROM secrets WHERE scope='perso' AND name='FOO') WHERE scope='perso' AND name='COPY'",
                [],
            )
            .unwrap();
    }
    let copied = get(env, "perso", "COPY");
    assert_eq!((copied.code, copied.out.as_str()), (2, ""));
    assert!(copied.err.contains("perso/COPY cannot be opened"));
    let other = get(&keys.other_env(), "perso", "FOO");
    assert_eq!((other.code, other.out.as_str()), (2, ""));
}

#[test]
fn every_verb_refuses_value_in_argv_never_repeating_it_and_sets_help_names_stdin() {
    let keys = Keys::new();
    let env = keys.env();
    let leak = "argv-leak-4d2c";
    let verbs: [&[&str]; 7] = [
        &["list"],
        &["set", "--scope", "perso", "FOO"],
        &["get", "--scope", "perso", "FOO"],
        &["env", "--scope", "perso", "--all"],
        &["rm", "--scope", "perso", "FOO"],
        &["import", "--scope", "perso", "file.yaml"],
        &["history"],
    ];
    for args in verbs {
        let argv: Vec<&str> = ["secret"]
            .iter()
            .chain(args)
            .chain(&["--value", leak])
            .copied()
            .collect();
        let ran = overlord(env, &argv, "");
        assert_eq!((args[0], ran.code), (args[0], 2));
        assert!(!format!("{}{}", ran.err, ran.out).contains(leak));
    }
    let misplaced = overlord(
        env,
        &["secret", "set", "--scope", "perso", "sk-live-pasted"],
        "x",
    );
    assert_eq!(misplaced.code, 1);
    assert!(!format!("{}{}", misplaced.err, misplaced.out).contains("sk-live-pasted"));
    let as_verb = overlord(env, &["secret", "sk-live-as-verb"], "");
    assert_eq!(as_verb.code, 2);
    assert!(!format!("{}{}", as_verb.err, as_verb.out).contains("sk-live-as-verb"));
    assert!(
        overlord(env, &["secret", "set", "-h"], "")
            .out
            .contains("stdin")
    );
}

#[test]
fn get_and_env_refuse_a_terminal_stdout_and_write_nothing_to_it() {
    let keys = Keys::new();
    for verb in [RawVerb::Get("FOO".to_owned()), RawVerb::Env(Names::All)] {
        let mut io = RawIo {
            stdout_is_tty: true,
            ..RawIo::default()
        };
        let code = get_or_env(
            &verb,
            || panic!("no db is opened"),
            keys.env(),
            Scope::Perso,
            T0,
            &mut io,
        )
        .unwrap();
        assert_eq!((code, io.out.as_str()), (2, ""));
        assert!(io.err.contains("terminal"));
    }
}

/// `get_or_env` on a db opened as a verb opens it, with stdout a pipe: exit code and what it wrote.
fn raw_of(keys: &Keys, verb: &RawVerb, now: f64) -> (i32, RawIo) {
    let mut io = RawIo::default();
    let code = get_or_env(
        verb,
        || Ok(keys.state_db()),
        keys.env(),
        Scope::Perso,
        now,
        &mut io,
    )
    .unwrap();
    (code, io)
}

fn read_stamp(keys: &Keys, name: &str) -> Option<i64> {
    let db = keys.state_db();
    SecretStore::new(&db, keys.env())
        .stored_one(Scope::Perso, name)
        .unwrap()
        .unwrap()
        .last_read_ts
}

#[test]
fn naming_a_secret_stamps_its_read_and_exporting_the_whole_scope_does_not() {
    let keys = Keys::new();
    {
        let db = keys.state_db();
        let store = SecretStore::new(&db, keys.env());
        for name in ["FOO", "BAR"] {
            store
                .put(Scope::Perso, name, "value", T0, PutKind::Set, false)
                .unwrap();
        }
    }
    let (code, io) = raw_of(&keys, &RawVerb::Env(Names::All), T0 + 10.0);
    assert_eq!(
        (code, io.out.as_str()),
        (0, "export BAR='value'\nexport FOO='value'\n")
    );
    assert_eq!(
        (read_stamp(&keys, "FOO"), read_stamp(&keys, "BAR")),
        (None, None)
    );
    let (code, io) = raw_of(&keys, &RawVerb::Get("FOO".to_owned()), T0 + 20.0);
    assert_eq!((code, io.out.as_str()), (0, "value"));
    assert_eq!(
        (read_stamp(&keys, "FOO"), read_stamp(&keys, "BAR")),
        (Some(1_800_000_020), None)
    );
    let listed = RawVerb::Env(Names::Listed(vec!["BAR".to_owned()]));
    assert_eq!(raw_of(&keys, &listed, T0 + 40.0).0, 0);
    assert_eq!(read_stamp(&keys, "BAR"), Some(1_800_000_040));
}

#[test]
fn a_name_that_cannot_be_one_is_refused_before_any_db_is_opened() {
    let keys = Keys::new();
    let listed = vec!["FOO".to_owned(), "bad name".to_owned()];
    for (verb, prefix) in [
        (RawVerb::Get("bad name".to_owned()), "overlord secret get: "),
        (RawVerb::Env(Names::Listed(listed)), "overlord secret env: "),
    ] {
        let mut io = RawIo::default();
        let code = get_or_env(
            &verb,
            || panic!("no db is opened"),
            keys.env(),
            Scope::Perso,
            T0,
            &mut io,
        )
        .unwrap();
        assert_eq!((code, io.out.as_str()), (1, ""));
        assert!(io.err.starts_with(prefix), "{}", io.err);
    }
}

#[test]
fn a_name_listed_twice_is_exported_once() {
    let keys = Keys::new();
    {
        let db = keys.state_db();
        SecretStore::new(&db, keys.env())
            .put(Scope::Perso, "FOO", "value", T0, PutKind::Set, false)
            .unwrap();
    }
    let twice = RawVerb::Env(Names::Listed(vec!["FOO".to_owned(), "FOO".to_owned()]));
    let (code, io) = raw_of(&keys, &twice, T0);
    assert_eq!((code, io.out.as_str()), (0, "export FOO='value'\n"));
}

#[test]
fn history_lists_set_and_delete_with_by_and_hint_and_rm_keeps_the_events() {
    let keys = Keys::new();
    let env = keys.env();
    // Secrets are the user's verbs: through overlordd, only the user's shell runs them.
    set(env, "perso", "GONE", "a-value-long-enough-to-hint-GONE");
    let rm = overlord(env, &["secret", "rm", "--scope", "perso", "GONE"], "");
    assert_eq!(
        parsed(&rm),
        json!({"name": "GONE", "result": "deleted", "scope": "perso"})
    );
    assert_eq!(get(env, "perso", "GONE").code, 1);
    assert_eq!(
        overlord(env, &["secret", "rm", "--scope", "perso", "GONE"], "").code,
        1
    );
    let gone = parsed(&overlord(
        env,
        &["secret", "history", "--scope", "perso", "GONE", "--json"],
        "",
    ));
    let rows: Vec<(String, String, Value)> = gone
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["kind"].as_str().unwrap().to_owned(),
                e["by"].as_str().unwrap().to_owned(),
                e["hint"].clone(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("delete".to_owned(), "user".to_owned(), Value::Null),
            ("set".to_owned(), "user".to_owned(), json!("GONE")),
        ]
    );
    let text = overlord(env, &["secret", "history"], "").out;
    assert!(text.contains("  perso/GONE  delete  user  -"), "{text}");
    assert!(text.contains("  perso/GONE  set  user  ••••GONE"), "{text}");
}

/// `overlord secret import …` in this process, `sops` answered by `exec`.
fn import(keys: &Keys, env: &Env, exec: &Arc<FakeExec>, extra: &[&str]) -> (i32, Value) {
    let argv: Vec<String> = ["secret", "import", "--scope", "perso", "/s/perso.sops.yaml"]
        .iter()
        .chain(extra)
        .map(|w| (*w).to_owned())
        .collect();
    let _ = keys;
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = registry(env)
        .unwrap()
        .run_with(&argv, env, exec.clone(), &mut out, &mut err);
    let out = String::from_utf8(out).unwrap();
    (
        code,
        serde_json::from_str(&out)
            .unwrap_or_else(|e| panic!("{e}: {out} / {}", String::from_utf8_lossy(&err))),
    )
}

fn sops(doc: &Value) -> Arc<FakeExec> {
    Arc::new(FakeExec::new().on("sops -d", Ran::ok(doc.to_string())))
}

fn outcomes(result: &Value) -> Vec<(String, String)> {
    result["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| {
            (
                k["name"].as_str().unwrap().to_owned(),
                k["outcome"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
        .collect()
}

#[test]
fn import_adds_every_string_key_skips_the_rest_then_is_all_unchanged() {
    let keys = Keys::new();
    let env = keys.env();
    let exec = sops(
        &json!({"A": "imported-alpha-111", "B": "imported-bravo-222", "N": 5, "bad-name": "x"}),
    );
    let (code, first) = import(&keys, env, &exec, &[]);
    assert_eq!((code, first["scope"].as_str()), (0, Some("perso")));
    assert_eq!(
        outcomes(&first),
        pairs(&[
            ("A", "added"),
            ("B", "added"),
            ("N", "skipped"),
            ("bad-name", "skipped")
        ])
    );
    let call = &exec.calls()[0];
    assert_eq!(
        call.argv,
        ["sops", "-d", "--output-type", "json", "/s/perso.sops.yaml"]
    );
    let overlord_core::exec::CallEnv::Add(vars) = &call.env;
    assert_eq!(
        vars["SOPS_AGE_KEY_FILE"],
        env.get("SOPS_AGE_KEY_FILE").unwrap()
    );
    let events = parsed(&overlord(env, &["secret", "history", "--json"], ""))
        .as_array()
        .unwrap()
        .len();
    let (_, again) = import(&keys, env, &exec, &[]);
    assert_eq!(
        outcomes(&again),
        pairs(&[
            ("A", "unchanged"),
            ("B", "unchanged"),
            ("N", "skipped"),
            ("bad-name", "skipped")
        ])
    );
    assert_eq!(
        parsed(&overlord(env, &["secret", "history", "--json"], ""))
            .as_array()
            .unwrap()
            .len(),
        events
    );
}

#[test]
fn import_keeps_a_differing_or_unreadable_stored_value_unless_overwrite() {
    let keys = Keys::new();
    let env = keys.env();
    import(&keys, env, &sops(&json!({"A": "imported-alpha-111"})), &[]);
    let changed = sops(&json!({"A": "imported-alpha-CHANGED"}));
    assert_eq!(
        outcomes(&import(&keys, env, &changed, &[]).1),
        pairs(&[("A", "differs")])
    );
    assert_eq!(get(env, "perso", "A").out, "imported-alpha-111");
    assert_eq!(
        outcomes(&import(&keys, &keys.other_env(), &changed, &[]).1),
        pairs(&[("A", "unreadable")])
    );
    assert_eq!(
        outcomes(&import(&keys, env, &changed, &["--overwrite"]).1),
        pairs(&[("A", "rotated")])
    );
    assert_eq!(get(env, "perso", "A").out, "imported-alpha-CHANGED");
}

#[test]
fn import_exits_2_when_sops_fails_or_is_not_runnable_or_prints_no_object() {
    let keys = Keys::new();
    let env = keys.env();
    let failing = Arc::new(
        FakeExec::new()
            .otherwise(Ran::code(1).with_err(format!("sops: cannot decrypt {}", "z".repeat(400)))),
    );
    let (code, failed) = import(&keys, env, &failing, &[]);
    let said = failed["error"].as_str().unwrap();
    assert_eq!(code, 2);
    assert!(
        said.contains("sops: cannot decrypt") && said.len() < 260,
        "{said}"
    );
    // Not on PATH: the runner answers 127 with nothing on stdout.
    let (code, missing) = import(&keys, env, &Arc::new(FakeExec::new()), &[]);
    assert_eq!(code, 2);
    assert!(
        missing["error"]
            .as_str()
            .unwrap()
            .starts_with("sops not runnable: ")
    );
    let (code, list) = import(
        &keys,
        env,
        &Arc::new(FakeExec::new().on("sops", Ran::ok("[1]"))),
        &[],
    );
    assert_eq!(
        (code, list["error"].as_str()),
        (2, Some("sops -d /s/perso.sops.yaml: not a JSON object"))
    );
}

#[test]
fn list_prints_the_key_and_each_secret_never_a_value() {
    let keys = Keys::new();
    let env = keys.env();
    let long = "list-value-long-enough-HINT";
    set(env, "perso", "FOO", long);
    let text = overlord(env, &["secret", "list"], "").out;
    assert!(text.starts_with(&format!(
        "key  {} · ok · {}",
        env.get("SOPS_AGE_KEY_FILE").unwrap(),
        keys.recipient()
    )));
    assert!(text.contains("  FOO  ••••HINT  rotated "), "{text}");
    assert!(
        text.contains("  NTFY_TOKEN  not set  ntfy (overlord)"),
        "{text}"
    );
    let json = overlord(env, &["secret", "list", "--json"], "").out;
    assert!(!text.contains(long) && !json.contains(long));
    let parsed: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed["key"]["state"], "ok");
    assert!(parsed["secrets"][0].get("scopeWide").is_none());
}
