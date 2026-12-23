use super::*;
use crate::model::thinking::ThinkingLevel::{
    self, High, Inherit, Low, Max, Medium, Minimal, Xhigh,
};
use overlord_core::exec::{FakeExec, Ran};

/// The levels a reasoning model serves, as omp lists them.
const REASONING: [ThinkingLevel; 5] = [Minimal, Low, Medium, High, Xhigh];

/// `provider/id` serving `levels`.
fn entry(provider: &str, id: &str, levels: &[ThinkingLevel]) -> CatalogEntry {
    CatalogEntry {
        thinking: levels.iter().map(|l| l.name().to_owned()).collect(),
        ..CatalogEntry::new(provider, id)
    }
}

/// The selectors' world: `openrouter`'s `~…-latest` ids are routing aliases, the `~` part of the id.
fn catalog() -> Catalog {
    let three = [Low, High, Max];
    Catalog {
        entries: vec![
            entry("mimic", "claude-opus-5-5", &REASONING),
            entry("mimic", "claude-haiku-5-5", &REASONING),
            entry("openrouter", "deepseek/deepseek-v4-pro-0813", &three),
            entry("openrouter", "~deepseek/deepseek-flash-latest", &three),
            entry("openrouter", "mistralai/plain", &[]),
        ],
    }
}

fn resolved(selector: &str) -> (String, Option<String>) {
    resolve(&catalog(), selector).unwrap()
}

fn resolve(catalog: &Catalog, selector: &str) -> Result<(String, Option<String>), CatalogError> {
    let keys = keys(catalog);
    let entries = keys
        .iter()
        .zip(&catalog.entries)
        .map(|(key, entry)| (key.as_str(), entry.thinking.as_slice()));
    resolve_key(entries, selector).map(|(key, level)| (key.to_owned(), level.map(str::to_owned)))
}

#[test]
fn an_ambiguous_or_unknown_suffix_stays_in_the_id_and_a_colon_before_a_slash_is_id_text() {
    assert_eq!(
        split("mimic/claude-opus-5-5:m"),
        Some(("mimic/claude-opus-5-5:m".to_owned(), None))
    );
    assert_eq!(
        split("openrouter/deepseek/x:batch"),
        Some(("openrouter/deepseek/x:batch".to_owned(), None))
    );
    assert_eq!(split("a/x:1/y"), Some(("a/x:1/y".to_owned(), None)));
    assert_eq!(
        resolve(&catalog(), "mimic/claude-opus-5-5:m"),
        Err(CatalogError::Unknown {
            selector: "mimic/claude-opus-5-5:m".to_owned()
        })
    );
}

#[test]
fn the_provider_is_before_the_first_slash_and_a_ref_without_provider_or_id_is_none() {
    assert_eq!(
        split("openrouter/~deepseek/deepseek-flash-latest:xh"),
        Some((
            "openrouter/~deepseek/deepseek-flash-latest".to_owned(),
            Some(Xhigh)
        ))
    );
    assert_eq!(
        split("a/b:inherit"),
        Some(("a/b".to_owned(), Some(Inherit)))
    );
    assert_eq!(split("a/b:c"), Some(("a/b:c".to_owned(), None)));
    for refused in ["claude", "/x", "a/", "a/:high", ""] {
        assert_eq!(split(refused), None, "{refused}");
    }
}

#[test]
fn a_tail_resolves_when_unique_and_a_bare_unknown_or_ambiguous_one_is_refused() {
    assert_eq!(
        resolved("deepseek/deepseek-v4-pro-0813:high"),
        (
            "openrouter/deepseek/deepseek-v4-pro-0813".to_owned(),
            Some("high".to_owned())
        )
    );
    assert_eq!(
        resolved("~deepseek/deepseek-flash-latest:max"),
        (
            "openrouter/~deepseek/deepseek-flash-latest".to_owned(),
            Some("max".to_owned())
        )
    );
    assert_eq!(
        resolve(&catalog(), "claude-opus-5-5"),
        Err(CatalogError::NotQualified {
            selector: "claude-opus-5-5".to_owned()
        })
    );
    assert_eq!(
        resolve(&catalog(), "openrouter/deepseek/deepseek-flash-latest"),
        Err(CatalogError::Unknown {
            selector: "openrouter/deepseek/deepseek-flash-latest".to_owned()
        })
    );
    let twice = Catalog {
        entries: vec![
            entry("openrouter", "x/model", &[]),
            entry("other", "x/model", &[]),
        ],
    };
    assert_eq!(
        resolve(&twice, "x/model"),
        Err(CatalogError::Ambiguous {
            selector: "x/model".to_owned(),
            keys: vec!["openrouter/x/model".to_owned(), "other/x/model".to_owned()]
        })
    );
    assert_eq!(
        CatalogError::Ambiguous {
            selector: "x/model".to_owned(),
            keys: vec!["a/x/model".to_owned(), "b/x/model".to_owned()]
        }
        .to_string(),
        "ambiguous model 'x/model': it names a/x/model, b/x/model"
    );
}

/// OMP JSON fixture: a native provider, a reasoning model, and a model without tool choice.
const OMP_LISTING: &str = r#"{"models":[{"provider":"apple","kind":"chat","id":"on-device","selector":"apple/on-device","name":"Apple AFM 3 Core Advanced","contextWindow":8192,"maxTokens":8192,"reasoning":false,"thinking":null,"input":["text","image"],"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0},"pricingStatus":"unknown","compat":null},{"provider":"fake","kind":"chat","id":"m","selector":"fake/m","name":"m","contextWindow":128000,"maxTokens":16384,"reasoning":true,"thinking":["off","minimal","low","medium","high","xhigh","auto"],"input":["text"],"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0},"pricingStatus":"unknown","compat":null},{"provider":"fake","kind":"chat","id":"plain","selector":"fake/plain","name":"plain","contextWindow":128000,"maxTokens":16384,"reasoning":false,"thinking":null,"input":["text"],"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0},"pricingStatus":"unknown","compat":{"supportsToolChoice":false}}]}"#;

#[test]
fn an_omp_listing_parses_with_its_served_levels_and_tool_choice() {
    assert_eq!(
        parse(OMP_LISTING).unwrap(),
        [
            CatalogEntry::new("apple", "on-device"),
            entry("fake", "m", &REASONING),
            CatalogEntry {
                supports_tool_choice: false,
                ..CatalogEntry::new("fake", "plain")
            },
        ]
    );
}

#[test]
fn a_model_of_another_kind_or_malformed_is_skipped_and_garbage_refused() {
    let text = r#"{"models":[{"provider":"p","kind":"embedding","id":"e"},{"provider":"p","id":"bare"},
        {"provider":"x"},null,{"provider":"p","kind":"chat","id":"c","thinking":["low",3,"future-effort","max"]}]}"#;
    assert_eq!(
        parse(text).unwrap(),
        [
            CatalogEntry::new("p", "bare"),
            CatalogEntry {
                thinking: ["low", "future-effort", "max"].map(str::to_owned).to_vec(),
                ..CatalogEntry::new("p", "c")
            }
        ]
    );
    assert!(parse("not json").is_err());
    assert_eq!(
        parse(r#"{"entries":[]}"#),
        Err("no `models` array".to_owned())
    );
}

#[test]
fn an_exact_advertised_effort_wins_over_a_legacy_abbreviation() {
    let catalog = Catalog {
        entries: parse(
            r#"{"models":[{"provider":"synthetic","id":"one","thinking":["hi","xhigh"]}]}"#,
        )
        .unwrap(),
    };
    assert_eq!(
        resolve(&catalog, "synthetic/one:hi").unwrap().1,
        Some("hi".to_owned())
    );
    assert_eq!(
        resolve(&catalog, "synthetic/one:xh").unwrap().1,
        Some("xhigh".to_owned())
    );
}

fn picker_listing(total: usize) -> String {
    let reply = serde_json::json!({
        "id": "overlord-catalog",
        "type": "response",
        "command": "get_model_picker",
        "success": true,
        "data": {
            "total": total,
            "rows": [
                {"provider": "synthetic", "id": "plain"},
                {"provider": "synthetic", "id": "lab/model:batch", "thinking": ["off", "hi", "auto", "future-effort"]},
                {"provider": "another", "id": "lab/model:batch", "thinking": ["different"]},
            ],
        },
    });
    format!("{{\"type\":\"session_start\"}}\n{reply}\n")
}

#[tokio::test]
async fn the_picker_keeps_the_exact_ladder_and_distinguishes_frozen_from_missing() {
    let (_dir, env) = omp_world();
    let exec = FakeExec::new().on("--mode rpc", Ran::ok(picker_listing(3)));
    let exact = "synthetic/lab/model:batch".to_owned();
    let plain = "synthetic/plain".to_owned();
    let efforts = load_picker_efforts_with(&env, &[exact.clone(), plain.clone()], &exec)
        .await
        .unwrap();
    assert_eq!(efforts[&exact], ["off", "hi", "auto", "future-effort"]);
    assert_eq!(efforts[&plain], Vec::<String>::new());
    assert!(!efforts.contains_key("another/lab/model:batch"));

    let missing = load_picker_efforts_with(&env, &["synthetic/missing".to_owned()], &exec)
        .await
        .unwrap_err();
    assert_eq!(
        missing,
        CatalogError::Unreadable(
            "omp get_model_picker: no model picker row for 'synthetic/missing'".to_owned()
        )
    );
}

#[tokio::test]
async fn the_unfiltered_picker_keeps_both_providers_with_the_same_model_id() {
    let (_dir, env) = omp_world();
    let exec = FakeExec::new().on("--mode rpc", Ran::ok(picker_listing(3)));
    let efforts = load_picker_catalog_with(&env, &exec).await.unwrap();
    assert_eq!(
        efforts["synthetic/lab/model:batch"],
        ["off", "hi", "auto", "future-effort"]
    );
    assert_eq!(efforts["another/lab/model:batch"], ["different"]);
    assert_eq!(efforts["synthetic/plain"], Vec::<String>::new());
}

#[tokio::test]
async fn a_legacy_catalog_override_limits_ids_but_gets_efforts_from_omp() {
    let (dir, env) = omp_world();
    let path = dir.path().join("model-catalog.json");
    std::fs::write(
        &path,
        r#"{"models":[{"provider":"synthetic","id":"lab/model:batch","thinking":["high"]}]}"#,
    )
    .unwrap();
    let env = env.with(CATALOG_ENV, path.to_str().unwrap());
    let exec = FakeExec::new().on("--mode rpc", Ran::ok(picker_listing(3)));
    let efforts = load_picker_catalog_with(&env, &exec).await.unwrap();
    assert_eq!(
        efforts,
        BTreeMap::from([(
            "synthetic/lab/model:batch".to_owned(),
            ["off", "hi", "auto", "future-effort"]
                .map(str::to_owned)
                .into()
        )])
    );
}

#[tokio::test]
async fn the_bare_picker_does_not_load_extensions_or_tools() {
    let (_dir, env) = omp_world();
    let exec = FakeExec::new().on("--mode rpc", Ran::ok(picker_listing(3)));
    let out = load_picker_with(&env, &exec, PickerScope::Bare)
        .await
        .unwrap();
    assert_eq!(
        out["synthetic/lab/model:batch"],
        ["off", "hi", "auto", "future-effort"]
    );
    let calls = exec.calls();
    assert_eq!(calls[0].argv[1..3], ["--no-tools", "--no-extensions"]);
}

#[tokio::test]
async fn gateway_tool_support_is_distinct_from_tool_choice() {
    let (_dir, env) = omp_world();
    let reply = concat!(
        "{\"ready\":true}\n",
        "{\"id\":1,\"status\":200,\"body\":{\"models\":[",
        "{\"provider\":\"native\",\"id\":\"text-only\",\"supportsTools\":false},",
        "{\"provider\":\"native\",\"id\":\"tool-capable\",\"compat\":{\"supportsToolChoice\":false}}",
        "]}}\n",
    );
    let exec = FakeExec::new().on("auth-gateway stdio", Ran::ok(reply));
    assert_eq!(
        gateway_no_tools(&env, &exec).await.unwrap(),
        BTreeSet::from(["native/text-only".to_owned()])
    );
}

#[test]
fn a_truncated_omp_picker_is_not_used_even_if_one_requested_row_is_present() {
    assert_eq!(
        decode_picker(&picker_listing(205)),
        Err("model picker returned 3 of 205 rows".to_owned())
    );
}

fn omp_world() -> (tempfile::TempDir, Env) {
    let dir = tempfile::tempdir().unwrap();
    let env = Env::empty()
        .with("OVERLORD_AGENT_DIR", dir.path().to_string_lossy())
        .with("TMPDIR", dir.path().to_string_lossy())
        .with("OVERLORD_OMP", "/opt/omp");
    (dir, env)
}

fn keys(catalog: &Catalog) -> Vec<String> {
    catalog.entries.iter().map(CatalogEntry::key).collect()
}

#[tokio::test]
async fn the_catalog_is_what_omp_lists_run_contained_even_without_models_yml() {
    let (dir, env) = omp_world();
    let exec = FakeExec::new().on("models --json", Ran::ok(OMP_LISTING));
    let catalog = load_with(&env, &exec).await.unwrap();
    assert_eq!(keys(&catalog), ["apple/on-device", "fake/m", "fake/plain"]);
    let calls = exec.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].timeout, Duration::from_secs(15));
    let cwd = calls[0].cwd.clone().unwrap();
    assert_eq!(
        calls[0].argv,
        [
            "/opt/omp",
            "models",
            "--json",
            "--config",
            &cwd.join("config.yml").to_string_lossy(),
        ]
    );
    let cwd = std::path::Path::new(&cwd);
    assert_eq!(cwd.parent().unwrap(), dir.path());
    assert!(
        cwd.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("overlord-models-")
    );
    assert!(!cwd.exists(), "the directory goes with the run");
    let overlord_core::exec::CallEnv::Add(vars) = &calls[0].env;
    assert_eq!(
        std::path::Path::new(&vars["PI_CODING_AGENT_DIR"]),
        dir.path()
    );
    assert_eq!(std::path::Path::new(&vars["TMPDIR"]), dir.path());
    assert!(vars.contains_key("OMP_DAEMON_DIR"));
    assert!(calls[0].unset.contains(&"OMP_PROFILE".to_owned()));
}

#[tokio::test]
async fn a_mimic_only_or_empty_models_file_does_not_limit_the_catalog() {
    let (dir, env) = omp_world();
    let fixture = r#"{"models":[{"provider":"mimic","id":"auto"},{"provider":"openai-codex","id":"gpt-5.5"}]}"#;
    let exec = FakeExec::new().on("models --json", Ran::ok(fixture));
    for contents in [
        "providers:\n  mimic:\n    baseUrl: http://mimic.test\n    api: anthropic-messages\n    models:\n      - { id: auto }\n",
        "providers: {}\n",
    ] {
        std::fs::write(dir.path().join("models.yml"), contents).unwrap();
        let catalog = load_with(&env, &exec).await.unwrap();
        assert_eq!(keys(&catalog), ["mimic/auto", "openai-codex/gpt-5.5"]);
    }
}

#[tokio::test]
async fn a_new_listing_can_show_models_after_omp_reported_none() {
    let (_dir, env) = omp_world();
    let before = FakeExec::new().on("models --json", Ran::ok(r#"{"models":[]}"#));
    assert_eq!(
        load_with(&env, &before).await.unwrap().entries,
        Vec::<CatalogEntry>::new()
    );
    let after = FakeExec::new().on("models --json", Ran::ok(OMP_LISTING));
    assert_eq!(
        keys(&load_with(&env, &after).await.unwrap()),
        ["apple/on-device", "fake/m", "fake/plain"]
    );
}

#[tokio::test]
async fn an_omp_that_is_missing_slow_or_unreadable_is_an_error_saying_which() {
    let (_dir, env) = omp_world();
    let said = |ran: Ran| {
        let env = env.clone();
        async move {
            let exec = FakeExec::new().on("models --json", ran);
            match load_with(&env, &exec).await.unwrap_err() {
                CatalogError::Unreadable(why) => why,
                other => panic!("{other:?}"),
            }
        }
    };
    let missing =
        said(Ran::code(127).with_err("Executable not found in $PATH: \"/opt/omp\"")).await;
    assert_eq!(
        missing,
        format!(
            "omp models --json: {}",
            crate::omp::omp_not_found("/opt/omp")
        )
    );
    let slow = Ran {
        code: 137,
        timed_out: true,
        ..Ran::default()
    };
    assert_eq!(
        said(slow).await,
        "omp models --json: omp did not answer within 15s"
    );
    assert_eq!(said(Ran::code(2)).await, "omp models --json: omp exited 2");
    assert_eq!(
        said(Ran::code(1).with_err("warming\nboom: 402\n")).await,
        "omp models --json: boom: 402"
    );
    assert_eq!(
        said(Ran::ok("not json")).await,
        format!("omp models --json: {}", parse("not json").unwrap_err())
    );
}
