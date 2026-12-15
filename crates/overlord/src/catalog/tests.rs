use super::resolve::served_levels;
use super::*;
use crate::model::thinking::ThinkingLevel::{
    Auto, High, Inherit, Low, Max, Medium, Minimal, Off, Xhigh,
};
use crate::models_file::ModelConfig;
use overlord_core::exec::{FakeExec, Ran};

/// The levels a reasoning model serves, as omp lists them.
const REASONING: [ThinkingLevel; 5] = [Minimal, Low, Medium, High, Xhigh];

/// `provider/id` serving `levels`.
fn entry(provider: &str, id: &str, levels: &[ThinkingLevel]) -> CatalogEntry {
    CatalogEntry {
        thinking: levels.to_vec(),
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

fn resolved(selector: &str) -> (String, Option<ThinkingLevel>) {
    let r = resolve(&catalog(), selector).unwrap();
    (format!("{}/{}", r.provider, r.id), r.level)
}

#[test]
fn a_suffix_is_an_exact_level_auto_inherit_or_a_unique_prefix() {
    let opus = "mimic/claude-opus-5-5";
    for (suffix, level) in [
        ("high", High),
        ("auto", Auto),
        ("inherit", Inherit),
        ("off", Off),
        ("hi", High),
        ("xh", Xhigh),
        ("med", Medium),
        ("mi", Minimal),
    ] {
        assert_eq!(
            resolved(&format!("{opus}:{suffix}")),
            (opus.to_owned(), Some(level)),
            "{suffix}"
        );
    }
    assert_eq!(resolved(opus), (opus.to_owned(), None));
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
fn omniroute_is_stripped_and_the_selector_trimmed() {
    assert_eq!(
        resolved("  omniroute/openrouter/deepseek/deepseek-v4-pro-0813:max "),
        (
            "openrouter/deepseek/deepseek-v4-pro-0813".to_owned(),
            Some(Max)
        )
    );
}

#[test]
fn a_tail_resolves_when_unique_and_a_bare_unknown_or_ambiguous_one_is_refused() {
    assert_eq!(
        resolved("deepseek/deepseek-v4-pro-0813:high"),
        (
            "openrouter/deepseek/deepseek-v4-pro-0813".to_owned(),
            Some(High)
        )
    );
    assert_eq!(
        resolved("~deepseek/deepseek-flash-latest:max"),
        (
            "openrouter/~deepseek/deepseek-flash-latest".to_owned(),
            Some(Max)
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

#[test]
fn an_empty_selector_is_the_first_model_of_the_first_provider() {
    assert_eq!(resolved(""), ("mimic/claude-opus-5-5".to_owned(), None));
    assert_eq!(
        resolve(&Catalog::default(), " "),
        Err(CatalogError::NoModel)
    );
}

#[test]
fn clamp_keeps_a_served_level_else_the_nearest_below_else_the_lowest() {
    let three = entry("p", "m", &[Low, High, Max]);
    assert_eq!(served_levels(&three), [Low, High, Max]);
    assert_eq!(clamp(&three, High), Some(High));
    assert_eq!(clamp(&three, Medium), Some(Low));
    assert_eq!(clamp(&three, Xhigh), Some(High));
    assert_eq!(clamp(&three, Minimal), Some(Low));
    for passing in [Off, Auto, Inherit] {
        assert_eq!(clamp(&three, passing), Some(passing));
    }
    let plain = entry("p", "plain", &[]);
    assert_eq!(clamp(&plain, High), None);
    assert_eq!(clamp(&plain, Off), Some(Off));
    let mimic = entry("mimic", "m", &REASONING);
    assert_eq!(clamp(&mimic, Max), Some(Xhigh));
}

/// `omp models --json` as omp 19.4 prints it (verified fact 2): a built-in with `thinking` and `compat` null, and a
/// `models.yml` provider's model.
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
        {"provider":"x"},null,{"provider":"p","kind":"chat","id":"c","thinking":["low",3,"hig","max"]}]}"#;
    assert_eq!(
        parse(text).unwrap(),
        [CatalogEntry::new("p", "bare"), entry("p", "c", &[Low, Max])]
    );
    assert!(parse("not json").is_err());
    assert_eq!(
        parse(r#"{"entries":[]}"#),
        Err("no `models` array".to_owned())
    );
}

fn provider(name: &str, declared: &[&str], discovery: bool) -> ProviderConfig {
    ProviderConfig {
        name: name.to_owned(),
        base_url: "http://h".to_owned(),
        api: "anthropic-messages".to_owned(),
        api_key: None,
        headers: Vec::new(),
        models: declared
            .iter()
            .map(|id| ModelConfig {
                id: (*id).to_owned(),
                name: None,
                reasoning: None,
                input: None,
                context_window: None,
                max_tokens: None,
                supports_tool_choice: true,
            })
            .collect(),
        discovery,
    }
}

#[test]
fn scoping_keeps_declared_ids_or_a_discovered_providers_all_in_models_yml_order() {
    let listed = vec![
        CatalogEntry::new("apple", "on-device"),
        CatalogEntry::new("anthropic", "claude-opus-5-5"),
        CatalogEntry::new("anthropic", "claude-haiku-5-5"),
        CatalogEntry::new("ollama", "llama"),
        CatalogEntry::new("ollama", "qwen"),
        CatalogEntry::new("bare", "x"),
        CatalogEntry::new("mimic", "auto"),
        CatalogEntry::new("mimic", "undeclared"),
    ];
    let providers = [
        provider("mimic", &["auto", "gone"], false),
        provider("anthropic", &["claude-haiku-5-5"], false),
        provider("ollama", &[], true),
        provider("bare", &[], false),
    ];
    let keys: Vec<String> = scoped(&listed, &providers)
        .iter()
        .map(CatalogEntry::key)
        .collect();
    assert_eq!(
        keys,
        [
            "mimic/auto",
            "anthropic/claude-haiku-5-5",
            "ollama/llama",
            "ollama/qwen"
        ]
    );
}

/// A world with a `models.yml` declaring `fake/m` and `fake/plain`, and the omp it runs.
fn omp_world() -> (tempfile::TempDir, Env) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("models.yml"),
        "providers:\n  fake:\n    baseUrl: http://h\n    api: anthropic-messages\n    models:\n      - { id: m }\n      - { id: plain }\n",
    )
    .unwrap();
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
async fn the_catalog_is_what_omp_lists_of_the_providers_models_yml_names_run_contained() {
    let (dir, env) = omp_world();
    let exec = FakeExec::new().on("models --json", Ran::ok(OMP_LISTING));
    let catalog = load_with(&env, &exec, &CatalogCache::new()).await.unwrap();
    assert_eq!(keys(&catalog), ["fake/m", "fake/plain"]);
    assert_eq!(catalog.entries[0].thinking, REASONING.to_vec());
    let calls = exec.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].argv, ["/opt/omp", "models", "--json"]);
    assert_eq!(calls[0].timeout, Duration::from_secs(15));
    let cwd = calls[0].cwd.clone().unwrap();
    assert_eq!(cwd.parent().unwrap(), dir.path());
    assert!(
        cwd.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("overlord-models-")
    );
    assert!(!cwd.exists(), "the directory goes with the run");
    let overlord_core::exec::CallEnv::Add(vars) = &calls[0].env;
    assert!(vars.contains_key("PI_CODING_AGENT_DIR") && vars.contains_key("OMP_DAEMON_DIR"));
    assert!(calls[0].unset.contains(&"OMP_PROFILE".to_owned()));
}

#[tokio::test]
async fn omps_answer_is_kept_while_models_yml_stays_as_it_is_and_a_failure_is_not_kept() {
    let (dir, env) = omp_world();
    let failing = FakeExec::new().on(
        "models --json",
        Ran::code(1).with_err("warming\nboom: 402\n"),
    );
    let cache = CatalogCache::new();
    let err = load_with(&env, &failing, &cache).await.unwrap_err();
    assert_eq!(
        err,
        CatalogError::Unreadable("omp models --json: boom: 402".to_owned())
    );
    let exec = FakeExec::new().on("models --json", Ran::ok(OMP_LISTING));
    let first = load_with(&env, &exec, &cache).await.unwrap();
    let second = load_with(&env, &exec, &cache).await.unwrap();
    assert_eq!(first, second);
    assert_eq!(exec.calls().len(), 1, "the second read is the first answer");
    // Another omp is another listing; so is another models.yml.
    let other = env.clone().with("OVERLORD_OMP", "/opt/other-omp");
    load_with(&other, &exec, &cache).await.unwrap();
    assert_eq!(exec.calls().len(), 2);
    std::fs::write(
        dir.path().join("models.yml"),
        "providers:\n  fake:\n    baseUrl: http://h\n    api: anthropic-messages\n    models:\n      - { id: m }\n",
    )
    .unwrap();
    let narrowed = load_with(&env, &exec, &cache).await.unwrap();
    assert_eq!(keys(&narrowed), ["fake/m"]);
    assert_eq!(exec.calls().len(), 3);
}

#[tokio::test]
async fn an_omp_that_is_missing_slow_or_unreadable_is_an_error_saying_which() {
    let (_dir, env) = omp_world();
    let said = |ran: Ran| {
        let env = env.clone();
        async move {
            let exec = FakeExec::new().on("models --json", ran);
            match load_with(&env, &exec, &CatalogCache::new())
                .await
                .unwrap_err()
            {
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
        said(Ran::ok("not json")).await,
        format!("omp models --json: {}", parse("not json").unwrap_err())
    );
}
