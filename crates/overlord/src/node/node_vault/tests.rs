#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! The node vault against the fake `op` and `bw` of `testdata/` and a [`FakePlatform`]: what a window finds and reads
//! through each CLI, that neither a find answer nor any CLI's argv carries a secret, and a linked vault node answering
//! the central.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::clock::FakeClock;
use overlord_db::testdb;

use overlord_node_proto::Body;
use overlord_node_proto::vault::{
    ClosedWhy, GRANT_DEFAULT_S, GRANT_ITEMS_MAX, GRANT_MAX_S, GRANT_MIN_S, GRANT_REFS_MAX,
    Provider, VaultAnswer, VaultCall, VaultRefusal, VaultResultBody,
};
use tokio::sync::{Notify, mpsc};

use super::cli::Tool;
use super::fake::{
    BW_CODE, BW_PASSWORD, BW_TOKEN, FIXTURE_VALUES, FakeApproval, FakeAsk, FakeVaultWorld,
    OP_PASSWORD, OP_TOKEN, Sent,
};
use super::{NodeVault, onepassword};
use crate::node::link::Links;
use crate::rpc::remote::fake_node::{FakeCaps, link_fake_vault_node};

/// The session the tests' calls come from.
const SESSION: &str = "SoggyHawking";

struct Rig {
    world: FakeVaultWorld,
    vault: Arc<NodeVault>,
}

async fn rig(world: FakeVaultWorld) -> Rig {
    let (tx, _sent) = mpsc::unbounded_channel();
    let vault = world.vault_node(Authenticate::Biometric, Arc::new(Sent(tx)));
    vault.probe().await;
    Rig { world, vault }
}

/// A rig whose helper holds both providers' right sealed passwords.
async fn holding() -> Rig {
    let world = FakeVaultWorld::new();
    world.platform.hold(Provider::OnePassword, OP_PASSWORD);
    world.platform.hold(Provider::Bitwarden, BW_PASSWORD);
    rig(world).await
}

fn find(provider: Provider, query: &str) -> VaultCall {
    VaultCall::Find {
        provider,
        query: query.to_owned(),
        session: SESSION.to_owned(),
    }
}

fn read(refs: &[&str]) -> VaultCall {
    VaultCall::Read {
        refs: refs.iter().map(|r| (*r).to_owned()).collect(),
        session: SESSION.to_owned(),
    }
}

/// The titles a `found` lists.
fn titles(answer: &VaultAnswer) -> Vec<String> {
    match answer {
        VaultAnswer::Found { items } => items.iter().map(|i| i.item.clone()).collect(),
        other => panic!("not found: {other:?}"),
    }
}

/// The values a `resolved` carries, in order.
fn values(answer: VaultAnswer) -> Vec<String> {
    match answer {
        VaultAnswer::Resolved { values } => values.into_iter().map(|v| v.value).collect(),
        other => panic!("not resolved: {other:?}"),
    }
}

/// Open `provider`'s window, panicking on anything but `unlocked`.
async fn open(rig: &Rig, provider: Provider) {
    let answer = rig
        .vault
        .answer(VaultCall::Unlock {
            provider,
            duration_s: 3600,
            reason: "deploy the API".to_owned(),
            session: SESSION.to_owned(),
        })
        .await;
    assert!(
        matches!(answer, VaultAnswer::Unlocked { .. }),
        "not unlocked: {answer:?}"
    );
}

#[tokio::test]
async fn advertises_a_provider_only_with_its_cli_and_account() {
    let no_op = rig(FakeVaultWorld::new().without(Tool::Op)).await;
    assert_eq!(
        no_op.vault.facts().capabilities,
        ["vault:bitwarden", "vault-unlock", "authenticate:biometric"]
    );
    let world = FakeVaultWorld::new();
    std::fs::write(world.home().join(".fake-bw-no-account"), "").unwrap();
    let no_bw_account = rig(world).await;
    assert_eq!(
        no_bw_account.vault.facts().capabilities,
        ["vault:1password", "vault-unlock", "authenticate:biometric"]
    );
}

#[test]
fn the_op_account_is_the_only_one_or_the_one_the_setting_names() {
    let two = r#"[{"user_uuid":"U1","email":"a@x.test"},{"user_uuid":"U2","email":"b@x.test","url":"b.1password.com"}]"#;
    assert!(onepassword::pick_account(two, None).is_err());
    assert_eq!(
        onepassword::pick_account(two, Some("b@x.test")).unwrap(),
        "U2"
    );
    assert_eq!(
        onepassword::pick_account(two, Some("b.1password.com")).unwrap(),
        "U2"
    );
    assert!(onepassword::pick_account(two, Some("c@x.test")).is_err());
    assert_eq!(
        onepassword::pick_account(r#"[{"user_uuid":"U1"}]"#, None).unwrap(),
        "U1"
    );
}

#[tokio::test]
async fn a_bitwarden_two_step_demand_asks_for_the_code() {
    let world = FakeVaultWorld::new();
    std::fs::write(world.home().join(".fake-bw-two-step"), "").unwrap();
    world.platform.hold(Provider::Bitwarden, BW_PASSWORD);
    world.platform.then_ask(FakeAsk::Give(BW_CODE.to_owned()));
    let rig = rig(world).await;
    open(&rig, Provider::Bitwarden).await;
    assert_eq!(
        rig.world
            .platform
            .calls()
            .iter()
            .filter(|c| c.starts_with("ask code"))
            .count(),
        1
    );
    assert!(rig.world.log().contains("--method 0 --code 123456"));
}

#[tokio::test]
async fn find_answers_refs_and_never_a_value() {
    let rig = holding().await;
    open(&rig, Provider::OnePassword).await;
    open(&rig, Provider::Bitwarden).await;

#[tokio::test]
async fn a_failed_keepalive_closes_every_grant_on_the_session_failed() {
    let mut rig = holding().await;
    let mine = open(&rig, Provider::OnePassword).await;
    let other = granted(
        &rig.vault
            .answer(grant_of(Provider::OnePassword, INTRUDER, &["GitHub"], 7200))
            .await,
    )
    .0;
    until(|| rig.world.clock.sleepers() == 2).await;
    rig.world.sign_op_out();
    rig.world.clock.advance(KEEPALIVE_EVERY);
    let mut closed = vec![next_closed(&mut rig).await, next_closed(&mut rig).await];
    closed.sort_by(|a, b| a.0.cmp(&b.0));
    let mut want = vec![(mine, ClosedWhy::Failed), (other, ClosedWhy::Failed)];
    want.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(closed, want);
    assert_eq!(rig.vault.facts().grants, Vec::new());
}

/// 1Password drops the shared session mid-grant (its 30-minute idle expiry, the Mac asleep past it): the next call is
/// refused `no_grant` saying the grant expired on the node, never with op's own error; every grant on the session
/// closes `failed`; and the next grant asks the user again and signs in anew, rather than handing out the dead one.
#[tokio::test]
async fn a_session_1password_dropped_mid_grant_closes_it_and_the_next_grant_signs_in_after_an_approval()
 {
    let mut rig = holding().await;
    let first = open(&rig, Provider::OnePassword).await;
    titles(&rig.vault.answer(search(&first, "GitHub")).await);
    rig.world.sign_op_out();
    match rig.vault.answer(search(&first, "GitHub")).await {
        VaultAnswer::Refused {
            code: VaultRefusal::NoGrant,
            detail,
        } => {
            assert!(detail.contains("expired on laptop"), "{detail}");
            assert!(!detail.contains("not currently signed in"), "{detail}");
        }
        other => panic!("not refused no_grant: {other:?}"),
    }
    assert_eq!(
        next_closed(&mut rig).await,
        (first.clone(), ClosedWhy::Failed)
    );
    assert_eq!(rig.vault.facts().grants, Vec::new());

    let second = open(&rig, Provider::OnePassword).await;
    assert_ne!(second, first);
    assert_eq!(calls_starting(&rig, "approve"), 2);
    assert_eq!(cli_calls(&rig, "op signin"), 2);
    rig.world.sign_op_out();
    let resolved = rig
        .vault
        .answer(resolve(&second, &["op://Private/GitHub/token"]))
        .await;
    let VaultAnswer::Found { items } = &exact else {
        panic!("{exact:?}")
    };
    assert_eq!(items.len(), 1);
    let refs: Vec<&str> = items[0]
        .fields
        .iter()
        .map(|f| f.reference.as_str())
        .collect();
    assert_eq!(
        refs,
        ["op://Private/GitHub/username", "op://Private/GitHub/token"]
    );

    let partial = rig.vault.answer(find(Provider::OnePassword, "git")).await;
    assert_eq!(titles(&partial), ["GitHub", "GitHub Enterprise"]);

    let of_bw = rig.vault.answer(find(Provider::Bitwarden, "GitHub")).await;
    let VaultAnswer::Found { items: bw_items } = &of_bw else {
        panic!("{of_bw:?}")
    };
    let refs: Vec<&str> = bw_items[0]
        .fields
        .iter()
        .map(|f| f.reference.as_str())
        .collect();
    assert_eq!(
        refs,
        [
            "bw://bw-gh/username",
            "bw://bw-gh/password",
            "bw://bw-gh/totp",
            "bw://bw-gh/uri",
            "bw://bw-gh/notes",
            "bw://bw-gh/api key"
        ]
    );

    for answer in [&exact, &partial, &of_bw] {
        let json = serde_json::to_string(answer).unwrap();
        for value in FIXTURE_VALUES {
            assert!(!json.contains(value), "{value} in {json}");
        }
    }
}

#[tokio::test]
async fn read_reads_each_ref_and_names_one_it_cannot() {
    let rig = holding().await;
    open(&rig, Provider::OnePassword).await;
    open(&rig, Provider::Bitwarden).await;

    let got = rig
        .vault
        .answer(read(&[
            "op://Private/GitHub/token",
            "op://Work/AWS prod/secret",
            "op://Loup Shared/AWS - Sherpas - Loup/secret key",
            "op://Loup Shared/AWS - Sherpas - Loup/one-time password",
            "op://Loup Shared/awsl1/one-time password",
        ]))
        .await;
    assert_eq!(
        values(got),
        [
            "ghp_FAKEVALUE0000000000000000001",
            "aws-secret-FAKE-VALUE-42",
            "aws-loup-secret-FAKE-55",
            "246810",
            "246810"
        ],
        "a one-time password field gives its code, never its otpauth seed"
    );

    let bw_refs: Vec<String> = ["password", "username", "totp", "notes", "uri", "api key"]
        .iter()
        .map(|f| format!("bw://bw-gh/{f}"))
        .collect();
    let bw_refs: Vec<&str> = bw_refs.iter().map(String::as_str).collect();
    let got = rig.vault.answer(read(&bw_refs)).await;
    assert_eq!(
        values(got),
        [
            "bw-pass-FAKE-VALUE-99",
            "octocat-bw",
            "424242",
            "bw-notes-FAKE-VALUE",
            "https://github.com/login",
            "bw-api-FAKE-VALUE-77"
        ]
    );

    let attachment = rig
        .vault
        .answer(read(&["op://Loup Shared/awsl1/cert.p12"]))
        .await;
    let VaultAnswer::Resolved { values: binary } = attachment else {
        panic!("{attachment:?}")
    };
    let (_, bytes) = crate::vault::value_of(binary.into_iter().next().unwrap()).unwrap();
    assert_eq!(
        bytes,
        (0..=255).collect::<Vec<u8>>(),
        "a binary attachment travels byte for byte"
    );

    for wrong in [
        "op://Private/GitHub/nothing",
        "op://Private",
        "bw://bw-gh/nothing",
    ] {
        let answer = rig.vault.answer(read(&[wrong])).await;
        let VaultAnswer::Refused { code, detail } = answer else {
            panic!("{answer:?}")
        };
        assert_eq!(code, VaultRefusal::BadRef, "{wrong}");
        assert!(detail.contains(wrong), "{detail}");
    }
}

#[tokio::test]
async fn no_cli_call_carries_a_master_password_or_a_token() {
    let rig = holding().await;
    for (provider, query, reference) in [
        (Provider::OnePassword, "github", "op://Private/GitHub/token"),
        (Provider::Bitwarden, "github", "bw://bw-gh/password"),
    ] {
        open(&rig, provider).await;
        rig.vault.answer(find(provider, query)).await;
        rig.vault.answer(read(&[reference])).await;
        rig.vault
            .answer(VaultCall::Lock {
                provider,
                session: SESSION.to_owned(),
            })
            .await;
    }
    let log = rig.world.log();
    assert!(log.lines().count() >= 10, "{log}");
    for line in log.lines() {
        for secret in [OP_PASSWORD, BW_PASSWORD, OP_TOKEN, BW_TOKEN]
            .into_iter()
            .chain(FIXTURE_VALUES)
        {
            assert!(!line.contains(secret), "{secret} in {line}");
        }
        let (argv, env) = line.split_once(" | env: ").unwrap();
        assert!(env.contains("OP_BIOMETRIC_UNLOCK_ENABLED"), "{line}");
        assert!(
            !env.contains("FAKE_VAULT_LOG=") && !env.contains('='),
            "{line}"
        );
        if argv.starts_with("bw ") && !argv.starts_with("bw status") {
            assert!(env.contains("BITWARDENCLI_APPDATA_DIR"), "{line}");
        }
        let with_password = argv.starts_with("bw login") || argv.starts_with("bw unlock");
        assert_eq!(
            env.contains("OVERLORD_BW_PASSWORD"),
            with_password,
            "{line}"
        );
    }
}

#[tokio::test]
async fn a_linked_vault_node_advertises_its_vault_and_answers_the_central() {
    let world = FakeVaultWorld::new();
    world.platform.hold(Provider::OnePassword, OP_PASSWORD);
    let links = Links::on_testdb(Arc::new(FakeClock::new(1_000.0)));
    let node = link_fake_vault_node(
        Arc::clone(&links),
        Arc::new(Mutex::new(testdb())),
        "laptop",
        FakeCaps::FULL,
        &world,
    )
    .await;
    let live = links.node_named("laptop").unwrap();
    assert_eq!(
        live.load.unwrap().capabilities,
        [
            "vault:1password",
            "vault:bitwarden",
            "vault-unlock",
            "authenticate:biometric"
        ]
    );
    let within = Duration::from_secs(420);
    let answer = links
        .vault_call(
            &live.id,
            VaultCall::Unlock {
                provider: Provider::OnePassword,
                duration_s: 3600,
                reason: "deploy the API".to_owned(),
                session: SESSION.to_owned(),
            },
            within,
        )
        .await
        .unwrap();
    let (id, _) = granted(&answer);
    assert_eq!(node.vault.as_ref().unwrap().facts().grants.len(), 1);
    let found = links
        .vault_call(&live.id, find(Provider::OnePassword, "github"), within)
        .await
        .unwrap();
    assert!(
        matches!(found, VaultAnswer::Found { ref items } if items.len() == 1),
        "{found:?}"
    );
    assert!(world.log().contains("op item list --format json"));

    let mixed = read(&["op://Private/GitHub/token", "bw://bw-gh/password"]);
    let refused = links.vault_call(&live.id, mixed, within).await.unwrap_err();
    assert!(
        refused.message().contains("names refs of one provider"),
        "the central refuses before sending: {refused:?}"
    );
    assert!(!world.log().contains("op read"));
    node.task.abort();
}
