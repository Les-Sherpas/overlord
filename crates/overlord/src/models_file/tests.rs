use super::*;

const FILE: &str = r#"
providers:
  mimic:
    baseUrl: http://127.0.0.1:8787/ # a comment
    api: anthropic-messages
    apiKey: "!cat key"
    headers:
      authorization: TOKEN_VAR
    models:
      - { id: auto, reasoning: true, input: [text, image], contextWindow: 1000000, maxTokens: 32000 }
      - { id: plain, reasoning: false, compat: { supportsToolChoice: false } }
  openai:
    baseUrl: https://api.openai.com
    api: openai-completions
    discovery: { type: ollama }
"#;

fn env_with(dir: &Path) -> Env {
    Env::empty()
        .with("OVERLORD_AGENT_DIR", dir.to_str().unwrap())
        .with("PATH", "/usr/bin:/bin")
}

#[test]
fn the_file_parses_into_its_providers_in_order() {
    let providers = parse_providers(FILE, Path::new("m.yml")).unwrap();
    assert_eq!(providers.len(), 2);
    let mimic = &providers[0];
    assert_eq!(mimic.base_url, "http://127.0.0.1:8787");
    assert_eq!(mimic.api_key.as_deref(), Some("!cat key"));
    assert_eq!(
        mimic.headers,
        [("authorization".to_owned(), "TOKEN_VAR".to_owned())]
    );
    let model = |id: &str| mimic.models.iter().find(|m| m.id == id).unwrap();
    assert_eq!(model("auto").max_tokens, Some(32_000));
    assert_eq!(model("auto").context_window, Some(1_000_000));
    assert!(model("auto").supports_tool_choice);
    assert!(!model("plain").supports_tool_choice);
    assert_eq!(model("plain").reasoning, Some(false));
    assert!(!mimic.discovery);
    assert!(providers[1].discovery && providers[1].models.is_empty());
}

#[test]
fn an_empty_key_or_header_is_no_value() {
    let file = "providers:\n  p:\n    baseUrl: http://h\n    api: anthropic-messages\n    apiKey: \"\"\n    headers:\n      x-a: \"\"\n      x-b: v\n";
    let p = &parse_providers(file, Path::new("m.yml")).unwrap()[0];
    assert_eq!(p.api_key, None);
    assert_eq!(p.headers, [("x-b".to_owned(), "v".to_owned())]);
}

#[test]
fn no_file_means_no_provider_and_a_bad_one_is_refused_naming_it() {
    let dir = tempfile::tempdir().unwrap();
    let env = env_with(dir.path());
    assert_eq!(load_providers(&env).unwrap(), Vec::new());
    std::fs::write(
        dir.path().join("models.yml"),
        "providers:\n  p:\n    api: x\n",
    )
    .unwrap();
    let err = load_providers(&env).unwrap_err().to_string();
    assert!(
        err.contains("models.yml") && err.contains("provider p has no baseUrl"),
        "{err}"
    );
}
