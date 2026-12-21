#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! A vault node's windows against the fake `op` and `bw` and a [`FakePlatform`]: the window's transitions (one prompt
//! for concurrent unlocks, reuse while open, expiry, lock, keepalive failure, stop), Touch ID and its sheet fallbacks,
//! the blacklist matched by resolved ids and failing closed, and the SSH unlock socket's line protocol.

use std::sync::Arc;
use std::time::Duration;

use overlord_node_proto::Body;
use overlord_node_proto::vault::{
    Authenticate, ClosedWhy, Provider, VaultAnswer, VaultCall, VaultRefusal, VaultResultBody, Via,
    WINDOW_MIN_S, WindowInfo,
};
use tokio::sync::{Notify, mpsc};

use super::super::fake::{BW_PASSWORD, FakeUnlock, FakeVaultWorld, OP_PASSWORD, OP_TOKEN, Sent};
use super::super::platform::{HelperCapabilities, HelperRun, UnlockAnswer, unlock_answer};
use super::super::{
    KEEPALIVE_EVERY, NodeVault, REASON_MAX_CHARS, REASON_SHOWN_CHARS, unlock_socket,
};
use super::unlock_text;

const SESSION: &str = "SoggyHawking";

#[test]
fn the_unlock_text_says_its_duration_in_hours_and_minutes() {
    for (seconds, said) in [
        (30 * 60, "30 minutes"),
        (60 * 60, "1 hour"),
        (90 * 60, "1 hour 30 minutes"),
        (2 * 3600 + 60, "2 hours 1 minute"),
        (6 * 3600, "6 hours"),
    ] {
        let text = unlock_text("Ann", Provider::OnePassword, seconds, "deploy");
        assert!(
            text.starts_with(&format!("unlock 1Password for {said}\n")),
            "{seconds} s: {text}"
        );
    }
}

#[test]
fn the_unlock_text_cuts_a_long_reason_at_a_word() {
    let reason = "AWS admin for the sesame rollout, then the Railway secrets, then the DNS records of every zone";
    assert_eq!(
        unlock_text("FizzyMeitner", Provider::OnePassword, 3600, reason),
        "unlock 1Password for 1 hour\n\
         Requested by FizzyMeitner: \u{201C}AWS admin for the sesame rollout, then the Railway secrets…\u{201D}"
    );

    let unbroken = unlock_text(
        "Ann",
        Provider::OnePassword,
        WINDOW_MIN_S,
        &"x".repeat(REASON_MAX_CHARS + 50),
    );
    let quoted = unbroken
        .split_once('\u{201C}')
        .unwrap()
        .1
        .split_once('\u{201D}')
        .unwrap()
        .0;
    assert_eq!(quoted.chars().count(), REASON_SHOWN_CHARS);
    assert!(quoted.ends_with('…'), "{quoted}");
}

struct Rig {
    world: FakeVaultWorld,
    vault: Arc<NodeVault>,
    sent: mpsc::UnboundedReceiver<Body>,
}

async fn vault_node(world: FakeVaultWorld, how: Authenticate) -> Rig {
    let (tx, sent) = mpsc::unbounded_channel();
    let vault = world.vault_node(how, Arc::new(Sent(tx)));
    vault.probe().await;
    Rig { world, vault, sent }
}

/// A biometric vault node whose sealed passwords are both providers' right ones.
async fn biometric() -> Rig {
    let world = FakeVaultWorld::new();
    world.platform.hold(Provider::OnePassword, OP_PASSWORD);
    world.platform.hold(Provider::Bitwarden, BW_PASSWORD);
    vault_node(world, Authenticate::Biometric).await
}

/// A biometric vault node with `blacklist` as its blacklist file.
async fn blacklisted(blacklist: &str) -> Rig {
    let world = FakeVaultWorld::new();
    world.platform.hold(Provider::OnePassword, OP_PASSWORD);
    world.platform.hold(Provider::Bitwarden, BW_PASSWORD);
    std::fs::write(world.blacklist(), blacklist).unwrap();
    vault_node(world, Authenticate::Biometric).await
}

fn unlock_call(provider: Provider, duration_s: u32) -> VaultCall {
    VaultCall::Unlock {
        provider,
        duration_s,
        reason: "deploy the API".to_owned(),
        session: SESSION.to_owned(),
    }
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

fn unlocked(answer: VaultAnswer) -> (WindowInfo, bool) {
    match answer {
        VaultAnswer::Unlocked { window, reused } => (window, reused),
        other => panic!("not unlocked: {other:?}"),
    }
}

fn refusal(answer: &VaultAnswer) -> VaultRefusal {
    match answer {
        VaultAnswer::Refused { code, .. } => *code,
        other => panic!("not refused: {other:?}"),
    }
}

#[tokio::test]
async fn an_obsolete_grant_call_is_refused_unavailable_and_draws_no_prompt() {
    let rig = biometric().await;
    let before = rig.world.platform.calls().len();
    let calls = [
        VaultCall::Grant {
            provider: Provider::OnePassword,
            duration_s: 3600,
            reason: "deploy".to_owned(),
            session: SESSION.to_owned(),
            items: vec!["GitHub".to_owned()],
        },
        VaultCall::Search {
            grant: "g".to_owned(),
            query: "GitHub".to_owned(),
            session: Some(SESSION.to_owned()),
        },
        VaultCall::Resolve {
            grant: "g".to_owned(),
            refs: vec!["op://Private/GitHub/token".to_owned()],
            session: Some(SESSION.to_owned()),
        },
        VaultCall::Revoke {
            grant: "g".to_owned(),
            session: Some(SESSION.to_owned()),
        },
    ];
    for call in calls {
        assert_eq!(
            refusal(&rig.vault.answer(call).await),
            VaultRefusal::Unavailable
        );
    }
    assert_eq!(
        rig.world.platform.calls().len(),
        before,
        "a helper call was made"
    );
    assert_eq!(rig.vault.facts().windows, Vec::new());
}

fn values(answer: VaultAnswer) -> Vec<String> {
    match answer {
        VaultAnswer::Resolved { values } => values.into_iter().map(|v| v.value).collect(),
        other => panic!("not resolved: {other:?}"),
    }
}

fn titles(answer: &VaultAnswer) -> Vec<String> {
    match answer {
        VaultAnswer::Found { items } => items.iter().map(|i| i.item.clone()).collect(),
        other => panic!("not found: {other:?}"),
    }
}

async fn open(rig: &Rig, provider: Provider) -> WindowInfo {
    unlocked(rig.vault.answer(unlock_call(provider, 3600)).await).0
}

/// Until `ready`, on the real timer (the vault's own timers run on the fake clock).
async fn until(mut ready: impl FnMut() -> bool) {
    for _ in 0..5_000 {
        if ready() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    panic!("never ready");
}

/// The next unprompted `vault_result`'s answer.
async fn next_unprompted(rig: &mut Rig) -> VaultAnswer {
    let body = tokio::time::timeout(Duration::from_secs(10), rig.sent.recv())
        .await
        .expect("no frame within 10 s")
        .expect("the vault's uplink closed");
    match body {
        Body::VaultResult(VaultResultBody {
            request: None,
            answer,
        }) => answer,
        other => panic!("not unprompted: {other:?}"),
    }
}

fn calls_starting(rig: &Rig, prefix: &str) -> usize {
    rig.world
        .platform
        .calls()
        .iter()
        .filter(|c| c.starts_with(prefix))
        .count()
}

fn cli_calls(rig: &Rig, prefix: &str) -> usize {
    rig.world
        .log()
        .lines()
        .filter(|line| line.starts_with(prefix))
        .count()
}

#[tokio::test]
async fn a_vault_node_advertises_its_providers_the_window_calls_and_how_it_unlocks() {
    let rig = biometric().await;
    assert_eq!(
        rig.vault.facts().capabilities,
        [
            "vault:1password",
            "vault:bitwarden",
            "vault-unlock",
            "authenticate:biometric",
            "vault-create"
        ]
    );

    let world = FakeVaultWorld::new();
    world.platform.set_capabilities(None);
    let (tx, _sent) = mpsc::unbounded_channel();
    let silent = world.vault_node(Authenticate::Biometric, Arc::new(Sent(tx)));
    world.platform.set_capabilities(None);
    silent.probe().await;
    assert!(
        silent.facts().capabilities.is_empty(),
        "no helper answering: nothing advertised"
    );

    let ssh = vault_node(FakeVaultWorld::new(), Authenticate::Ssh).await;
    assert_eq!(
        ssh.vault.facts().capabilities,
        [
            "vault:1password",
            "vault:bitwarden",
            "vault-unlock",
            "authenticate:ssh"
        ]
    );
}

#[tokio::test]
async fn touch_id_opens_a_window_any_session_reads_through_until_its_deadline() {
    let mut rig = biometric().await;
    let (window, reused) = unlocked(
        rig.vault
            .answer(unlock_call(Provider::OnePassword, 3600))
            .await,
    );
    assert!(!reused);
    assert_eq!(window.via, Via::Biometric);
    assert_eq!(window.opened_by.as_deref(), Some(SESSION));
    assert_eq!(window.until_ts - window.opened_ts, 3600.0);
    assert_eq!(rig.vault.facts().windows, std::slice::from_ref(&window));
    assert_eq!(
        rig.world.platform.calls().last().unwrap(),
        "unlock 1password: unlock 1Password for 1 hour\nRequested by SoggyHawking: \u{201C}deploy the API\u{201D}"
    );
    let other_session = VaultCall::Read {
        refs: vec!["op://Private/GitHub/token".to_owned()],
        session: "Another".to_owned(),
    };
    assert_eq!(
        values(rig.vault.answer(other_session).await),
        ["ghp_FAKEVALUE0000000000000000001"]
    );
    assert!(!rig.world.log().contains(OP_PASSWORD));
    assert!(!rig.world.log().contains(OP_TOKEN));

    rig.world.clock.advance(Duration::from_secs(3600));
    assert_eq!(
        next_unprompted(&mut rig).await,
        VaultAnswer::WindowClosed {
            provider: Provider::OnePassword,
            why: ClosedWhy::Expired
        }
    );
    assert_eq!(rig.vault.facts().windows, Vec::new());
    assert_eq!(
        refusal(&rig.vault.answer(read(&["op://Private/GitHub/token"])).await),
        VaultRefusal::NoWindow
    );
    assert!(rig.world.log().contains("op signout --account USERUUID1"));
}

#[tokio::test]
async fn an_unlock_while_open_returns_the_window_without_a_prompt() {
    let rig = biometric().await;
    let first = open(&rig, Provider::OnePassword).await;
    let (again, reused) = unlocked(
        rig.vault
            .answer(unlock_call(Provider::OnePassword, 7200))
            .await,
    );
    assert!(reused);
    assert_eq!(again, first, "a longer window needs a lock first");
    assert_eq!(calls_starting(&rig, "unlock "), 1);
}

#[tokio::test]
async fn concurrent_unlocks_share_one_touch_id_prompt() {
    let rig = biometric().await;
    let finger = Arc::new(Notify::new());
    rig.world.platform.then_unlock(FakeUnlock::WaitFor(
        Arc::clone(&finger),
        OP_PASSWORD.to_owned(),
    ));
    let lead = tokio::spawn({
        let vault = Arc::clone(&rig.vault);
        async move { vault.answer(unlock_call(Provider::OnePassword, 3600)).await }
    });
    until(|| calls_starting(&rig, "unlock ") == 1).await;
    let joined = tokio::spawn({
        let vault = Arc::clone(&rig.vault);
        async move { vault.answer(unlock_call(Provider::OnePassword, 3600)).await }
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    finger.notify_one();
    let (lead, lead_reused) = unlocked(lead.await.unwrap());
    let (joined, joined_reused) = unlocked(joined.await.unwrap());
    assert_eq!(lead, joined);
    assert!(!lead_reused);
    assert!(joined_reused);
    assert_eq!(calls_starting(&rig, "unlock "), 1, "one prompt for both");
    assert_eq!(cli_calls(&rig, "op signin"), 1);
}

#[tokio::test]
async fn a_window_is_thirty_minutes_to_six_hours() {
    let rig = biometric().await;
    for duration_s in [WINDOW_MIN_S - 1, 6 * 3600 + 1] {
        assert_eq!(
            refusal(
                &rig.vault
                    .answer(unlock_call(Provider::OnePassword, duration_s))
                    .await
            ),
            VaultRefusal::Invalid
        );
    }
    assert_eq!(calls_starting(&rig, "unlock "), 0);
    open(&rig, Provider::Bitwarden).await;
}

#[tokio::test]
async fn touch_id_unusable_falls_back_to_the_sheet_and_a_cancel_does_not() {
    let rig = biometric().await;
    rig.world.platform.then_unlock(FakeUnlock::Unavailable);
    rig.world
        .platform
        .then_unlock(FakeUnlock::Password(OP_PASSWORD.to_owned()));
    let window = open(&rig, Provider::OnePassword).await;
    assert_eq!(window.via, Via::Password);
    assert_eq!(calls_starting(&rig, "sheet 1password"), 1);
    assert_eq!(
        calls_starting(&rig, "reseal"),
        0,
        "a sheet for a closed lid seals nothing"
    );

    rig.world.platform.then_unlock(FakeUnlock::Fail);
    rig.world
        .platform
        .then_unlock(FakeUnlock::Password(BW_PASSWORD.to_owned()));
    let window = open(&rig, Provider::Bitwarden).await;
    assert_eq!(
        window.via,
        Via::Password,
        "an age failure falls back to the sheet"
    );
    rig.vault
        .answer(VaultCall::Lock {
            provider: Provider::Bitwarden,
            session: "user".to_owned(),
        })
        .await;

    rig.world.platform.then_unlock(FakeUnlock::Cancel);
    assert_eq!(
        refusal(
            &rig.vault
                .answer(unlock_call(Provider::Bitwarden, 3600))
                .await
        ),
        VaultRefusal::Cancelled
    );
    assert_eq!(
        calls_starting(&rig, "sheet bitwarden"),
        1,
        "a cancelled Touch ID is the user's no: no sheet beyond the one the age failure drew"
    );
    rig.world.platform.then_unlock(FakeUnlock::TimeOut);
    assert_eq!(
        refusal(
            &rig.vault
                .answer(unlock_call(Provider::Bitwarden, 3600))
                .await
        ),
        VaultRefusal::TimedOut
    );
}

#[tokio::test]
async fn a_rekey_asks_on_the_sheet_and_seals_again_under_a_new_identity_once_signed_in() {
    let rig = biometric().await;
    rig.world.platform.then_unlock(FakeUnlock::Rekey);
    rig.world
        .platform
        .then_unlock(FakeUnlock::Password("typo".to_owned()));
    assert_eq!(
        refusal(
            &rig.vault
                .answer(unlock_call(Provider::OnePassword, 3600))
                .await
        ),
        VaultRefusal::SignInFailed
    );
    assert_eq!(calls_starting(&rig, "reseal"), 0, "a typo is never sealed");

    rig.world.platform.then_unlock(FakeUnlock::Rekey);
    rig.world
        .platform
        .then_unlock(FakeUnlock::Password(OP_PASSWORD.to_owned()));
    let window = open(&rig, Provider::OnePassword).await;
    assert_eq!(window.via, Via::Password);
    assert_eq!(calls_starting(&rig, "reseal 1password keygen"), 1);

    rig.world.platform.then_unlock(FakeUnlock::Rekey);
    rig.world.platform.then_unlock(FakeUnlock::Unavailable);
    assert_eq!(
        refusal(
            &rig.vault
                .answer(unlock_call(Provider::Bitwarden, 3600))
                .await
        ),
        VaultRefusal::Rekey
    );
}

#[tokio::test]
async fn a_stale_sealed_password_is_asked_once_on_the_sheet_and_sealed_again() {
    let rig = biometric().await;
    rig.world
        .platform
        .then_unlock(FakeUnlock::Password("old-password".to_owned()));
    rig.world
        .platform
        .then_unlock(FakeUnlock::Password(OP_PASSWORD.to_owned()));
    let window = open(&rig, Provider::OnePassword).await;
    assert_eq!(window.via, Via::Password);
    assert_eq!(calls_starting(&rig, "reseal 1password"), 1);
    assert_eq!(calls_starting(&rig, "reseal 1password keygen"), 0);
    assert_eq!(
        rig.world.platform.stored(Provider::OnePassword).as_deref(),
        Some(OP_PASSWORD)
    );
}

#[tokio::test]
async fn lock_closes_the_window_and_signs_out() {
    let rig = biometric().await;
    open(&rig, Provider::OnePassword).await;
    assert_eq!(
        rig.vault
            .answer(VaultCall::Lock {
                provider: Provider::OnePassword,
                session: "user".to_owned(),
            })
            .await,
        VaultAnswer::Locked {
            provider: Provider::OnePassword
        }
    );
    assert_eq!(rig.vault.facts().windows, Vec::new());
    assert!(rig.world.log().contains("op signout --account USERUUID1"));
    assert_eq!(
        refusal(
            &rig.vault
                .answer(find(Provider::OnePassword, "GitHub"))
                .await
        ),
        VaultRefusal::NoWindow
    );
    let (_, reused) = unlocked(
        rig.vault
            .answer(unlock_call(Provider::OnePassword, 3600))
            .await,
    );
    assert!(!reused, "after a lock the next unlock prompts again");
}

#[tokio::test]
async fn a_lock_while_unlocking_wins() {
    let rig = biometric().await;
    let finger = Arc::new(Notify::new());
    rig.world.platform.then_unlock(FakeUnlock::WaitFor(
        Arc::clone(&finger),
        OP_PASSWORD.to_owned(),
    ));
    let unlocking = tokio::spawn({
        let vault = Arc::clone(&rig.vault);
        async move { vault.answer(unlock_call(Provider::OnePassword, 3600)).await }
    });
    until(|| calls_starting(&rig, "unlock ") == 1).await;
    rig.vault
        .answer(VaultCall::Lock {
            provider: Provider::OnePassword,
            session: "user".to_owned(),
        })
        .await;
    finger.notify_one();
    assert_eq!(refusal(&unlocking.await.unwrap()), VaultRefusal::Cancelled);
    assert_eq!(rig.vault.facts().windows, Vec::new());
    assert!(
        rig.world.log().contains("op signout"),
        "the late session signs out"
    );
}

#[tokio::test]
async fn a_failed_keepalive_closes_the_window_failed() {
    let mut rig = biometric().await;
    open(&rig, Provider::OnePassword).await;
    until(|| rig.world.clock.sleepers() == 1).await;
    rig.world.sign_op_out();
    rig.world.clock.advance(KEEPALIVE_EVERY);
    assert_eq!(
        next_unprompted(&mut rig).await,
        VaultAnswer::WindowClosed {
            provider: Provider::OnePassword,
            why: ClosedWhy::Failed
        }
    );
    assert_eq!(rig.vault.facts().windows, Vec::new());
}

#[tokio::test]
async fn the_node_stopping_closes_every_window_stopped() {
    let mut rig = biometric().await;
    open(&rig, Provider::OnePassword).await;
    open(&rig, Provider::Bitwarden).await;
    rig.vault.close_all().await;
    let mut closed = vec![
        next_unprompted(&mut rig).await,
        next_unprompted(&mut rig).await,
    ];
    closed.sort_by_key(|a| format!("{a:?}"));
    assert_eq!(
        closed,
        [Provider::Bitwarden, Provider::OnePassword].map(|provider| VaultAnswer::WindowClosed {
            provider,
            why: ClosedWhy::Stopped
        })
    );
    assert_eq!(rig.vault.facts().windows, Vec::new());
}

#[tokio::test]
async fn only_a_biometric_vault_node_answers_unlock() {
    let ssh = vault_node(FakeVaultWorld::new(), Authenticate::Ssh).await;
    assert_eq!(
        refusal(
            &ssh.vault
                .answer(unlock_call(Provider::OnePassword, 3600))
                .await
        ),
        VaultRefusal::Unavailable
    );
}

const BLACKLIST: &str =
    "[1password]\nitems = [\"GH1\"]\nvaults = [\"v2\"]\n\n[bitwarden]\nitems = [\"bw-aws\"]\n";

#[tokio::test]
async fn a_blacklisted_item_is_refused_by_title_ref_or_id_ref_and_never_read() {
    let rig = blacklisted(BLACKLIST).await;
    open(&rig, Provider::OnePassword).await;
    for reference in [
        "op://Private/GitHub/token",
        "op://private/github/username",
        "op://v1/gh1/token",
        "op://Work/AWS prod/secret",
    ] {
        let answer = rig.vault.answer(read(&[reference])).await;
        assert_eq!(refusal(&answer), VaultRefusal::Blacklisted, "{reference}");
    }
    let mixed = read(&[
        "op://Private/GitHub Enterprise/token",
        "op://Private/GitHub/token",
    ]);
    assert_eq!(
        refusal(&rig.vault.answer(mixed).await),
        VaultRefusal::Blacklisted,
        "one blacklisted ref refuses the whole read"
    );
    assert_eq!(cli_calls(&rig, "op read"), 0, "nothing was read");
    assert_eq!(
        values(
            rig.vault
                .answer(read(&["op://Private/GitHub Enterprise/token"]))
                .await
        ),
        ["ghe_FAKEVALUE000002"]
    );
}

#[tokio::test]
async fn a_blacklisted_bitwarden_item_is_refused_and_another_read() {
    let rig = blacklisted(BLACKLIST).await;
    open(&rig, Provider::Bitwarden).await;
    assert_eq!(
        refusal(&rig.vault.answer(read(&["bw://bw-aws/password"])).await),
        VaultRefusal::Blacklisted
    );
    assert_eq!(
        values(rig.vault.answer(read(&["bw://bw-gh/username"])).await),
        ["octocat-bw"]
    );
}

#[tokio::test]
async fn a_search_leaves_blacklisted_items_out() {
    let rig = blacklisted(BLACKLIST).await;
    open(&rig, Provider::OnePassword).await;
    assert_eq!(
        titles(
            &rig.vault
                .answer(find(Provider::OnePassword, "GitHub"))
                .await
        ),
        ["GitHub Enterprise"]
    );
    assert!(
        titles(&rig.vault.answer(find(Provider::OnePassword, "AWS")).await)
            .iter()
            .all(|t| t != "AWS prod"),
        "a blacklisted vault's items are left out"
    );
    assert_eq!(
        cli_calls(&rig, "op item get gh1"),
        0,
        "a blacklisted item is never read"
    );
    open(&rig, Provider::Bitwarden).await;
    assert_eq!(
        titles(&rig.vault.answer(find(Provider::Bitwarden, "AWS")).await),
        Vec::<String>::new()
    );
}

#[tokio::test]
async fn a_malformed_blacklist_refuses_every_read_and_search() {
    let rig = blacklisted("[1password]\nitem = [\"gh1\"]\n").await;
    open(&rig, Provider::OnePassword).await;
    assert_eq!(
        refusal(
            &rig.vault
                .answer(read(&["op://Private/GitHub Enterprise/token"]))
                .await
        ),
        VaultRefusal::Blacklisted
    );
    assert_eq!(
        refusal(
            &rig.vault
                .answer(find(Provider::OnePassword, "GitHub"))
                .await
        ),
        VaultRefusal::Blacklisted
    );
    assert_eq!(cli_calls(&rig, "op read"), 0);
    assert_eq!(cli_calls(&rig, "op item"), 0);
}

#[tokio::test]
async fn a_read_naming_an_empty_field_is_refused_with_its_ref_and_fills_nothing() {
    let rig = biometric().await;
    open(&rig, Provider::OnePassword).await;
    let answer = rig
        .vault
        .answer(read(&[
            "op://Private/GitHub/token",
            "op://Private/GitHub/port",
        ]))
        .await;
    let VaultAnswer::Refused { code, detail } = answer else {
        panic!("an empty field must be refused, got {answer:?}");
    };
    assert_eq!(code, VaultRefusal::BadRef);
    assert!(
        detail.contains("op://Private/GitHub/port") && detail.contains("empty"),
        "the refusal names the empty ref: {detail}"
    );
    assert!(
        !detail.contains("ghp_FAKEVALUE"),
        "no value in a refusal: {detail}"
    );
}

#[tokio::test]
async fn a_ref_whose_item_cannot_be_resolved_is_never_read() {
    let rig = blacklisted(BLACKLIST).await;
    open(&rig, Provider::OnePassword).await;
    assert_eq!(
        refusal(
            &rig.vault
                .answer(read(&["op://Private/Nothing/token"]))
                .await
        ),
        VaultRefusal::BadRef
    );
    open(&rig, Provider::Bitwarden).await;
    assert_eq!(
        refusal(&rig.vault.answer(read(&["bw://bw-nothing/password"])).await),
        VaultRefusal::Blacklisted,
        "ids that cannot be resolved fail closed"
    );
    assert_eq!(cli_calls(&rig, "op read"), 0);
}

fn line(provider: &str, duration_s: u32, password: &str) -> Vec<u8> {
    serde_json::json!({"provider": provider, "duration_s": duration_s, "password": password})
        .to_string()
        .into_bytes()
}

#[tokio::test]
async fn an_ssh_login_opens_a_window_and_the_central_learns_it_unprompted() {
    let mut rig = vault_node(FakeVaultWorld::new(), Authenticate::Ssh).await;
    let answer =
        unlock_socket::answer_line(&rig.vault, &line("1password", 3600, OP_PASSWORD)).await;
    let answered: serde_json::Value = serde_json::from_str(&answer).unwrap();
    assert_eq!(answered["ok"], true, "{answer}");
    let until = answered["until"].as_i64().unwrap();
    match next_unprompted(&mut rig).await {
        VaultAnswer::Unlocked { window, reused } => {
            assert!(!reused);
            assert_eq!(window.via, Via::Ssh);
            assert_eq!(window.opened_by, None);
            #[allow(clippy::as_conversions, clippy::cast_possible_truncation)]
            let whole = window.until_ts.floor() as i64;
            assert_eq!(whole, until);
        }
        other => panic!("not unlocked: {other:?}"),
    }
    assert_eq!(
        values(rig.vault.answer(read(&["op://Private/GitHub/token"])).await),
        ["ghp_FAKEVALUE0000000000000000001"]
    );
    let again = unlock_socket::answer_line(&rig.vault, &line("1password", 3600, OP_PASSWORD)).await;
    assert!(again.contains("\"already_open\""), "{again}");
}

#[tokio::test]
async fn the_unlock_socket_refuses_what_does_not_fit_without_echoing_the_password() {
    let rig = vault_node(FakeVaultWorld::new(), Authenticate::Ssh).await;
    let canary = "NeverEchoed-canary";
    for (request, code) in [
        (line("1password", 3600, canary), "sign_in_failed"),
        (line("1password", 60, canary), "duration"),
        (line("lastpass", 3600, canary), "bad_request"),
        (line("1password", 3600, ""), "bad_request"),
        (
            format!("{{\"provider\":\"1password\",\"duration_s\":\"{canary}\",\"password\":\"{canary}\"}}")
                .into_bytes(),
            "bad_request",
        ),
        (canary.as_bytes().to_vec(), "bad_request"),
    ] {
        let answer = unlock_socket::answer_line(&rig.vault, &request).await;
        assert!(answer.contains(&format!("\"error\":\"{code}\"")), "{answer}");
        assert!(!answer.contains(canary), "the answer echoes the password: {answer}");
    }
    assert_eq!(rig.vault.facts().windows, Vec::new());
    assert!(!rig.world.log().contains(canary));

    let biometric = biometric().await;
    let answer =
        unlock_socket::answer_line(&biometric.vault, &line("1password", 3600, OP_PASSWORD)).await;
    assert!(answer.contains("\"provider_unavailable\""), "{answer}");
}

#[tokio::test]
async fn the_unlock_socket_is_mode_0600_and_answers_one_line() {
    use std::os::unix::fs::PermissionsExt as _;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let rig = vault_node(FakeVaultWorld::new(), Authenticate::Ssh).await;
    // A Unix socket's path must fit SUN_LEN: a short directory, as the platform tests' helper socket.
    let short = tempfile::tempdir_in("/tmp").unwrap();
    let path = short.path().join("unlock.sock");
    std::fs::write(&path, "stale").unwrap();
    let listener = unlock_socket::bind(&path).unwrap();
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let serving = tokio::spawn(unlock_socket::serve(
        listener,
        path.clone(),
        Arc::clone(&rig.vault),
    ));
    let mut stream = tokio::net::UnixStream::connect(&path).await.unwrap();
    let mut request = line("bitwarden", 1800, BW_PASSWORD);
    request.push(b'\n');
    stream.write_all(&request).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    assert!(answer.starts_with("{\"ok\":true"), "{answer}");
    assert!(answer.ends_with("}\n"));
    serving.abort();
}

#[test]
fn the_helper_s_unlock_exit_codes_map_to_answers() {
    let run = |code: i32, stdout: &str| HelperRun {
        code: Some(code),
        stdout: stdout.to_owned(),
        stderr: "age: no identity matched".to_owned(),
    };
    assert!(matches!(unlock_answer(run(0, "pw")), UnlockAnswer::Password(p) if p.expose() == "pw"));
    assert!(matches!(unlock_answer(run(1, "")), UnlockAnswer::Cancelled));
    assert!(matches!(unlock_answer(run(2, "")), UnlockAnswer::TimedOut));
    assert!(matches!(
        unlock_answer(run(4, "")),
        UnlockAnswer::Unavailable
    ));
    assert!(matches!(unlock_answer(run(5, "")), UnlockAnswer::Rekey));
    assert!(
        matches!(unlock_answer(run(6, "")), UnlockAnswer::Failed(why) if why.contains("no identity"))
    );
    assert!(matches!(unlock_answer(run(0, "")), UnlockAnswer::Failed(_)));
    assert_eq!(
        HelperCapabilities::parse(
            r#"{"biometric":true,"age":"/opt/homebrew/bin/age","providers":{"1password":{"sealed":true,"rekey":false},"bitwarden":{"sealed":false}}}"#
        )
        .unwrap(),
        HelperCapabilities {
            biometric: true,
            sealed: vec![Provider::OnePassword],
            host_exec: overlord_node_proto::host_exec::HostExecMode::Off,
            create: false,
        }
    );
    assert!(
        HelperCapabilities::parse(r#"{"biometric":true,"create":true}"#)
            .unwrap()
            .create,
        "a helper with approve-create says create:true"
    );
    assert!(HelperCapabilities::parse("not json").is_err());
}
