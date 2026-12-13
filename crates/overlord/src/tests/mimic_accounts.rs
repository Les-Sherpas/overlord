//! Mimic's account routes as overlordd calls them ([`crate::mimic::accounts`]): on a hub under `/control` with the
//! instance key, on the control API at its root with its token, and each refusal as what it means.

use overlord_testkit::World;
use serde_json::json;

use super::mimic_pool_support::{FakePool, POOL_KEY, PoolAccount, wired_pool};
use crate::mimic::MimicError;
use crate::mimic::accounts::{AccountChange, Accounts, AccountsError};

fn switch(enabled: bool) -> AccountChange {
    AccountChange {
        enabled: Some(enabled),
        label: None,
    }
}

fn world() -> World {
    let world = World::new();
    std::fs::create_dir_all(world.state_dir()).unwrap();
    world
}

fn account(id: &str, label: &str, enabled: bool) -> PoolAccount {
    PoolAccount {
        id: id.to_owned(),
        label: label.to_owned(),
        enabled,
    }
}

async fn sign_in(pool: &FakePool, accounts: &Accounts, label: Option<&str>) {
    let url = accounts.start_sign_in().await.unwrap();
    let state = url.rsplit("state=").next().unwrap();
    accounts
        .finish_sign_in(&format!("pasted-code#{state}"), label)
        .await
        .unwrap();
    assert!(
        pool.requests()
            .iter()
            .any(|r| r.path.ends_with("/oauth/finish"))
    );
}

#[tokio::test]
async fn on_a_hub_every_change_goes_under_control_with_the_instance_key() {
    let world = world();
    let pool = wired_pool(&world.env, "/control", &[("1", "Work")]);
    let accounts = Accounts::of(&world.env).unwrap();

    sign_in(&pool, &accounts, Some("Spare")).await;
    accounts.change("1", &switch(false)).await.unwrap();
    assert_eq!(
        pool.accounts(),
        vec![account("1", "Work", false), account("n2", "Spare", true)]
    );
    let rename = AccountChange {
        enabled: None,
        label: Some("Backup".to_owned()),
    };
    accounts.change("n2", &rename).await.unwrap();
    accounts
        .reorder(&["n2".to_owned(), "1".to_owned()])
        .await
        .unwrap();
    assert_eq!(
        pool.accounts(),
        vec![account("n2", "Backup", true), account("1", "Work", false)]
    );
    accounts.remove("n2").await.unwrap();
    assert_eq!(pool.accounts(), vec![account("1", "Work", false)]);

    let calls: Vec<(String, String)> = pool
        .requests()
        .into_iter()
        .map(|r| (r.method, r.path))
        .collect();
    let calls: Vec<(&str, &str)> = calls
        .iter()
        .map(|(m, p)| (m.as_str(), p.as_str()))
        .collect();
    assert_eq!(
        calls,
        vec![
            ("POST", "/control/oauth/start"),
            ("POST", "/control/oauth/finish"),
            ("PATCH", "/control/accounts/1"),
            ("PATCH", "/control/accounts/n2"),
            ("PUT", "/control/accounts/order"),
            ("DELETE", "/control/accounts/n2"),
        ]
    );
    let finish = &pool.requests()[1];
    assert_eq!(
        finish.body,
        json!({"code": "pasted-code#state-1", "label": "Spare"})
    );
    // Only the fields that change reach Mimic: a switch carries no name, a rename no switch.
    assert_eq!(pool.requests()[2].body, json!({"enabled": false}));
    assert_eq!(pool.requests()[3].body, json!({"label": "Backup"}));
    assert_eq!(pool.requests()[4].body, json!({"ids": ["n2", "1"]}));
}

#[tokio::test]
async fn on_this_hosts_control_api_the_changes_go_to_its_root() {
    let world = world();
    let pool = wired_pool(&world.env, "", &[("1", "Work")]);
    let accounts = Accounts::of(&world.env).unwrap();
    sign_in(&pool, &accounts, None).await;
    assert_eq!(
        pool.accounts(),
        vec![account("1", "Work", true), account("n2", "Anthropic", true)]
    );
    assert_eq!(pool.requests()[0].path, "/oauth/start");
    assert_eq!(
        pool.requests()[1].body,
        json!({"code": "pasted-code#state-1"})
    );
}

#[tokio::test]
async fn mimics_refusals_come_back_in_its_own_words_with_their_status() {
    let world = world();
    let pool = wired_pool(&world.env, "/control", &[("1", "Work")]);
    let accounts = Accounts::of(&world.env).unwrap();

    let nothing_pending = accounts
        .finish_sign_in("x#state-9", None)
        .await
        .unwrap_err();
    assert_eq!(
        nothing_pending,
        AccountsError::Refused {
            status: 400,
            message: "no oauth flow is pending".to_owned()
        }
    );
    accounts.start_sign_in().await.unwrap();
    let wrong_state = accounts
        .finish_sign_in("x#state-9", None)
        .await
        .unwrap_err();
    assert_eq!(
        wrong_state.to_string(),
        "Mimic: the pasted state does not match this sign-in"
    );
    let unknown = accounts.change("42", &switch(true)).await.unwrap_err();
    assert_eq!(
        unknown,
        AccountsError::Refused {
            status: 404,
            message: "no such account".to_owned()
        }
    );
    assert!(matches!(
        accounts.remove("42").await.unwrap_err(),
        AccountsError::Refused { status: 404, .. }
    ));
    let partial = accounts.reorder(&["1".to_owned(), "42".to_owned()]).await;
    assert_eq!(
        partial.unwrap_err().to_string(),
        "Mimic: the order must name every account once"
    );
    assert_eq!(pool.accounts(), vec![account("1", "Work", true)]);
}

#[tokio::test]
async fn a_mimic_without_account_routes_is_named_as_such() {
    let world = world();
    let pool = wired_pool(&world.env, "/control", &[("1", "Work")]);
    pool.serve_no_routes();
    let accounts = Accounts::of(&world.env).unwrap();
    let error = accounts.change("1", &switch(false)).await.unwrap_err();
    assert_eq!(error, AccountsError::NoRoutes { url: pool.url() });
    assert!(
        error.to_string().contains("serves no account routes"),
        "{error}"
    );
}

#[tokio::test]
async fn a_refused_key_and_a_mimic_not_set_up_are_mimic_errors() {
    let world = world();
    let pool = wired_pool(&world.env, "/control", &[("1", "Work")]);
    crate::mimic::config::write_key(&world.env, "sk-hub-another-key").unwrap();
    let refused = Accounts::of(&world.env)
        .unwrap()
        .remove("1")
        .await
        .unwrap_err();
    assert!(
        matches!(
            &refused,
            AccountsError::Mimic(MimicError::Status { status: 401, .. })
        ),
        "{refused:?}"
    );
    assert!(!refused.to_string().contains(POOL_KEY), "{refused}");
    assert_eq!(pool.accounts(), vec![account("1", "Work", true)]);

    let bare = self::world();
    assert!(matches!(
        Accounts::of(&bare.env).unwrap_err(),
        AccountsError::Mimic(MimicError::NotConfigured { .. })
    ));
}
