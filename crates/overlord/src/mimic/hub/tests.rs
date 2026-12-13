#![allow(clippy::unwrap_used, clippy::expect_used)]

use overlord_core::Env;
use overlord_testkit::fake_anthropic::{API_KEY, FakeAnthropic, refused_origin};

use super::{HubAdmin, Removal};
use crate::mimic::error::MimicError;

/// An overlordd whose Mimic is a fake hub that takes its key for instance admin.
fn hub() -> (tempfile::TempDir, FakeAnthropic, HubAdmin) {
    let fake = FakeAnthropic::start(&Env::for_tests());
    let dir = tempfile::tempdir().unwrap();
    let env = fake.mimic_env(dir.path());
    fake.serve_hub_instances(API_KEY);
    let admin = HubAdmin::of(&env).unwrap();
    (dir, fake, admin)
}

#[tokio::test]
async fn an_added_instance_holds_the_key_the_hub_minted_and_a_removed_one_none() {
    let (_dir, fake, admin) = hub();
    let key = admin.add("nd_1").await.unwrap();
    assert_eq!(fake.hub_instances().get("nd_1"), Some(&key));
    let request = fake.requests().pop().unwrap();
    assert_eq!(
        (request.method.as_str(), request.path.as_str()),
        ("POST", "/control/hub/instances")
    );
    assert_eq!(request.body, serde_json::json!({ "name": "nd_1" }));
    assert_eq!(
        request.headers.get("authorization").map(String::as_str),
        Some(format!("Bearer {API_KEY}").as_str())
    );

    let taken = admin.add("nd_1").await.unwrap_err();
    assert_eq!(taken.status(), Some(409), "{taken}");
    assert!(taken.report().contains("already exists"), "{taken}");

    assert_eq!(admin.remove("nd_1").await.unwrap(), Removal::Removed);
    assert!(fake.hub_instances().is_empty());
    assert_eq!(admin.remove("nd_1").await.unwrap(), Removal::Absent);
}

#[tokio::test]
async fn a_key_the_hub_refuses_or_that_is_no_admin_key_names_the_admin_key_overlord_needs() {
    let (dir, fake, admin) = hub();
    let node_key = admin.add("nd_1").await.unwrap();
    let env = fake.mimic_env(dir.path());
    crate::mimic::config::write_key(&env, &node_key).unwrap();
    let not_admin = HubAdmin::of(&env).unwrap();
    let refused = not_admin.add("nd_2").await.unwrap_err();
    assert!(
        matches!(refused, MimicError::NotAdmin { .. }),
        "{refused:?}"
    );
    assert_eq!(
        fake.requests().pop().map(|r| r.path),
        Some("/control/hub/instances".to_owned())
    );

    fake.serve_hub_instances("sk-hub-another-admin");
    for refused in [
        admin.add("nd_1").await.unwrap_err(),
        admin.remove("nd_1").await.unwrap_err(),
    ] {
        assert!(
            matches!(refused, MimicError::NotAdmin { .. }),
            "{refused:?}"
        );
        assert!(refused.report().contains("--admin"), "{refused}");
    }
}

#[tokio::test]
async fn a_mimic_without_instance_admin_is_told_apart_from_an_absent_instance() {
    let fake = FakeAnthropic::start(&Env::for_tests());
    let dir = tempfile::tempdir().unwrap();
    let admin = HubAdmin::of(&fake.mimic_env(dir.path())).unwrap();
    for refused in [
        admin.add("nd_1").await.unwrap_err(),
        admin.remove("nd_1").await.unwrap_err(),
    ] {
        assert!(
            matches!(refused, MimicError::NoInstanceAdmin { .. }),
            "{refused:?}"
        );
    }
}

#[tokio::test]
async fn a_hub_that_fails_or_does_not_answer_is_an_error_naming_its_address() {
    let (_dir, fake, admin) = hub();
    fake.fail_hub_instances(Some(500));
    let failed = admin.add("nd_1").await.unwrap_err();
    assert_eq!(failed.status(), Some(500), "{failed}");
    assert!(failed.report().contains("the hub failed"), "{failed}");
    assert!(fake.hub_instances().is_empty());

    let dir = tempfile::tempdir().unwrap();
    let env = fake.mimic_env(dir.path());
    let gone = refused_origin(&env);
    crate::config::daemon::DaemonFile::of(&env)
        .write(crate::mimic::config::URL_SETTING, &gone)
        .unwrap();
    let unreachable = HubAdmin::of(&env)
        .unwrap()
        .remove("nd_1")
        .await
        .unwrap_err();
    assert!(
        matches!(&unreachable, MimicError::Unreachable { url, .. } if *url == gone),
        "{unreachable:?}"
    );
}

#[test]
fn an_overlordd_without_mimic_has_no_hub_admin() {
    let dir = tempfile::tempdir().unwrap();
    let env = Env::for_tests().with(
        "OVERLORD_DAEMON_CONFIG",
        dir.path().join("overlordd.json").to_str().unwrap(),
    );
    assert!(matches!(
        HubAdmin::of(&env).unwrap_err(),
        MimicError::NotConfigured { .. }
    ));
}
