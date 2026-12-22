//! Swarm model resolution against OMP's catalog, including stored effort suffixes.

use crate::catalog::CatalogEntry;
use crate::session_files::session::SessionModel;
use crate::swarm::models::{
    Catalog, CatalogModels, SessionModels, enabled_models, fetch_catalog, validate_model,
};
use overlord_core::{Env, Error};
use tempfile::TempDir;

fn entry(provider: &str, id: &str, thinking: &[&str]) -> CatalogEntry {
    CatalogEntry {
        thinking: thinking.iter().map(|s| (*s).to_owned()).collect(),
        ..CatalogEntry::new(provider, id)
    }
}

/// Entries as `the agent models --json` lists them: `OpenRouter`'s `~…-latest` ids are routing aliases, the `~` part of
/// the id.
fn enabled() -> Catalog {
    let five = ["low", "medium", "high", "xhigh", "max"];
    let three = ["low", "high", "max"];
    enabled_models(&[
        entry("anthropic", "claude-opus-5.5", &five),
        entry("anthropic", "claude-opus-5-5", &five),
        entry("openrouter", "deepseek/deepseek-v4-pro-0813", &three),
        entry("openrouter", "deepseek/deepseek-v4.1-flash-1017", &three),
        entry("openrouter", "~deepseek/deepseek-pro-latest", &three),
        entry("openrouter", "~deepseek/deepseek-flash-latest", &three),
        entry("openrouter", "mistralai/plain", &[]),
    ])
}

#[allow(
    clippy::needless_pass_by_value,
    reason = "it reads each call's result inline"
)]
fn refused(r: Result<(), Error>) -> bool {
    matches!(r, Err(Error::Refused { .. }))
}

#[test]
fn validate_refuses_an_alias_without_its_tilde_and_a_bare_id() {
    let enabled = enabled();
    assert_eq!(
        validate_model("deepseek-pro-latest", &enabled),
        Err(Error::refused(
            "unknown model 'deepseek-pro-latest': expect a provider-qualified id"
        ))
    );
    assert_eq!(
        validate_model("openrouter/deepseek/deepseek-pro-latest", &enabled),
        Err(Error::refused(
            "unknown or disabled model 'openrouter/deepseek/deepseek-pro-latest' (no enabled catalog entry); \
             check `overlord config models`"
        ))
    );
    assert!(refused(validate_model("claude-opus-5-5", &enabled)));
    assert!(refused(validate_model("", &enabled)));
}

#[test]
fn validate_names_an_ambiguous_tail() {
    let enabled = enabled_models(&[
        entry("openrouter", "x/model", &[]),
        entry("other", "x/model", &[]),
    ]);
    assert_eq!(
        validate_model("x/model", &enabled),
        Err(Error::refused(
            "unknown or disabled model 'x/model' (ambiguous enabled catalog entry); check `overlord config models`"
        ))
    );
}

fn env_of(dir: &TempDir) -> Env {
    Env::empty()
        .with("OVERLORD_AGENT_DIR", dir.path().to_string_lossy())
        .with("TMPDIR", dir.path().to_string_lossy())
        .with("PATH", "/usr/bin:/bin")
        .with("OVERLORD_UNDER_TEST", "1")
}

#[tokio::test]
async fn fetch_catalog_reads_the_override_file_keeping_well_formed_entries() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("catalog.json");
    std::fs::write(
        &path,
        r#"{"models":[{"provider":"anthropic","id":"a","thinking":["low",3,"max"]},
            {"provider":"x"},{"provider":"openrouter","id":"b"},null]}"#,
    )
    .unwrap();
    let env = env_of(&dir).with("OVERLORD_MODEL_CATALOG", path.to_str().unwrap());
    assert_eq!(
        fetch_catalog(&env).await.unwrap(),
        vec![
            entry("anthropic", "a", &["low", "max"]),
            entry("openrouter", "b", &[])
        ]
    );
}

#[tokio::test]
async fn fetch_catalog_refuses_a_bad_override_file() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("catalog.json");
    std::fs::write(&path, r#"{"entries":[]}"#).unwrap();
    let shown = path.to_str().unwrap();
    let env = env_of(&dir).with("OVERLORD_MODEL_CATALOG", shown);
    assert_eq!(
        fetch_catalog(&env).await,
        Err(Error::refused(format!(
            "{shown} is not a JSON model catalog: no `models` array"
        )))
    );
    std::fs::write(&path, "not json").unwrap();
    let message = fetch_catalog(&env).await.unwrap_err().to_string();
    assert!(
        message.starts_with(&format!("{shown} is not a JSON model catalog: ")),
        "{message}"
    );
    std::fs::remove_file(&path).unwrap();
    let message = fetch_catalog(&env).await.unwrap_err().to_string();
    assert!(
        message.starts_with(&format!("{shown} is not a JSON model catalog: ")),
        "{message}"
    );
}

#[tokio::test]
async fn catalog_models_preserve_effort_for_omp_and_drop_inherit() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("catalog.json");
    std::fs::write(
        &path,
        r#"{"models":[{"provider":"mimic","id":"opus","thinking":["low","medium","high","xhigh","persistent"]},
            {"provider":"mimic","id":"alias/mimic/opus:persistent","thinking":[]},
            {"provider":"mimic","id":"alias/mimic/opus:max","thinking":[]},
            {"provider":"mimic","id":"variant","thinking":["persistent"]},
            {"provider":"mimic","id":"variant:persistent","thinking":[]},
            {"provider":"mimic","id":"plain","thinking":[]}],
            "efforts":{
                "mimic/opus":["low","medium","high","xhigh","persistent","synthetic-extra"],
                "mimic/alias/mimic/opus:persistent":[],
                "mimic/alias/mimic/opus:max":[],
                "mimic/variant":["persistent"],
                "mimic/variant:persistent":[],
                "mimic/plain":[]
            }}"#,
    )
    .unwrap();
    let models = CatalogModels {
        env: env_of(&dir).with("OVERLORD_MODEL_CATALOG", path.to_str().unwrap()),
    };
    let run = |model: &str, thinking: Option<&str>| SessionModel {
        model: model.to_owned(),
        thinking: thinking.map(str::to_owned),
    };
    // Overlord records the requested effort, including levels absent from the legacy CLI listing.
    assert_eq!(
        models.resolve("mimic/opus:synthetic-extra").await.unwrap(),
        run("mimic/opus", Some("synthetic-extra"))
    );
    assert_eq!(
        models.resolve("mimic/opus:max").await.unwrap(),
        run("mimic/opus", Some("max"))
    );
    assert_eq!(
        models.resolve("mimic/opus:med").await.unwrap(),
        run("mimic/opus", Some("medium"))
    );
    assert_eq!(
        models.resolve("mimic/plain:high").await.unwrap(),
        run("mimic/plain", Some("high"))
    );
    let enabled = enabled_models(&fetch_catalog(&models.env).await.unwrap());
    for (selector, want) in [
        (
            "mimic/opus:persistent",
            run("mimic/opus", Some("persistent")),
        ),
        (
            "mimic/variant:persistent",
            run("mimic/variant:persistent", None),
        ),
    ] {
        // Both provider fallback and dead-session restart must be able to restore the saved selector.
        validate_model(selector, &enabled).unwrap();
        assert_eq!(models.resolve(selector).await.unwrap(), want);
    }
    assert!(refused(validate_model("mimic/plain:persistent", &enabled)));
    // `inherit` names no level: the session's own stays.
    assert_eq!(
        models.resolve("mimic/opus:inherit").await.unwrap(),
        run("mimic/opus", None)
    );
    assert_eq!(
        models.resolve("mimic/opus").await.unwrap(),
        run("mimic/opus", None)
    );
    assert_eq!(
        models.resolve("mimic/nope").await.unwrap_err(),
        Error::refused(r#"cannot run "mimic/nope": unknown model 'mimic/nope': no catalog entry"#)
    );
}
