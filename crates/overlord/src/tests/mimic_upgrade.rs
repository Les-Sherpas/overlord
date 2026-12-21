//! The one-off upgrade from an overlord that reached Mimic through a `models.yml` provider: `mimic.url` and the key are
//! taken from it once, and the file it had is kept as `models.yml.pre-mimic` when overlordd first writes its own.

use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

use crate::mimic::config;
use crate::mimic::models_yml;
use crate::mimic::sync;
use crate::mimic::upgrade::{self, Outcome};
use overlord_core::Env;
use overlord_testkit::fake_anthropic::{API_KEY, FakeAnthropic};
use tempfile::TempDir;

/// An overlord with no `mimic.url` and an agent dir at `<dir>/agent`.
fn bare_env(dir: &Path) -> Env {
    let root = dir.to_string_lossy().into_owned();
    Env::empty()
        .with("HOME", root.clone())
        .with("TMPDIR", root.clone())
        .with("PATH", "/usr/bin:/bin")
        .with("OVERLORD_UNDER_TEST", "1")
        .with("OVERLORD_STATE_DIR", format!("{root}/state"))
        .with("OVERLORD_DAEMON_CONFIG", format!("{root}/overlordd.json"))
        .with("OVERLORD_AGENT_DIR", format!("{root}/agent"))
}

/// The `models.yml` an earlier overlord wrote: Mimic's proxy as the `mimic` provider, its key read by `api_key`.
fn legacy(env: &Env, base_url: &str, api_key: &str) -> String {
    let text = format!(
        "# mine\nproviders:\n  mimic: # added by overlord's setup from Mimic's config\n    baseUrl: {base_url}/\n    api: anthropic-messages\n    apiKey: \"{api_key}\"\n    models:\n      - {{ id: \"auto\" }}\n"
    );
    let path = models_yml::file(env);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, &text).unwrap();
    text
}

#[tokio::test]
async fn boot_takes_the_older_provider_then_writes_the_file_from_what_mimic_lists() {
    let dir = TempDir::new().unwrap();
    let env = bare_env(dir.path());
    let fake = FakeAnthropic::start(&env);
    fake.set_models(&["auto", "claude-opus-5-5"], 10);
    legacy(&env, &fake.url(), API_KEY);
    sync::boot(&env).await;
    let ids: Vec<String> = models_yml::read_listed(&env)
        .unwrap()
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(ids, ["auto", "claude-opus-5-5"]);
    assert!(
        models_yml::file(&env)
            .with_file_name(models_yml::BACKUP)
            .exists()
    );
}

#[tokio::test]
async fn boot_does_not_restore_a_cleared_mimic_url_after_merging_into_the_users_models() {
    let dir = TempDir::new().unwrap();
    let env = bare_env(dir.path());
    let path = models_yml::file(&env).with_extension("yaml");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        "providers: {other: {baseUrl: 'https://other.invalid'}}\n",
    )
    .unwrap();
    let fake = FakeAnthropic::start(&env);
    fake.set_models(&["auto"], 10);
    let daemon = crate::config::daemon::DaemonFile::of(&env);
    daemon.write(config::URL_SETTING, &fake.url()).unwrap();
    config::write_key(&env, API_KEY).unwrap();
    sync::boot(&env).await;
    assert!(models_yml::legacy_mimic(&path, &std::fs::read_to_string(&path).unwrap()).is_some());

    daemon.write(config::URL_SETTING, "").unwrap();
    sync::boot(&env).await;
    assert_eq!(config::url(&env).unwrap(), None);
    assert_eq!(config::key(&env).unwrap().as_deref(), Some(API_KEY));
}

#[tokio::test]
async fn a_key_named_by_a_variable_is_read_from_the_environment() {
    let dir = TempDir::new().unwrap();
    let env = bare_env(dir.path()).with("MIMIC_KEY_VAR", "from-the-env-1");
    legacy(&env, "http://127.0.0.1:8787", "MIMIC_KEY_VAR");
    assert_eq!(
        upgrade::run(&env).await,
        Outcome::Taken("http://127.0.0.1:8787".to_owned())
    );
    assert_eq!(
        config::key(&env).unwrap().as_deref(),
        Some("from-the-env-1")
    );
}

#[tokio::test]
async fn a_key_mimic_would_refuse_takes_nothing_and_leaves_the_address_unset() {
    let dir = TempDir::new().unwrap();
    let env = bare_env(dir.path());
    legacy(&env, "http://127.0.0.1:8787", "two words");
    assert!(matches!(upgrade::run(&env).await, Outcome::Failed(_)));
    assert_eq!(config::url(&env).unwrap(), None);
    assert!(!config::key_file(&env).unwrap().exists());
}

#[tokio::test]
async fn a_provider_with_no_address_or_no_key_and_an_unreadable_setting_take_nothing() {
    let dir = TempDir::new().unwrap();
    let env = bare_env(dir.path());
    legacy(&env, "ftp://127.0.0.1:8787", "literal-key");
    assert!(matches!(
        upgrade::run(&env).await,
        Outcome::Failed(why) if why.starts_with("mimic.url is the address Mimic answers on")
    ));
    std::fs::write(
        models_yml::file(&env),
        "providers:\n  mimic:\n    baseUrl: http://127.0.0.1:8787\n",
    )
    .unwrap();
    assert_eq!(
        upgrade::run(&env).await,
        Outcome::Failed("models.yml's mimic provider has no apiKey".to_owned())
    );
    assert_eq!(config::url(&env).unwrap(), None);
    assert!(!config::key_file(&env).unwrap().exists());
    // A `mimic.url` that is no address: it is not taken for unset.
    legacy(&env, "http://127.0.0.1:8787", "literal-key");
    crate::config::daemon::DaemonFile::of(&env)
        .write(config::URL_SETTING, "ftp://elsewhere")
        .unwrap();
    assert!(matches!(
        upgrade::run(&env).await,
        Outcome::Failed(why) if why.starts_with("mimic.url is the address Mimic answers on")
    ));
    assert!(!config::key_file(&env).unwrap().exists());
}

#[tokio::test]
async fn a_key_already_kept_stays_and_an_address_that_cannot_be_written_touches_no_key() {
    let dir = TempDir::new().unwrap();
    let env = bare_env(dir.path());
    legacy(&env, "http://127.0.0.1:8787", "from-models-yml-1");
    config::write_key(&env, "entered-in-setup-1").unwrap();
    assert_eq!(
        upgrade::run(&env).await,
        Outcome::Taken("http://127.0.0.1:8787".to_owned())
    );
    assert_eq!(
        config::key(&env).unwrap().as_deref(),
        Some("entered-in-setup-1"),
        "a key already there is not replaced"
    );

    // An `overlordd.json` in a directory that cannot be written.
    let dir = TempDir::new().unwrap();
    let locked = dir.path().join("locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o500)).unwrap();
    if std::fs::write(locked.join("probe"), "").is_ok() {
        return; // permissions do not bind this user (root)
    }
    let env = bare_env(dir.path()).with(
        "OVERLORD_DAEMON_CONFIG",
        locked.join("overlordd.json").to_string_lossy(),
    );
    legacy(&env, "http://127.0.0.1:8787", "from-models-yml-1");
    assert!(matches!(upgrade::run(&env).await, Outcome::Failed(_)));
    assert!(
        !config::key_file(&env).unwrap().exists(),
        "no key without its address"
    );
    config::write_key(&env, "kept-before-1").unwrap();
    assert!(matches!(upgrade::run(&env).await, Outcome::Failed(_)));
    assert_eq!(config::key(&env).unwrap().as_deref(), Some("kept-before-1"));
}

#[tokio::test]
async fn nothing_to_take_or_already_configured_is_skipped() {
    let dir = TempDir::new().unwrap();
    let env = bare_env(dir.path());
    assert!(
        matches!(upgrade::run(&env).await, Outcome::Skipped(_)),
        "no models.yml"
    );
    let path = models_yml::file(&env);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        "providers:\n  anthropic:\n    baseUrl: https://api.anthropic.com\n",
    )
    .unwrap();
    assert!(
        matches!(upgrade::run(&env).await, Outcome::Skipped(_)),
        "no mimic provider"
    );
    let own = format!(
        "{}\nproviders:\n  mimic:\n    baseUrl: \"http://127.0.0.1:8787\"\n    api: anthropic-messages\n    auth: apiKey\n    apiKey: \"!cat '/s/mimic-key'\"\n",
        models_yml::HEADER
    );
    std::fs::write(&path, own).unwrap();
    assert!(
        matches!(upgrade::run(&env).await, Outcome::Skipped(_)),
        "overlordd's own file is no older install"
    );
    assert_eq!(config::url(&env).unwrap(), None);
    let fake = FakeAnthropic::start(&env);
    let configured = fake.mimic_env(dir.path());
    legacy(&configured, "http://elsewhere:1", "literal-key");
    assert!(matches!(
        upgrade::run(&configured).await,
        Outcome::Skipped(_)
    ));
    assert_eq!(
        config::url(&configured).unwrap().as_deref(),
        Some(fake.url().as_str())
    );
}
