//! When `models.yml` is written: at the first round, after `mimic.url` or the key changes, once a TTL has passed, never for
//! nothing; a Mimic that cannot be asked keeps the last file.

use crate::daemon::boot::Pass as _;
use crate::mimic::models_yml;
use crate::mimic::sync::{MimicPass, Outcome, SYNC_EVERY, sync};
use overlord_core::Env;
use overlord_testkit::fake_anthropic::{FakeAnthropic, refused_origin};
use tempfile::TempDir;

use crate::tests::api_support::{Fixture, T0};

fn listed(env: &overlord_core::Env) -> Vec<String> {
    models_yml::read_listed(env)
        .unwrap_or_default()
        .into_iter()
        .map(|m| m.id)
        .collect()
}

#[tokio::test]
async fn sync_writes_what_mimic_lists_and_keeps_the_last_file_when_it_cannot() {
    let dir = TempDir::new().unwrap();
    let fake = FakeAnthropic::start(&Env::for_tests());
    fake.set_models(&["auto", "claude-sonnet-5-5"], 10);
    let env = fake.mimic_env(dir.path());
    assert_eq!(sync(&env).await, Outcome::Written(2));
    assert_eq!(sync(&env).await, Outcome::Unchanged(2));
    fake.fail_models(Some(503));
    assert!(matches!(sync(&env).await, Outcome::Kept(why) if why.contains("503")));
    assert_eq!(listed(&env), ["auto", "claude-sonnet-5-5"]);
    fake.serve_no_account();
    assert!(
        matches!(sync(&env).await, Outcome::Kept(why) if why.ends_with("has no Claude account connected: connect one in Settings › Models (or `overlord-stack mimic-login` on a server's compose stack)"))
    );
    fake.fail_models(None);
    fake.set_models(&[], 10);
    assert!(matches!(sync(&env).await, Outcome::Kept(why) if why.contains("lists no model")));
    assert_eq!(listed(&env), ["auto", "claude-sonnet-5-5"]);
}

#[tokio::test]
async fn an_unreachable_mimic_keeps_the_last_file_and_says_so() {
    let dir = TempDir::new().unwrap();
    let fake = FakeAnthropic::start(&Env::for_tests());
    fake.set_models(&["a"], 10);
    let env = fake.mimic_env(dir.path());
    assert_eq!(sync(&env).await, Outcome::Written(1));
    let url = refused_origin(&env);
    std::fs::write(
        dir.path().join("overlordd.json"),
        format!(r#"{{"OVERLORD_MIMIC_URL": "{url}"}}"#),
    )
    .unwrap();
    assert!(
        matches!(sync(&env).await, Outcome::Kept(why) if why.starts_with(&format!("Mimic unreachable at {url}")))
    );
    assert_eq!(listed(&env), ["a"]);
}

#[tokio::test]
async fn nothing_is_written_while_mimic_is_not_configured() {
    let dir = TempDir::new().unwrap();
    let fake = FakeAnthropic::start(&Env::for_tests());
    let env = fake.mimic_env(dir.path());
    std::fs::remove_file(dir.path().join("overlordd.json")).unwrap();
    assert_eq!(sync(&env).await, Outcome::NotConfigured);
    assert!(!models_yml::file(&env).exists());
}

#[tokio::test]
async fn the_pass_writes_at_its_first_round_and_again_when_the_url_or_key_changes_or_the_ttl_passes()
 {
    let dir = TempDir::new().unwrap();
    let fake = FakeAnthropic::start(&Env::for_tests());
    fake.set_models(&["a"], 10);
    let f = Fixture::new();
    let env = fake.mimic_env(dir.path());
    let mut swarm = f.swarm(T0);
    swarm.env = env.clone();
    let mut pass = MimicPass::default();
    pass.run(&swarm).await.unwrap();
    assert_eq!(listed(&env), ["a"]);
    fake.set_models(&["a", "b"], 10);
    pass.run(&swarm).await.unwrap();
    assert_eq!(
        listed(&env),
        ["a"],
        "same URL and key, inside the TTL: not asked"
    );
    let mut later = f.swarm(T0 + SYNC_EVERY.as_secs_f64() + 1.0);
    later.env = env.clone();
    pass.run(&later).await.unwrap();
    assert_eq!(listed(&env), ["a", "b"], "a TTL later");
    let other = FakeAnthropic::start(&env);
    other.set_models(&["c"], 10);
    std::fs::write(
        dir.path().join("overlordd.json"),
        format!(r#"{{"OVERLORD_MIMIC_URL": "{}"}}"#, other.url()),
    )
    .unwrap();
    pass.run(&later).await.unwrap();
    assert_eq!(listed(&env), ["c"], "another address");
    assert!(
        std::fs::read_to_string(models_yml::file(&env))
            .unwrap()
            .contains(&other.url())
    );
}

#[tokio::test]
async fn a_broken_configuration_leaves_the_file_and_the_pass_writes_once_it_is_mended() {
    let dir = TempDir::new().unwrap();
    let fake = FakeAnthropic::start(&Env::for_tests());
    fake.set_models(&["a"], 10);
    let f = Fixture::new();
    let env = fake.mimic_env(dir.path());
    let key = dir.path().join("state/mimic-key");
    let good = std::fs::read_to_string(&key).unwrap();
    std::fs::write(&key, "two words\n").unwrap();
    assert!(
        matches!(sync(&env).await, Outcome::Kept(why) if why.contains("does not hold a Mimic key"))
    );
    let mut swarm = f.swarm(T0);
    swarm.env = env.clone();
    let mut pass = MimicPass::default();
    pass.run(&swarm).await.unwrap();
    pass.run(&swarm).await.unwrap();
    assert!(
        !models_yml::file(&env).exists(),
        "nothing written from a broken key"
    );
    std::fs::write(&key, good).unwrap();
    pass.run(&swarm).await.unwrap();
    assert_eq!(listed(&env), ["a"]);
}
