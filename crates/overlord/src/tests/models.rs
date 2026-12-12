//! The TS model catalog cases (every one) against `crate::catalog`, plus `fetch_catalog`'s sources: what `omp models
//! --json` lists for the providers of `<agent dir>/models.yml`, and the override file.

use crate::catalog::{CatalogEntry, split};
use crate::model::thinking::ThinkingLevel;
use crate::session_files::session::SessionModel;
use crate::swarm::models::{
    Catalog, CatalogModels, SessionModels, enabled_models, fetch_catalog, thinking_note,
    validate_model,
};
use overlord_core::{Env, Error};
use tempfile::TempDir;

fn entry(provider: &str, id: &str, thinking: &[&str]) -> CatalogEntry {
    CatalogEntry {
        thinking: thinking
            .iter()
            .map(|s| ThinkingLevel::parse(s).unwrap())
            .collect(),
        ..CatalogEntry::new(provider, id)
    }
}

/// What `set-model`-style strings carry: the selector less `omniroute/` and a trailing thinking level.
fn model_base(model: &str) -> String {
    split(model).unwrap().0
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
fn model_base_strips_omniroute_and_a_trailing_thinking_level() {
    assert_eq!(
        model_base("openrouter/deepseek/deepseek-v4.1-flash-1017:max"),
        "openrouter/deepseek/deepseek-v4.1-flash-1017"
    );
    assert_eq!(
        model_base("anthropic/claude-opus-5.5:med"),
        "anthropic/claude-opus-5.5"
    );
    assert_eq!(
        model_base("omniroute/openrouter/deepseek/deepseek-v4.1-flash-1017"),
        "openrouter/deepseek/deepseek-v4.1-flash-1017"
    );
}

#[test]
fn model_base_leaves_a_batch_id_suffix_alone() {
    assert_eq!(
        model_base("openrouter/deepseek/deepseek-v4.1-flash-1017:batch"),
        "openrouter/deepseek/deepseek-v4.1-flash-1017:batch"
    );
}

#[test]
fn validate_accepts_a_provider_qualified_enabled_id_with_or_without_a_level() {
    let enabled = enabled();
    validate_model("anthropic/claude-opus-5.5", &enabled).unwrap();
    validate_model("anthropic/claude-opus-5.5:med", &enabled).unwrap();
    validate_model("openrouter/deepseek/deepseek-v4.1-flash-1017:max", &enabled).unwrap();
}

#[test]
fn validate_strips_every_suffix_agents_parser_takes() {
    let enabled = enabled();
    for suffix in ["medium", "off", "inherit", "hi", "lo", "xh", "auto"] {
        validate_model(&format!("anthropic/claude-opus-5-5:{suffix}"), &enabled).unwrap();
    }
    // One character is no prefix the agent takes, so the suffix stays and the id is unknown.
    assert!(refused(validate_model(
        "anthropic/claude-opus-5-5:m",
        &enabled
    )));
}

#[test]
fn validate_accepts_a_provider_alias_that_tails_one_enabled_entry() {
    validate_model("deepseek/deepseek-v4-pro-0813:high", &enabled()).unwrap();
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

#[test]
fn validate_accepts_openrouters_tilde_routing_aliases() {
    let enabled = enabled();
    assert!(enabled.contains_key("openrouter/~deepseek/deepseek-flash-latest"));
    validate_model("~deepseek/deepseek-flash-latest:max", &enabled).unwrap();
    validate_model("openrouter/~deepseek/deepseek-flash-latest:max", &enabled).unwrap();
}

#[test]
fn validate_refuses_a_misspelled_id() {
    assert!(refused(validate_model(
        "openrouter/deepseek/deepseek-v4-pro-0814",
        &enabled()
    )));
}

#[test]
fn thinking_note_says_nothing_when_served_or_for_off_inherit_and_auto() {
    let enabled = enabled();
    for model in [
        "~deepseek/deepseek-flash-latest:max",
        "anthropic/claude-opus-5-5:medium",
        "anthropic/claude-opus-5-5:med",
        "anthropic/claude-opus-5-5",
        "openrouter/deepseek/deepseek-v4.1-flash-1017:off",
        "openrouter/deepseek/deepseek-v4.1-flash-1017:inherit",
        "openrouter/deepseek/deepseek-v4.1-flash-1017:auto",
    ] {
        assert_eq!(thinking_note(model, &enabled).unwrap(), None, "{model}");
    }
}

#[test]
fn thinking_note_names_the_tier_agent_clamps_an_unserved_level_to() {
    let enabled = enabled();
    let note = |model: &str| thinking_note(model, &enabled).unwrap().unwrap();
    // The five scouts: medium on a model that serves low, high and max runs at low.
    assert_eq!(
        note("openrouter/deepseek/deepseek-v4.1-flash-1017:medium"),
        "medium → low (model serves low,high,max)"
    );
    assert_eq!(
        note("deepseek/deepseek-v4-pro-0813:xh"),
        "xhigh → high (model serves low,high,max)"
    );
    // Below the lowest tier: the agent takes the lowest it serves.
    assert_eq!(
        note("deepseek/deepseek-v4-pro-0813:minimal"),
        "minimal → low (model serves low,high,max)"
    );
    assert_eq!(
        note("openrouter/mistralai/plain:high"),
        "high → off (model serves no thinking level)"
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
async fn catalog_models_resolve_records_the_served_tier_and_drops_inherit() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("catalog.json");
    std::fs::write(
        &path,
        r#"{"models":[{"provider":"mimic","id":"opus","thinking":["low","medium","high","xhigh"]},
            {"provider":"mimic","id":"plain","thinking":[]}]}"#,
    )
    .unwrap();
    let models = CatalogModels {
        env: env_of(&dir).with("OVERLORD_MODEL_CATALOG", path.to_str().unwrap()),
    };
    let run = |model: &str, thinking: Option<&str>| SessionModel {
        model: model.to_owned(),
        thinking: thinking.map(str::to_owned),
    };
    // `max` runs as the top tier the model serves; a prefix names its level canonically.
    assert_eq!(
        models.resolve("mimic/opus:max").await.unwrap(),
        run("mimic/opus", Some("xhigh"))
    );
    assert_eq!(
        models.resolve("mimic/opus:med").await.unwrap(),
        run("mimic/opus", Some("medium"))
    );
    assert_eq!(
        models.resolve("mimic/plain:high").await.unwrap(),
        run("mimic/plain", Some("off"))
    );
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
