//! `mimic.url` and the key file: how Mimic is addressed, the one place they are read, and who may set them.

use std::os::unix::fs::PermissionsExt as _;

use crate::config::daemon::{DaemonFile, daemon_spec, write_daemon_row};
use crate::mimic::MimicError;
use crate::mimic::config::{self, MimicConfig};
use overlord_core::Env;
use overlord_core::main_only::main_only;
use overlord_core::state::{SECRET_FILES, StateDir};
use tempfile::TempDir;

fn env_in(dir: &TempDir) -> Env {
    let root = dir.path().to_string_lossy().into_owned();
    Env::empty()
        .with("HOME", root.clone())
        .with("OVERLORD_UNDER_TEST", "1")
        .with("OVERLORD_STATE_DIR", format!("{root}/state"))
        .with("OVERLORD_DAEMON_CONFIG", format!("{root}/overlordd.json"))
}

#[test]
fn normalize_url_keeps_http_and_https_addresses_and_drops_the_trailing_slash() {
    assert_eq!(
        config::normalize_url(" http://localhost:8787/ ").unwrap(),
        "http://localhost:8787"
    );
    assert_eq!(
        config::normalize_url("https://mimic.example.com").unwrap(),
        "https://mimic.example.com"
    );
    for bad in [
        "",
        "localhost:8787",
        "ftp://x",
        "http://x/?q=1",
        "http://x/#f",
        "not a url",
    ] {
        assert!(config::normalize_url(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn an_address_with_a_username_or_password_is_refused_without_echoing_it() {
    for bad in [
        "https://user:hunter2@mimic.example",
        "http://user@localhost:8787",
        "user:hunter2@localhost:8787",
    ] {
        let said = config::normalize_url(bad).unwrap_err().message().to_owned();
        assert!(!said.contains("hunter2"), "{said}");
    }
    let said = config::normalize_url("https://u:p@mimic.example")
        .unwrap_err()
        .message()
        .to_owned();
    assert!(
        said.contains("put the key in the key field, not in the address"),
        "{said}"
    );
    let dir = TempDir::new().unwrap();
    let env = env_in(&dir);
    let row = daemon_spec("mimic.url").unwrap();
    assert!(write_daemon_row(&env, row, "https://u:p@mimic.example").is_err());
    assert_eq!(config::url(&env).unwrap(), None);
}

#[test]
fn a_key_file_that_cannot_be_read_or_is_not_a_key_is_reported_not_called_unset() {
    let dir = TempDir::new().unwrap();
    let env = env_in(&dir);
    write_daemon_row(
        &env,
        daemon_spec("mimic.url").unwrap(),
        "http://localhost:8787",
    )
    .unwrap();
    let file = config::key_file(&env).unwrap();
    std::fs::create_dir_all(&file).unwrap();
    assert!(config::key(&env).is_err(), "a directory is no key file");
    let note = config::key_row(&env, "/w").unwrap().note;
    assert!(
        !note.starts_with("Not set") && note.contains("cannot be read"),
        "{note}"
    );
    assert!(matches!(config::load(&env), Err(MimicError::Config(_))));
    std::fs::remove_dir(&file).unwrap();
    std::fs::write(&file, "two words\n").unwrap();
    let said = config::key(&env).unwrap_err().message().to_owned();
    assert!(
        said.contains("does not hold a Mimic key") && !said.contains("two words"),
        "{said}"
    );
    let note = config::key_row(&env, "/w").unwrap().note;
    assert!(
        !note.starts_with("Not set") && note.contains("not usable"),
        "{note}"
    );
    let MimicError::Config(why) = config::load(&env).unwrap_err() else {
        panic!("a bad key file is a configuration error")
    };
    assert!(why.contains("does not hold a Mimic key"), "{why}");
    std::fs::write(&file, "  \n").unwrap();
    assert_eq!(config::key(&env).unwrap(), None);
}

#[test]
fn load_names_what_is_missing_then_reads_both() {
    let dir = TempDir::new().unwrap();
    let env = env_in(&dir);
    assert_eq!(
        config::load(&env).unwrap_err(),
        MimicError::NotConfigured {
            missing: "mimic.url"
        }
    );
    write_daemon_row(
        &env,
        daemon_spec("mimic.url").unwrap(),
        "http://localhost:8787/",
    )
    .unwrap();
    assert_eq!(
        config::load(&env).unwrap_err(),
        MimicError::NotConfigured {
            missing: "mimic.key"
        }
    );
    config::write_key(&env, "  sk-mimic-1\n").unwrap();
    assert_eq!(
        config::load(&env).unwrap(),
        MimicConfig {
            url: "http://localhost:8787".to_owned(),
            key: "sk-mimic-1".to_owned()
        }
    );
    let said = config::load(&env_in(&TempDir::new().unwrap()))
        .unwrap_err()
        .report();
    assert!(said.starts_with("Mimic is not set up"), "{said}");
}

#[test]
fn the_key_file_is_private_and_the_file_beside_it_untouched() {
    let dir = TempDir::new().unwrap();
    let env = env_in(&dir);
    DaemonFile::of(&env)
        .write("OVERLORD_BACKUP_TARGET", "h:/p")
        .unwrap();
    write_daemon_row(
        &env,
        daemon_spec("mimic.url").unwrap(),
        "https://mimic.example.com",
    )
    .unwrap();
    config::write_key(&env, "k-1234567").unwrap();
    let key = StateDir::resolve(&env).unwrap().mimic_key_file();
    assert_eq!(
        std::fs::metadata(&key).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let file = std::fs::read_to_string(dir.path().join("overlordd.json")).unwrap();
    assert!(
        file.contains("OVERLORD_BACKUP_TARGET") && file.contains("OVERLORD_MIMIC_URL"),
        "{file}"
    );
    assert!(
        !file.contains("k-1234567"),
        "the key never lands in overlordd.json"
    );
}

#[test]
fn a_key_with_spaces_or_nothing_is_refused() {
    let dir = TempDir::new().unwrap();
    let env = env_in(&dir);
    for bad in ["", "   ", "two words", "tab\tkey"] {
        assert!(config::write_key(&env, bad).is_err(), "{bad:?}");
    }
    assert!(!StateDir::resolve(&env).unwrap().mimic_key_file().exists());
}

#[test]
fn the_url_row_refuses_what_is_no_address_and_the_key_row_never_shows_the_key() {
    let dir = TempDir::new().unwrap();
    let env = env_in(&dir);
    assert!(write_daemon_row(&env, daemon_spec("mimic.url").unwrap(), "localhost").is_err());
    config::write_key(&env, "secret-key-1").unwrap();
    let row = config::key_row(&env, "/w").unwrap();
    assert!(row.secret && row.value.is_none() && row.direct, "{row:?}");
    assert_eq!(
        row.stdin_set.as_deref().unwrap().last().map(String::as_str),
        Some("--stdin")
    );
    assert!(!format!("{row:?}").contains("secret-key-1"));
}

#[test]
fn mimic_settings_are_the_main_sessions_and_the_key_is_a_secret_file() {
    assert!(main_only("mimic.url").is_some() && main_only("mimic.key").is_some());
    assert!(SECRET_FILES.contains(&"mimic-key"));
}

#[test]
fn settings_list_mimics_address_its_address_for_nodes_and_key_after_the_model_choices_in_models() {
    let f = crate::tests::api_support::Fixture::new();
    let models = |env: &overlord_core::Env| -> Vec<crate::config::row::Setting> {
        crate::config::settings::settings(&f.open_db(), env, crate::tests::api_support::KEY)
            .unwrap()
            .into_iter()
            .filter(|r| r.section == crate::config::row::Section::Models)
            .collect()
    };
    let rows = models(&f.env);
    let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    // Proposal A's order: the model choices, then Mimic's address, its address for nodes and its key (free text).
    assert_eq!(
        ids,
        [
            "anthropic429.mimic",
            "model.fallback",
            "footprint.model",
            "watchers.model",
            "navigator.model",
            "schedules.model",
            "mimic.url",
            "mimic.node_url",
            "mimic.key",
            "anthropic429.cooldown_minutes"
        ],
    );

    write_daemon_row(
        &f.env,
        daemon_spec("mimic.node_url").unwrap(),
        "https://mimic.example.ts.net/",
    )
    .unwrap();
    let rows = models(&f.env);
    let node_url = rows.iter().find(|r| r.id == "mimic.node_url").unwrap();
    assert_eq!(
        serde_json::to_value(node_url).unwrap()["value"],
        serde_json::json!("https://mimic.example.ts.net"),
        "{node_url:?}"
    );
    assert!(main_only("mimic.node_url").is_some());
    let refused =
        write_daemon_row(&f.env, daemon_spec("mimic.node_url").unwrap(), "localhost").unwrap_err();
    assert!(
        refused.message().contains("mimic.node_url"),
        "{}",
        refused.message()
    );
}

#[test]
fn settings_have_no_delegate_everything_rows_and_nothing_hides_behind_one() {
    let f = crate::tests::api_support::Fixture::new();
    let rows =
        crate::config::settings::settings(&f.open_db(), &f.env, crate::tests::api_support::KEY)
            .unwrap();
    let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    assert!(
        ids.iter().all(|id| !id.starts_with("models.mimic")),
        "{ids:?}"
    );
    assert!(
        rows.iter()
            .all(|r| r.when.as_ref().is_none_or(|w| w.id != "models.mimic"))
    );
}
