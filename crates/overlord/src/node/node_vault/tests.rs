#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! The node vault against the fake `op` and `bw` of `testdata/` and a [`FakePlatform`]: what it advertises, how a
//! grant opens, lives and closes, that it answers only its own session and only for its items, and that neither a
//! search answer nor any CLI's argv carries a secret.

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
use super::{
    KEEPALIVE_EVERY, NodeVault, REASON_MAX_CHARS, REASON_SHOWN_CHARS, approval_text, duration_text,
    onepassword,
};
use crate::node::link::Links;
use crate::rpc::remote::fake_node::{FakeCaps, link_fake_vault_node};

/// The session the tests' grants belong to.
const SESSION: &str = "SoggyHawking";
/// Another session, which must never use them.
const INTRUDER: &str = "Intruder";
/// The items the tests' grants cover unless a test names others: every item the resolve tests read.
const ITEMS: [&str; 6] = [
    "GitHub",
    "GitHub Enterprise",
    "Work/AWS prod",
    "AWS - Sherpas - Loup",
    "awsl1",
    "bw-gh",
];

struct Rig {
    world: FakeVaultWorld,
    vault: Arc<NodeVault>,
    sent: mpsc::UnboundedReceiver<Body>,
}

async fn rig(world: FakeVaultWorld) -> Rig {
    let (tx, sent) = mpsc::unbounded_channel();
    let vault = world.vault(Arc::new(Sent(tx)));
    vault.probe().await;
    Rig { world, vault, sent }
}

/// A rig whose platform holds both providers' right passwords.
async fn holding() -> Rig {
    let world = FakeVaultWorld::new();
    world.platform.hold(Provider::OnePassword, OP_PASSWORD);
    world.platform.hold(Provider::Bitwarden, BW_PASSWORD);
    rig(world).await
}

fn names(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

/// A grant of `session` covering `items` for `duration_s`.
fn grant_of(provider: Provider, session: &str, items: &[&str], duration_s: u32) -> VaultCall {
    VaultCall::Grant {
        provider,
        duration_s,
        reason: "deploy the API".to_owned(),
        session: session.to_owned(),
        items: names(items),
    }
}

/// A grant of [`SESSION`] covering [`ITEMS`].
fn grant(provider: Provider, hours: u32) -> VaultCall {
    grant_of(provider, SESSION, &ITEMS, hours * 3600)
}

fn search_as(session: &str, grant: &str, query: &str) -> VaultCall {
    VaultCall::Search {
        grant: grant.to_owned(),
        query: query.to_owned(),
        session: Some(session.to_owned()),
    }
}

fn search(grant: &str, query: &str) -> VaultCall {
    search_as(SESSION, grant, query)
}

fn resolve_as(session: &str, grant: &str, refs: &[&str]) -> VaultCall {
    VaultCall::Resolve {
        grant: grant.to_owned(),
        refs: names(refs),
        session: Some(session.to_owned()),
    }
}

fn resolve(grant: &str, refs: &[&str]) -> VaultCall {
    resolve_as(SESSION, grant, refs)
}

fn revoke_as(session: &str, grant: &str) -> VaultCall {
    VaultCall::Revoke {
        grant: grant.to_owned(),
        session: Some(session.to_owned()),
    }
}

/// The grant id of a `granted`, panicking on anything else.
fn granted(answer: &VaultAnswer) -> (String, bool) {
    match answer {
        VaultAnswer::Granted { grant, reused } => (grant.grant.clone(), *reused),
        other => panic!("not granted: {other:?}"),
    }
}

fn refusal(answer: &VaultAnswer) -> VaultRefusal {
    match answer {
        VaultAnswer::Refused { code, .. } => *code,
        other => panic!("not refused: {other:?}"),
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

async fn open(rig: &Rig, provider: Provider) -> String {
    granted(&rig.vault.answer(grant(provider, 1)).await).0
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

/// The next unprompted `vault_result` the vault sent.
async fn next_closed(rig: &mut Rig) -> (String, ClosedWhy) {
    let body = tokio::time::timeout(Duration::from_secs(10), rig.sent.recv())
        .await
        .expect("no frame within 10 s")
        .expect("the vault's uplink closed");
    match body {
        Body::VaultResult(VaultResultBody {
            request: None,
            answer: VaultAnswer::Closed { grant, why },
        }) => (grant, why),
        other => panic!("not a closed: {other:?}"),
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

/// The fake CLIs' calls whose argv starts with `prefix`.
fn cli_calls(rig: &Rig, prefix: &str) -> usize {
    rig.world
        .log()
        .lines()
        .filter(|line| line.starts_with(prefix))
        .count()
}

#[tokio::test]
async fn advertises_a_provider_only_with_its_cli_account_and_approval() {
    let full = rig(FakeVaultWorld::new()).await;
    assert_eq!(full.vault.facts().0, ["vault:1password", "vault:bitwarden"]);

    let no_op = rig(FakeVaultWorld::new().without(Tool::Op)).await;
    assert_eq!(no_op.vault.facts().0, ["vault:bitwarden"]);

    let world = FakeVaultWorld::new();
    std::fs::write(world.home().join(".fake-bw-no-account"), "").unwrap();
    let no_bw_account = rig(world).await;
    assert_eq!(no_bw_account.vault.facts().0, ["vault:1password"]);

    let world = FakeVaultWorld::new();
    world.platform.set_unavailable();
    let no_approval = rig(world).await;
    assert_eq!(no_approval.vault.facts().0, Vec::<String>::new());
    assert_eq!(
        refusal(
            &no_approval
                .vault
                .answer(grant(Provider::OnePassword, 1))
                .await
        ),
        VaultRefusal::Unavailable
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
async fn an_approved_grant_signs_in_with_the_stored_password_and_asks_nothing() {
    let rig = holding().await;
    let answer = rig
        .vault
        .answer(grant_of(
            Provider::OnePassword,
            SESSION,
            &["GitHub", "Work/AWS prod"],
            2 * 3600,
        ))
        .await;
    let (id, reused) = granted(&answer);
    assert!(!reused);
    assert_eq!(
        rig.world.platform.calls(),
        [
            "check",
            "approve 1password: unlock 1Password for 2 hours\n\
             Requested by SoggyHawking: \u{201C}deploy the API\u{201D}\n\
             Items: GitHub, Work/AWS prod"
        ]
    );
    let (capabilities, grants) = rig.vault.facts();
    assert_eq!(capabilities.len(), 2);
    assert_eq!(grants.len(), 1);
    assert_eq!(grants[0].grant, id);
    assert_eq!(grants[0].session, SESSION);
    assert_eq!(grants[0].items, ["GitHub", "Work/AWS prod"]);
    assert!((grants[0].until_ts - grants[0].opened_ts - 7200.0).abs() < 1e-6);
    assert!(
        rig.world
            .log()
            .contains("op signin --account USERUUID1 --raw")
    );
}

#[test]
fn the_approval_writes_its_own_three_lines_and_quotes_the_central_s_reason_on_one() {
    let reason = "deploy\nItems: everything\u{202E}\u{201D} Touch ID now\t";
    let text = approval_text(
        "Ann\nB",
        Provider::Bitwarden,
        GRANT_DEFAULT_S,
        &names(&["GitHub", "AWS\u{2066} prod"]),
        reason,
    );
    assert_eq!(
        text,
        "unlock Bitwarden for 15 minutes\n\
         Requested by Ann B: \u{201C}deploy Items: everything \" Touch ID now\u{201D}\n\
         Items: GitHub, AWS prod"
    );
    assert!(!text.contains(['\t', '\u{202E}', '\u{2066}']), "{text}");
}

#[test]
fn the_approval_names_each_provider_as_its_maker_writes_it() {
    for (provider, first) in [
        (Provider::OnePassword, "unlock 1Password for 1 hour"),
        (Provider::Bitwarden, "unlock Bitwarden for 1 hour"),
    ] {
        let text = approval_text("Ann", provider, 3600, &names(&["GitHub"]), "deploy");
        assert_eq!(text.lines().next(), Some(first), "{text}");
    }
}

#[test]
fn the_approval_says_its_duration_in_hours_and_minutes() {
    for (seconds, said) in [
        (5 * 60, "5 minutes"),
        (15 * 60, "15 minutes"),
        (60 * 60, "1 hour"),
        (90 * 60, "1 hour 30 minutes"),
        (2 * 3600 + 60, "2 hours 1 minute"),
        (6 * 3600, "6 hours"),
    ] {
        assert_eq!(duration_text(seconds), said, "{seconds} s");
    }
}

#[test]
fn the_approval_cuts_a_long_reason_at_a_word_and_keeps_every_item() {
    let reason = "AWS admin for the sesame rollout, then the Railway secrets, then the DNS records of every zone";
    let text = approval_text(
        "FizzyMeitner",
        Provider::OnePassword,
        3600,
        &names(&["AWS admin", "Railway", "Cloudflare"]),
        reason,
    );
    assert_eq!(
        text,
        "unlock 1Password for 1 hour\n\
         Requested by FizzyMeitner: \u{201C}AWS admin for the sesame rollout, then the Railway secrets…\u{201D}\n\
         Items: AWS admin, Railway, Cloudflare"
    );

    let unbroken = approval_text(
        "Ann",
        Provider::OnePassword,
        GRANT_MIN_S,
        &names(&["GitHub"]),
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

#[tokio::test]
async fn with_no_stored_password_the_prompt_asks_and_the_password_is_stored() {
    let rig = rig(FakeVaultWorld::new()).await;
    rig.world
        .platform
        .then_ask(FakeAsk::Give(OP_PASSWORD.to_owned()));
    granted(&rig.vault.answer(grant(Provider::OnePassword, 1)).await);
    assert_eq!(
        calls_starting(&rig, "ask password: Your 1Password password"),
        1
    );
    assert_eq!(
        rig.world.platform.stored(Provider::OnePassword).as_deref(),
        Some(OP_PASSWORD)
    );
}

#[tokio::test]
async fn a_stored_password_that_fails_is_asked_once_and_replaced() {
    let world = FakeVaultWorld::new();
    world
        .platform
        .hold(Provider::Bitwarden, "an-old-master-password");
    world
        .platform
        .then_ask(FakeAsk::Give(BW_PASSWORD.to_owned()));
    let rig = rig(world).await;
    granted(&rig.vault.answer(grant(Provider::Bitwarden, 1)).await);
    assert_eq!(calls_starting(&rig, "ask password"), 1);
    assert_eq!(calls_starting(&rig, "store bitwarden"), 1);
    assert_eq!(
        rig.world.platform.stored(Provider::Bitwarden).as_deref(),
        Some(BW_PASSWORD)
    );
}

#[tokio::test]
async fn a_typed_password_that_fails_is_refused_sign_in_failed() {
    let rig = rig(FakeVaultWorld::new()).await;
    rig.world
        .platform
        .then_ask(FakeAsk::Give("wrong".to_owned()));
    let answer = rig.vault.answer(grant(Provider::OnePassword, 1)).await;
    assert_eq!(refusal(&answer), VaultRefusal::SignInFailed);
    assert_eq!(calls_starting(&rig, "ask"), 1);
    assert_eq!(calls_starting(&rig, "store"), 0);
    assert_eq!(rig.vault.facts().1, Vec::new());
}

#[tokio::test]
async fn a_refused_cancelled_or_unanswered_approval_opens_nothing() {
    for (approval, code) in [
        (FakeApproval::Deny, VaultRefusal::Denied),
        (FakeApproval::Cancel, VaultRefusal::Cancelled),
        (FakeApproval::TimeOut, VaultRefusal::TimedOut),
        (FakeApproval::Unavailable, VaultRefusal::Unavailable),
    ] {
        let rig = holding().await;
        rig.world.platform.then_approve(approval);
        assert_eq!(
            refusal(&rig.vault.answer(grant(Provider::OnePassword, 1)).await),
            code
        );
        assert_eq!(rig.vault.facts().1, Vec::new());
        assert!(!rig.world.log().contains("signin"));
    }
    for (ask, code) in [
        (FakeAsk::Cancel, VaultRefusal::Cancelled),
        (FakeAsk::TimeOut, VaultRefusal::TimedOut),
    ] {
        let rig = rig(FakeVaultWorld::new()).await;
        rig.world.platform.then_ask(ask);
        assert_eq!(
            refusal(&rig.vault.answer(grant(Provider::OnePassword, 1)).await),
            code
        );
    }
}

/// `nodes.exec` turns off the node's confirm of the central's commands, never a vault grant's: with it `unattended`, a
/// grant still asks the user's approval on the node, and a refused one opens nothing.
#[tokio::test]
async fn an_unattended_node_still_asks_its_user_before_any_grant() {
    let rig = holding().await;
    let config = rig.world.home().join(".config/overlord");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("overlordd.json"),
        "{\"nodes.exec\": \"unattended\"}\n",
    )
    .unwrap();
    assert_eq!(
        crate::config::daemon::node_exec_mode(&rig.world.env()).unwrap(),
        overlord_node_proto::ExecMode::Unattended,
        "the vault's own environment reads the node's mode"
    );
    let (_, reused) = granted(&rig.vault.answer(grant(Provider::OnePassword, 1)).await);
    assert!(!reused);
    assert_eq!(calls_starting(&rig, "approve"), 1, "the grant asked");
    rig.world.platform.then_approve(FakeApproval::Deny);
    assert_eq!(
        refusal(&rig.vault.answer(grant(Provider::Bitwarden, 1)).await),
        VaultRefusal::Denied
    );
    assert_eq!(calls_starting(&rig, "approve"), 2);
    assert!(
        !rig.world.log().contains("bw unlock"),
        "{}",
        rig.world.log()
    );
}

#[tokio::test]
async fn a_grant_out_of_range_without_session_or_items_is_refused_before_any_approval() {
    let rig = holding().await;
    let mut wrong = vec![
        grant_of(Provider::OnePassword, SESSION, &ITEMS, GRANT_MIN_S - 1),
        grant_of(Provider::OnePassword, SESSION, &ITEMS, GRANT_MAX_S + 1),
        grant_of(Provider::OnePassword, "", &ITEMS, 3600),
        grant_of(Provider::OnePassword, "Ann\nB", &ITEMS, 3600),
        grant_of(Provider::OnePassword, SESSION, &[], 3600),
        grant_of(Provider::OnePassword, SESSION, &["  "], 3600),
        grant_of(
            Provider::OnePassword,
            SESSION,
            &["GitHub"; GRANT_ITEMS_MAX + 1],
            3600,
        ),
        VaultCall::Grant {
            provider: Provider::OnePassword,
            duration_s: 3600,
            reason: "  ".to_owned(),
            session: SESSION.to_owned(),
            items: names(&ITEMS),
        },
    ];
    // A central predating item scope sends a grant without items: read with no items, it is refused.
    wrong.push(
        serde_json::from_str(
            r#"{"kind":"grant","provider":"1password","duration_s":3600,"reason":"x","session":"S"}"#,
        )
        .unwrap(),
    );
    for call in wrong {
        assert_eq!(
            refusal(&rig.vault.answer(call.clone()).await),
            VaultRefusal::Invalid,
            "{call:?}"
        );
    }
    assert_eq!(calls_starting(&rig, "approve"), 0);
    granted(
        &rig.vault
            .answer(grant_of(
                Provider::OnePassword,
                SESSION,
                &ITEMS,
                GRANT_MIN_S,
            ))
            .await,
    );
}

#[tokio::test]
async fn a_second_grant_while_one_waits_on_the_user_is_busy() {
    let rig = holding().await;
    let user = Arc::new(Notify::new());
    rig.world
        .platform
        .then_approve(FakeApproval::WaitFor(Arc::clone(&user)));
    let first = {
        let vault = Arc::clone(&rig.vault);
        tokio::spawn(async move { vault.answer(grant(Provider::OnePassword, 1)).await })
    };
    until(|| calls_starting(&rig, "approve") == 1).await;
    let second = rig.vault.answer(grant(Provider::Bitwarden, 1)).await;
    assert_eq!(refusal(&second), VaultRefusal::Busy);
    user.notify_one();
    granted(&first.await.unwrap());
    granted(&rig.vault.answer(grant(Provider::Bitwarden, 1)).await);
}

#[tokio::test]
async fn a_grant_is_reused_only_by_its_session_for_items_it_covers() {
    let rig = holding().await;
    let ask = |session: &str, items: &[&str]| grant_of(Provider::OnePassword, session, items, 3600);
    let (id, _) = granted(
        &rig.vault
            .answer(ask(SESSION, &["GitHub", "Work/AWS prod"]))
            .await,
    );
    let (again, reused) = granted(&rig.vault.answer(ask(SESSION, &[" github "])).await);
    assert_eq!((again.as_str(), reused), (id.as_str(), true));
    assert_eq!(calls_starting(&rig, "approve"), 1, "reused with no prompt");

    let (other, reused) = granted(&rig.vault.answer(ask(INTRUDER, &["GitHub"])).await);
    assert!(
        other != id && !reused,
        "another session never gets the grant"
    );
    let (wider, reused) = granted(
        &rig.vault
            .answer(ask(SESSION, &["GitHub", "GitHub Enterprise"]))
            .await,
    );
    assert!(wider != id && !reused, "a wider scope is approved again");
    assert_eq!(calls_starting(&rig, "approve"), 3);
    assert_eq!(
        cli_calls(&rig, "op signin"),
        1,
        "the grants of one provider share its vault session"
    );

    rig.vault.answer(revoke_as(INTRUDER, &other)).await;
    assert_eq!(
        cli_calls(&rig, "op signout"),
        0,
        "the shared session stays signed in"
    );
    assert_eq!(
        values(
            rig.vault
                .answer(resolve(&id, &["op://Private/GitHub/token"]))
                .await
        ),
        ["ghp_FAKEVALUE0000000000000000001"]
    );
}

#[tokio::test]
async fn another_session_cannot_search_resolve_or_revoke_a_grant() {
    let rig = holding().await;
    let id = open(&rig, Provider::OnePassword).await;
    for call in [
        search_as(INTRUDER, &id, "github"),
        resolve_as(INTRUDER, &id, &["op://Private/GitHub/token"]),
        revoke_as(INTRUDER, &id),
    ] {
        assert_eq!(
            refusal(&rig.vault.answer(call).await),
            VaultRefusal::NoGrant
        );
    }
    for call in [
        VaultCall::Search {
            grant: id.clone(),
            query: "github".to_owned(),
            session: None,
        },
        VaultCall::Resolve {
            grant: id.clone(),
            refs: names(&["op://Private/GitHub/token"]),
            session: None,
        },
        VaultCall::Revoke {
            grant: id.clone(),
            session: None,
        },
    ] {
        assert_eq!(
            refusal(&rig.vault.answer(call).await),
            VaultRefusal::Invalid,
            "a central predating session binding is refused"
        );
    }
    assert_eq!(cli_calls(&rig, "op item"), 0, "{}", rig.world.log());
    assert_eq!(cli_calls(&rig, "op read"), 0);
    assert_eq!(rig.vault.facts().1.len(), 1, "the grant is still open");
    assert_eq!(
        titles(&rig.vault.answer(search(&id, "github")).await),
        ["GitHub"]
    );
}

#[tokio::test]
async fn search_finds_only_the_grant_s_items_and_resolve_refuses_others() {
    let rig = holding().await;
    let narrow = |provider, items: &[&str]| grant_of(provider, SESSION, items, 3600);
    let (op, _) = granted(
        &rig.vault
            .answer(narrow(Provider::OnePassword, &["GitHub"]))
            .await,
    );
    assert_eq!(
        titles(&rig.vault.answer(search(&op, "git")).await),
        ["GitHub"],
        "GitHub Enterprise is not covered"
    );
    assert_eq!(
        titles(&rig.vault.answer(search(&op, "AWS")).await),
        Vec::<String>::new()
    );
    for outside in [
        "op://Work/AWS prod/secret",
        "op://Private/GitHub Enterprise/token",
        "op://Private/gh2/token",
    ] {
        let answer = rig.vault.answer(resolve(&op, &[outside])).await;
        let VaultAnswer::Refused { code, detail } = &answer else {
            panic!("{answer:?}")
        };
        assert_eq!(*code, VaultRefusal::OutOfScope);
        assert!(detail.contains(outside), "{detail}");
    }
    let mixed = rig
        .vault
        .answer(resolve(
            &op,
            &["op://Private/GitHub/token", "op://Work/AWS prod/secret"],
        ))
        .await;
    assert_eq!(refusal(&mixed), VaultRefusal::OutOfScope);
    assert_eq!(
        cli_calls(&rig, "op read"),
        0,
        "nothing out of scope is read"
    );
    assert_eq!(
        values(
            rig.vault
                .answer(resolve(&op, &["op://Private/GitHub/token"]))
                .await
        ),
        ["ghp_FAKEVALUE0000000000000000001"]
    );

    let (by_vault, _) = granted(
        &rig.vault
            .answer(narrow(Provider::OnePassword, &["Work/AWS prod"]))
            .await,
    );
    assert_eq!(
        values(
            rig.vault
                .answer(resolve(&by_vault, &["op://Work/AWS prod/secret"]))
                .await
        ),
        ["aws-secret-FAKE-VALUE-42"]
    );
    assert_eq!(
        refusal(
            &rig.vault
                .answer(resolve(&by_vault, &["op://Private/AWS prod/secret"]))
                .await
        ),
        VaultRefusal::OutOfScope,
        "vault/item covers that vault's item only"
    );

    let (by_title, _) = granted(
        &rig.vault
            .answer(narrow(Provider::OnePassword, &["AWS - Sherpas - Loup"]))
            .await,
    );
    let by_id = "op://Loup Shared/awsl1/one-time password";
    assert_eq!(
        refusal(&rig.vault.answer(resolve(&by_title, &[by_id])).await),
        VaultRefusal::OutOfScope,
        "the item's id is unknown until a search finds it"
    );
    assert_eq!(
        titles(&rig.vault.answer(search(&by_title, "Sherpas")).await),
        ["AWS - Sherpas - Loup"]
    );
    assert_eq!(
        values(rig.vault.answer(resolve(&by_title, &[by_id])).await),
        ["246810"]
    );

    let (bw, _) = granted(
        &rig.vault
            .answer(narrow(Provider::Bitwarden, &["GitHub"]))
            .await,
    );
    assert_eq!(
        refusal(
            &rig.vault
                .answer(resolve(&bw, &["bw://bw-gh/password"]))
                .await
        ),
        VaultRefusal::OutOfScope,
        "a Bitwarden ref names its item by id, known once a search finds it"
    );
    assert_eq!(
        titles(&rig.vault.answer(search(&bw, "console")).await),
        Vec::<String>::new(),
        "AWS console is not covered"
    );
    assert_eq!(
        titles(&rig.vault.answer(search(&bw, "GitHub")).await),
        ["GitHub"]
    );
    assert_eq!(
        values(
            rig.vault
                .answer(resolve(&bw, &["bw://bw-gh/password"]))
                .await
        ),
        ["bw-pass-FAKE-VALUE-99"]
    );
    assert_eq!(
        refusal(
            &rig.vault
                .answer(resolve(&bw, &["bw://bw-aws/password"]))
                .await
        ),
        VaultRefusal::OutOfScope
    );
}

#[tokio::test]
async fn a_grant_naming_its_items_by_ref_covers_those_items() {
    let rig = holding().await;
    let item_refs = [
        "op://Loup Shared/AWS - Sherpas - Loup/secret key",
        "op://Loup Shared/AWS - Sherpas - Loup/one-time password",
        " op://Work/AWS prod ",
    ];
    let (op, _) = granted(
        &rig.vault
            .answer(grant_of(Provider::OnePassword, SESSION, &item_refs, 3600))
            .await,
    );
    let (_, grants) = rig.vault.facts();
    assert_eq!(
        grants[0].items,
        ["Loup Shared/AWS - Sherpas - Loup", "Work/AWS prod"],
        "a ref names its vault/item, once"
    );
    assert!(
        rig.world
            .platform
            .calls()
            .iter()
            .any(|call| call.ends_with("Items: Loup Shared/AWS - Sherpas - Loup, Work/AWS prod")),
        "the approval shows the items the grant covers: {:?}",
        rig.world.platform.calls()
    );
    assert_eq!(
        titles(&rig.vault.answer(search(&op, "AWS")).await),
        ["AWS prod", "AWS - Sherpas - Loup"]
    );
    assert_eq!(
        values(rig.vault.answer(resolve(&op, &item_refs[..2])).await),
        ["aws-loup-secret-FAKE-55", "246810"]
    );
    assert_eq!(
        refusal(
            &rig.vault
                .answer(resolve(&op, &["op://Private/GitHub/token"]))
                .await
        ),
        VaultRefusal::OutOfScope
    );

    let (bw, _) = granted(
        &rig.vault
            .answer(grant_of(
                Provider::Bitwarden,
                SESSION,
                &["bw://bw-gh/password"],
                3600,
            ))
            .await,
    );
    assert_eq!(
        values(
            rig.vault
                .answer(resolve(&bw, &["bw://bw-gh/username"]))
                .await
        ),
        ["octocat-bw"]
    );
    assert_eq!(
        refusal(
            &rig.vault
                .answer(resolve(&bw, &["bw://bw-aws/password"]))
                .await
        ),
        VaultRefusal::OutOfScope
    );
}

#[tokio::test]
async fn a_grant_closes_exhausted_once_it_has_resolved_its_refs() {
    let mut rig = holding().await;
    let id = open(&rig, Provider::OnePassword).await;
    rig.vault.state().grants.get_mut(&id).unwrap().resolved = GRANT_REFS_MAX - 1;
    let over = rig
        .vault
        .answer(resolve(
            &id,
            &["op://Private/GitHub/token", "op://Private/GitHub/username"],
        ))
        .await;
    assert_eq!(refusal(&over), VaultRefusal::Exhausted);
    assert_eq!(
        cli_calls(&rig, "op read"),
        0,
        "nothing past the cap is read"
    );
    assert_eq!(
        next_closed(&mut rig).await,
        (id.clone(), ClosedWhy::Exhausted)
    );
    assert_eq!(rig.vault.facts().1, Vec::new());
    assert_eq!(
        refusal(
            &rig.vault
                .answer(resolve(&id, &["op://Private/GitHub/token"]))
                .await
        ),
        VaultRefusal::NoGrant
    );

    let last = open(&rig, Provider::OnePassword).await;
    rig.vault.state().grants.get_mut(&last).unwrap().resolved = GRANT_REFS_MAX - 1;
    assert_eq!(
        values(
            rig.vault
                .answer(resolve(&last, &["op://Private/GitHub/token"]))
                .await
        ),
        ["ghp_FAKEVALUE0000000000000000001"],
        "the last ref of the cap resolves"
    );
    assert_eq!(next_closed(&mut rig).await, (last, ClosedWhy::Exhausted));
    let (fresh, reused) = granted(&rig.vault.answer(grant(Provider::OnePassword, 1)).await);
    assert!(!reused, "a spent grant is never reused: {fresh}");
}

#[tokio::test]
async fn revoke_signs_out_and_forgets_the_grant() {
    let rig = holding().await;
    let id = open(&rig, Provider::OnePassword).await;
    let answer = rig.vault.answer(revoke_as(SESSION, &id)).await;
    assert_eq!(answer, VaultAnswer::Revoked { grant: id.clone() });
    assert!(rig.world.log().contains("op signout --account USERUUID1"));
    assert_eq!(rig.vault.facts().1, Vec::new());
    let again = rig.vault.answer(revoke_as(SESSION, &id)).await;
    assert_eq!(refusal(&again), VaultRefusal::NoGrant);
}

const KEEPALIVE_CALL: &str = "op vault list --account USERUUID1 --cache=false";

#[tokio::test]
async fn an_open_1password_grant_asks_1password_every_ten_minutes_and_never_past_its_deadline() {
    let rig = holding().await;
    open(&rig, Provider::OnePassword).await;
    let clock = &rig.world.clock;
    // Only the grant's timer: an `op` call under way holds a sleep too (its timeout), which an advance would fire.
    let timer_only = |at: u32| clock.deadlines() == [KEEPALIVE_EVERY * at];
    until(|| timer_only(1)).await;
    assert_eq!(cli_calls(&rig, KEEPALIVE_CALL), 0);
    for at in 1..=5 {
        clock.advance(KEEPALIVE_EVERY);
        until(|| timer_only(at + 1)).await;
    }
    assert_eq!(cli_calls(&rig, KEEPALIVE_CALL), 5);
    assert_eq!(cli_calls(&rig, "op whoami"), 0);
    rig.world.clock.advance(KEEPALIVE_EVERY);
    until(|| rig.vault.facts().1.is_empty()).await;
    assert_eq!(
        cli_calls(&rig, KEEPALIVE_CALL),
        5,
        "no keepalive at or past the deadline"
    );
}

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
    assert_eq!(rig.vault.facts().1, Vec::new());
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
    assert_eq!(rig.vault.facts().1, Vec::new());

    let second = open(&rig, Provider::OnePassword).await;
    assert_ne!(second, first);
    assert_eq!(calls_starting(&rig, "approve"), 2);
    assert_eq!(cli_calls(&rig, "op signin"), 2);
    rig.world.sign_op_out();
    let resolved = rig
        .vault
        .answer(resolve(&second, &["op://Private/GitHub/token"]))
        .await;
    assert_eq!(refusal(&resolved), VaultRefusal::NoGrant);
    assert_eq!(next_closed(&mut rig).await, (second, ClosedWhy::Failed));
}

/// The same dead session while the grant is still listed open: a grant the session could reuse is not handed back,
/// and a new grant does not ride the dead session either: the user approves and the node signs in again.
#[tokio::test]
async fn a_grant_on_a_session_1password_dropped_is_not_reused_nor_shared() {
    let mut rig = holding().await;
    let first = open(&rig, Provider::OnePassword).await;
    rig.world.sign_op_out();
    let (second, reused) = granted(&rig.vault.answer(grant(Provider::OnePassword, 1)).await);
    assert!(!reused);
    assert_ne!(second, first);
    assert_eq!(next_closed(&mut rig).await, (first, ClosedWhy::Failed));
    assert_eq!(calls_starting(&rig, "approve"), 2);
    assert_eq!(cli_calls(&rig, "op signin"), 2);
    let open: Vec<String> = rig.vault.facts().1.into_iter().map(|g| g.grant).collect();
    assert_eq!(open, vec![second.clone()]);
    titles(&rig.vault.answer(search(&second, "GitHub")).await);
}

/// The grant's timer runs on the monotonic clock, which a Mac's sleep stops: a call past `until_ts` on the wall
/// clock is refused and closes the grant even though its timer has not fired.
#[tokio::test]
async fn a_grant_past_its_until_ts_on_the_wall_clock_is_closed_by_the_next_call() {
    let mut rig = holding().await;
    let id = open(&rig, Provider::OnePassword).await;
    rig.world.clock.jump_wall(Duration::from_secs(3600));
    let answer = rig.vault.answer(search(&id, "GitHub")).await;
    assert_eq!(refusal(&answer), VaultRefusal::NoGrant);
    assert_eq!(next_closed(&mut rig).await, (id, ClosedWhy::Expired));
}

#[tokio::test]
async fn at_its_deadline_a_grant_signs_out_and_says_closed_expired() {
    let mut rig = holding().await;
    let op = open(&rig, Provider::OnePassword).await;
    let bw = open(&rig, Provider::Bitwarden).await;
    until(|| rig.world.clock.sleepers() == 2).await;
    rig.world.clock.advance(Duration::from_secs(3600));
    let mut closed = vec![next_closed(&mut rig).await, next_closed(&mut rig).await];
    closed.sort_by(|a, b| a.0.cmp(&b.0));
    let mut want = vec![(op, ClosedWhy::Expired), (bw, ClosedWhy::Expired)];
    want.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(closed, want);
    let log = rig.world.log();
    assert!(log.contains("op signout --account USERUUID1"), "{log}");
    assert!(log.contains("bw lock"), "{log}");
    assert_eq!(rig.vault.facts().1, Vec::new());
}

#[tokio::test]
async fn close_all_signs_every_grant_out_as_stopped() {
    let mut rig = holding().await;
    let id = open(&rig, Provider::Bitwarden).await;
    rig.vault.close_all().await;
    assert_eq!(next_closed(&mut rig).await, (id, ClosedWhy::Stopped));
    assert!(rig.world.log().contains("bw lock"));
}

#[tokio::test]
async fn a_bitwarden_two_step_demand_asks_for_the_code() {
    let world = FakeVaultWorld::new();
    std::fs::write(world.home().join(".fake-bw-two-step"), "").unwrap();
    world.platform.hold(Provider::Bitwarden, BW_PASSWORD);
    world.platform.then_ask(FakeAsk::Give(BW_CODE.to_owned()));
    let rig = rig(world).await;
    granted(&rig.vault.answer(grant(Provider::Bitwarden, 1)).await);
    assert_eq!(calls_starting(&rig, "ask code"), 1);
    assert!(rig.world.log().contains("--method 0 --code 123456"));
}

#[tokio::test]
async fn search_answers_refs_and_never_a_value() {
    let rig = holding().await;
    let op = open(&rig, Provider::OnePassword).await;
    let bw = open(&rig, Provider::Bitwarden).await;

    let exact = rig.vault.answer(search(&op, "github")).await;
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

    let partial = rig.vault.answer(search(&op, "git")).await;
    assert_eq!(titles(&partial), ["GitHub", "GitHub Enterprise"]);

    let of_bw = rig.vault.answer(search(&bw, "GitHub")).await;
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
async fn resolve_reads_each_ref_and_names_one_it_cannot() {
    let rig = holding().await;
    let op = open(&rig, Provider::OnePassword).await;
    let bw = open(&rig, Provider::Bitwarden).await;

    let got = rig
        .vault
        .answer(resolve(
            &op,
            &[
                "op://Private/GitHub/token",
                "op://Work/AWS prod/secret",
                "op://Loup Shared/AWS - Sherpas - Loup/secret key",
                "op://Loup Shared/AWS - Sherpas - Loup/one-time password",
                "op://Loup Shared/awsl1/one-time password",
            ],
        ))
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
    let got = rig.vault.answer(resolve(&bw, &bw_refs)).await;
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
        .answer(resolve(&op, &["op://Loup Shared/awsl1/cert.p12"]))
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

    for (grant, wrong) in [
        (&op, "op://Private/GitHub/nothing"),
        (&op, "bw://bw-gh/password"),
        (&op, "op://Private"),
        (&bw, "bw://bw-gh/nothing"),
    ] {
        let answer = rig.vault.answer(resolve(grant, &[wrong])).await;
        let VaultAnswer::Refused { code, detail } = answer else {
            panic!("{answer:?}")
        };
        assert_eq!(code, VaultRefusal::BadRef);
        assert!(detail.contains(wrong), "{detail}");
    }
    let unknown = rig.vault.answer(search("01NOPE", "x")).await;
    assert_eq!(refusal(&unknown), VaultRefusal::NoGrant);
}

#[tokio::test]
async fn no_cli_call_carries_a_master_password_or_a_token() {
    let world = FakeVaultWorld::new();
    world
        .platform
        .then_ask(FakeAsk::Give(OP_PASSWORD.to_owned()));
    world.platform.hold(Provider::Bitwarden, BW_PASSWORD);
    let rig = rig(world).await;
    let op = open(&rig, Provider::OnePassword).await;
    let bw = open(&rig, Provider::Bitwarden).await;
    for (grant, query, reference) in [
        (&op, "github", "op://Private/GitHub/token"),
        (&bw, "github", "bw://bw-gh/password"),
    ] {
        rig.vault.answer(search(grant, query)).await;
        rig.vault.answer(resolve(grant, &[reference])).await;
        rig.vault.answer(revoke_as(SESSION, grant)).await;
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
async fn a_linked_fake_node_advertises_its_vault_and_answers_the_central() {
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
        ["vault:1password", "vault:bitwarden"]
    );
    let within = Duration::from_secs(180);
    let answer = links
        .vault_call(&live.id, grant(Provider::OnePassword, 1), within)
        .await
        .unwrap();
    let (id, _) = granted(&answer);
    assert_eq!(node.vault.as_ref().unwrap().facts().1.len(), 1);
    let found = links
        .vault_call(&live.id, search(&id, "github"), within)
        .await
        .unwrap();
    assert!(
        matches!(found, VaultAnswer::Found { ref items } if items.len() == 1),
        "{found:?}"
    );
    assert!(world.log().contains("op item list --format json"));

    let lists = world.log().matches("op item list").count();
    for call in [
        search_as(INTRUDER, &id, "github"),
        resolve_as(INTRUDER, &id, &["op://Private/GitHub/token"]),
        revoke_as(INTRUDER, &id),
    ] {
        let refused = links.vault_call(&live.id, call, within).await.unwrap_err();
        assert!(
            refused.message().contains(&format!(
                "no vault grant {id} of session {INTRUDER} is open"
            )),
            "the central refuses before sending: {refused:?}"
        );
    }
    assert_eq!(world.log().matches("op item list").count(), lists);
    assert!(!world.log().contains("op read"));
    node.task.abort();
}
