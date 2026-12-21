//! The generated `models.yml`: its shape, "the last file stays", the one-time backup, and the reader of an older file.

use crate::mimic::ModelInfo;
use crate::mimic::models_yml::{self, Written};
use overlord_core::Env;
use tempfile::TempDir;

const URL: &str = "http://127.0.0.1:8787";

fn env_in(dir: &TempDir) -> Env {
    let root = dir.path().to_string_lossy().into_owned();
    Env::empty()
        .with("HOME", root.clone())
        .with("OVERLORD_UNDER_TEST", "1")
        .with("OVERLORD_STATE_DIR", format!("{root}/state"))
        .with("OVERLORD_AGENT_DIR", format!("{root}/agent"))
}

fn info(id: &str) -> ModelInfo {
    ModelInfo {
        id: id.to_owned(),
        display_name: None,
        max_input_tokens: None,
        max_tokens: None,
    }
}

#[test]
fn the_file_carries_the_header_one_mimic_provider_a_key_command_and_every_model() {
    let dir = TempDir::new().unwrap();
    let env = env_in(&dir);
    let listed = [
        info("auto"),
        ModelInfo {
            id: "claude-opus-5-5".to_owned(),
            display_name: Some("Opus 5.5".to_owned()),
            max_input_tokens: Some(1_000_000),
            max_tokens: Some(64_000),
        },
    ];
    assert_eq!(
        models_yml::write_listed(&env, URL, &listed).unwrap(),
        Written::Written
    );
    let text = std::fs::read_to_string(models_yml::file(&env)).unwrap();
    assert!(text.starts_with("# The mimic provider is managed by Overlord; other providers are yours.\nproviders:\n  mimic:\n"), "{text}");
    assert!(
        text.contains("baseUrl: \"http://127.0.0.1:8787\""),
        "{text}"
    );
    assert!(text.contains("api: anthropic-messages"), "{text}");
    assert!(text.contains("auth: apiKey"), "{text}");
    let key = dir.path().join("state/mimic-key");
    assert!(
        text.contains(&format!("apiKey: \"!cat '{}'\"", key.display())),
        "{text}"
    );
    assert!(
        text.contains("{ id: \"auto\", name: \"auto\", reasoning: true, input: [text, image] }"),
        "{text}"
    );
    assert!(
        text.contains("contextWindow: 1000000, maxTokens: 64000"),
        "{text}"
    );
    let back = models_yml::read_listed(&env).unwrap();
    assert_eq!(
        back.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["auto", "claude-opus-5-5"]
    );
    assert_eq!(back[1].display_name.as_deref(), Some("Opus 5.5"));
    assert_eq!(back[1].max_input_tokens, Some(1_000_000));
}

#[test]
fn a_key_path_with_a_quote_is_shell_quoted_in_the_command() {
    let rendered = models_yml::render(
        URL,
        std::path::Path::new("/tmp/it's here/mimic-key"),
        &[info("a")],
    );
    assert!(
        rendered.contains(r#"apiKey: "!cat '/tmp/it'\\''s here/mimic-key'""#),
        "{rendered}"
    );
}

#[test]
fn writing_the_same_list_again_changes_nothing_and_a_new_list_replaces_it() {
    let dir = TempDir::new().unwrap();
    let env = env_in(&dir);
    models_yml::write_listed(&env, URL, &[info("a")]).unwrap();
    assert_eq!(
        models_yml::write_listed(&env, URL, &[info("a")]).unwrap(),
        Written::Unchanged
    );
    assert_eq!(
        models_yml::write_listed(&env, URL, &[info("a"), info("b")]).unwrap(),
        Written::Written
    );
    assert_eq!(
        models_yml::write_listed(&env, "https://m.example.com", &[info("a"), info("b")]).unwrap(),
        Written::Written
    );
    assert!(
        std::fs::read_to_string(models_yml::file(&env))
            .unwrap()
            .contains("https://m.example.com")
    );
}

#[test]
fn an_empty_list_leaves_the_last_file_alone() {
    let dir = TempDir::new().unwrap();
    let env = env_in(&dir);
    models_yml::write_listed(&env, URL, &[info("a")]).unwrap();
    let before = std::fs::read_to_string(models_yml::file(&env)).unwrap();
    assert_eq!(
        models_yml::write_listed(&env, URL, &[]).unwrap(),
        Written::Unchanged
    );
    assert_eq!(
        std::fs::read_to_string(models_yml::file(&env)).unwrap(),
        before
    );
}

#[test]
fn a_hand_written_file_is_kept_once_as_pre_mimic_and_a_generated_one_never_is() {
    let dir = TempDir::new().unwrap();
    let env = env_in(&dir);
    let path = models_yml::file(&env);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mine = "# mine\nproviders:\n  mimic:\n    baseUrl: http://127.0.0.1:8787\n    api: anthropic-messages\n    apiKey: \"!cat key\"\n";
    std::fs::write(&path, mine).unwrap();
    models_yml::write_listed(&env, URL, &[info("a")]).unwrap();
    let backup = path.with_file_name(models_yml::BACKUP);
    assert_eq!(std::fs::read_to_string(&backup).unwrap(), mine);
    models_yml::write_listed(&env, URL, &[info("a"), info("b")]).unwrap();
    assert_eq!(
        std::fs::read_to_string(&backup).unwrap(),
        mine,
        "the backup is made once"
    );
}

#[test]
fn mimic_sync_leaves_other_providers_and_model_settings_in_the_active_omp_file() {
    for name in ["models.yml", "models.yaml", "models.json"] {
        let dir = TempDir::new().unwrap();
        let env = env_in(&dir);
        let source = models_yml::file(&env).with_file_name(name);
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        let yaml = r#"{"providerIcons":{"other":"icon.svg"},"providers":{"other":{"baseUrl":"https://other.invalid","apiKey":"OTHER_API_KEY"}}}"#;
        let original = if name == "models.json" {
            format!("// Local providers\n{yaml}")
        } else {
            yaml.to_owned()
        };
        std::fs::write(&source, &original).unwrap();

        models_yml::write_listed(&env, URL, &[info("mimic-a")]).unwrap();
        let active = if name == "models.json" {
            assert_eq!(std::fs::read_to_string(&source).unwrap(), original);
            models_yml::file(&env)
        } else {
            source.clone()
        };
        let read = || {
            yaml_rust2::YamlLoader::load_from_str(&std::fs::read_to_string(&active).unwrap())
                .unwrap()
                .remove(0)
        };
        assert_eq!(
            read()["providers"]["mimic"]["models"][0]["id"].as_str(),
            Some("mimic-a")
        );
        assert_eq!(
            read()["providers"]["other"]["apiKey"].as_str(),
            Some("OTHER_API_KEY")
        );
        assert_eq!(read()["providerIcons"]["other"].as_str(), Some("icon.svg"));
        assert_eq!(
            models_yml::write_listed(&env, URL, &[info("mimic-a")]).unwrap(),
            Written::Unchanged
        );
        models_yml::write_listed(&env, URL, &[info("mimic-b")]).unwrap();
        assert_eq!(
            read()["providers"]["other"]["baseUrl"].as_str(),
            Some("https://other.invalid")
        );
        if name == "models.yaml" {
            assert!(!models_yml::file(&env).exists());
        }
    }
}

#[test]
fn an_invalid_native_config_is_not_overwritten() {
    let dir = TempDir::new().unwrap();
    let env = env_in(&dir);
    let path = models_yml::file(&env);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let invalid = "providers: [unfinished";
    std::fs::write(&path, invalid).unwrap();
    assert!(models_yml::write_listed(&env, URL, &[info("a")]).is_err());
    assert_eq!(std::fs::read_to_string(path).unwrap(), invalid);
}

#[test]
fn an_older_mimic_provider_is_read_with_its_address_and_key_value_as_written() {
    let text = "providers:\n  mimic: # added by overlord's setup\n    baseUrl: http://127.0.0.1:8787/\n    api: anthropic-messages\n    apiKey: \"!cat '/Users/l/Library/Application Support/SherpasProxy/local-key'\"\n  other:\n    baseUrl: https://x\n";
    let path = std::path::Path::new("models.yml");
    let legacy = models_yml::legacy_mimic(path, text).unwrap();
    assert_eq!(legacy.base_url, "http://127.0.0.1:8787");
    assert_eq!(
        legacy.api_key.as_deref(),
        Some("!cat '/Users/l/Library/Application Support/SherpasProxy/local-key'")
    );
    assert!(
        models_yml::legacy_mimic(path, "providers:\n  other:\n    baseUrl: https://x\n").is_none()
    );
    assert!(models_yml::legacy_mimic(path, "not: [yaml").is_none());
}
