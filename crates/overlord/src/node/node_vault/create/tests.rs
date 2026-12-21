#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! A vault node's `create` against the fake `op` and a [`FakePlatform`]: the item JSON reaches `op` on stdin with the
//! captured and pasted values, the approval shows labels and never a value, and every refusal (denied, a title the
//! vault holds, a blacklisted vault, no window, Bitwarden, an old helper) writes nothing.

use std::sync::Arc;

use overlord_node_proto::vault::{
    Authenticate, FieldKind, ItemCategory, NewField, Provider, VaultAnswer, VaultCall, VaultRefusal,
};
use tokio::sync::mpsc;

use super::super::NodeVault;
use super::super::fake::{FakeVaultWorld, OP_PASSWORD, OP_TOKEN, Sent};
use super::super::platform::{Approval, HelperCapabilities};
use super::create_problem;

const SESSION: &str = "ZippyGalileo";
/// A value the session captured: it must reach `op`'s stdin and nothing else.
const CAPTURED: &str = "canary-captured-Q7v2Lp9";
/// A value the user pastes on the Mac.
const PASTED: &str = "canary-pasted-X4m8Rt1";

struct Rig {
    world: FakeVaultWorld,
    vault: Arc<NodeVault>,
}

async fn rig_with(world: FakeVaultWorld) -> Rig {
    world.platform.hold(Provider::OnePassword, OP_PASSWORD);
    let (tx, _sent) = mpsc::unbounded_channel();
    let vault = world.vault_node(Authenticate::Biometric, Arc::new(Sent(tx)));
    vault.probe().await;
    Rig { world, vault }
}

/// A rig with the 1Password window open.
async fn open() -> Rig {
    let rig = rig_with(FakeVaultWorld::new()).await;
    unlock(&rig).await;
    rig
}

async fn unlock(rig: &Rig) {
    let answer = rig
        .vault
        .answer(VaultCall::Unlock {
            provider: Provider::OnePassword,
            duration_s: 3600,
            reason: "file the OAuth client".to_owned(),
            session: SESSION.to_owned(),
        })
        .await;
    assert!(matches!(answer, VaultAnswer::Unlocked { .. }), "{answer:?}");
}

fn field(label: &str, kind: FieldKind, value: Option<&str>) -> NewField {
    NewField {
        label: label.to_owned(),
        kind,
        value: value.map(str::to_owned),
    }
}

fn create(title: &str, vault: &str, fields: Vec<NewField>) -> VaultCall {
    VaultCall::Create {
        provider: Provider::OnePassword,
        vault: vault.to_owned(),
        title: title.to_owned(),
        category: ItemCategory::ApiCredential,
        fields,
        tags: vec!["parole".to_owned()],
        session: SESSION.to_owned(),
        tickets: vec!["vault-write-tool".to_owned()],
    }
}

fn refusal(answer: &VaultAnswer) -> (VaultRefusal, String) {
    match answer {
        VaultAnswer::Refused { code, detail } => (*code, detail.clone()),
        other => panic!("not refused: {other:?}"),
    }
}

/// Whether the fake `op` was asked to create anything.
fn wrote(rig: &Rig) -> bool {
    rig.world.log().contains("op item create")
}

fn holds_no_value(what: &str, text: &str) {
    for value in [CAPTURED, PASTED, OP_PASSWORD, OP_TOKEN] {
        assert!(!text.contains(value), "{what} holds {value}: {text}");
    }
}

#[tokio::test]
async fn an_approved_create_pipes_the_captured_and_pasted_values_to_op_and_answers_refs() {
    let rig = open().await;
    rig.world.platform.then_approve(Approval::Approved);
    rig.world.platform.then_paste(Some(&[PASTED]));
    let answer = rig
        .vault
        .answer(create(
            "Parole Google OAuth client",
            "private",
            vec![
                field("client_id", FieldKind::Text, Some(CAPTURED)),
                field("client_secret", FieldKind::Concealed, None),
            ],
        ))
        .await;
    let VaultAnswer::Created { item } = &answer else {
        panic!("not created: {answer:?}");
    };
    assert_eq!(item.item, "Parole Google OAuth client");
    assert_eq!(item.vault.as_deref(), Some("Private"));
    let refs: Vec<&str> = item.fields.iter().map(|f| f.reference.as_str()).collect();
    assert_eq!(
        refs,
        [
            "op://Private/Parole Google OAuth client/client_id",
            "op://Private/Parole Google OAuth client/client_secret"
        ]
    );
    holds_no_value("the answer", &format!("{answer:?}"));

    let state = rig.world.home().join(".fake-op");
    let stdin = std::fs::read_to_string(state.join(format!("created-{}.json", item.id))).unwrap();
    assert_eq!(
        stdin,
        format!(
            r#"{{"title":"Parole Google OAuth client","category":"API_CREDENTIAL","fields":[{{"type":"STRING","label":"client_id","value":"{CAPTURED}"}},{{"type":"CONCEALED","label":"client_secret","value":"{PASTED}"}}]}}"#
        ),
        "the item JSON reached op's stdin whole"
    );
    assert_eq!(
        std::fs::read_to_string(state.join(format!("tags-{}", item.id))).unwrap(),
        "created-by-overlord,vault-write-tool,parole"
    );
    holds_no_value("op's argv", &rig.world.log());

    let calls = rig.world.platform.calls();
    let approval = calls
        .iter()
        .find(|c| c.starts_with("approve-create: "))
        .unwrap();
    for shown in [
        "Create a 1Password item",
        "Vault: Private",
        "Title: \u{201C}Parole Google OAuth client\u{201D}",
        "Category: API credential",
        "client_id (text, captured by the session)",
        "client_secret (concealed, you paste it next)",
        "Tags: created-by-overlord, vault-write-tool, parole",
        "Requested by ZippyGalileo for vault-write-tool",
    ] {
        assert!(approval.contains(shown), "{shown:?} not in {approval}");
    }
    holds_no_value("the approval", approval);
    assert!(
        calls
            .iter()
            .any(|c| c == "paste Paste the values for \u{201C}Parole Google OAuth client\u{201D}: client_secret hidden"),
        "{calls:?}"
    );

    let read = rig
        .vault
        .answer(VaultCall::Read {
            refs: vec![refs[1].to_owned()],
            session: SESSION.to_owned(),
        })
        .await;
    match read {
        VaultAnswer::Resolved { values } => assert_eq!(values[0].value, PASTED),
        other => panic!("not resolved: {other:?}"),
    }
}

#[tokio::test]
async fn a_title_the_vault_holds_is_refused_before_any_approval_and_nothing_is_written() {
    let rig = open().await;
    let answer = rig
        .vault
        .answer(create(
            " github ",
            "Private",
            vec![field("token", FieldKind::Concealed, Some(CAPTURED))],
        ))
        .await;
    let (code, detail) = refusal(&answer);
    assert_eq!(code, VaultRefusal::Exists, "{detail}");
    assert!(detail.contains("already holds an item titled"), "{detail}");
    assert!(
        !rig.world
            .platform
            .calls()
            .iter()
            .any(|c| c.starts_with("approve-create")),
        "no approval is drawn for a create that cannot happen"
    );
    assert!(!wrote(&rig));
}

#[tokio::test]
async fn a_second_create_of_the_same_title_is_refused_exists() {
    let rig = open().await;
    rig.world.platform.then_approve(Approval::Approved);
    let first = rig
        .vault
        .answer(create(
            "overlord-write-test",
            "Private",
            vec![field("value", FieldKind::Concealed, Some(CAPTURED))],
        ))
        .await;
    assert!(matches!(first, VaultAnswer::Created { .. }), "{first:?}");
    rig.world.platform.then_approve(Approval::Approved);
    let second = rig
        .vault
        .answer(create(
            "Overlord-Write-Test",
            "Private",
            vec![field("value", FieldKind::Concealed, Some(CAPTURED))],
        ))
        .await;
    assert_eq!(refusal(&second).0, VaultRefusal::Exists);
}

#[tokio::test]
async fn a_denied_cancelled_or_timed_out_approval_writes_nothing() {
    for (approval, code) in [
        (Approval::Denied, VaultRefusal::Denied),
        (Approval::Cancelled, VaultRefusal::Cancelled),
        (Approval::TimedOut, VaultRefusal::TimedOut),
        (Approval::Unavailable, VaultRefusal::Unavailable),
    ] {
        let rig = open().await;
        rig.world.platform.then_approve(approval);
        let answer = rig
            .vault
            .answer(create(
                "new item",
                "Private",
                vec![field("value", FieldKind::Concealed, Some(CAPTURED))],
            ))
            .await;
        let (got, detail) = refusal(&answer);
        assert_eq!(got, code, "{approval:?}: {detail}");
        assert!(detail.contains("nothing was written"), "{detail}");
        assert!(!wrote(&rig), "{approval:?}");
    }
}

#[tokio::test]
async fn a_cancelled_paste_writes_nothing() {
    let rig = open().await;
    rig.world.platform.then_approve(Approval::Approved);
    rig.world.platform.then_paste(None);
    let answer = rig
        .vault
        .answer(create(
            "new item",
            "Private",
            vec![field("secret", FieldKind::Concealed, None)],
        ))
        .await;
    assert_eq!(refusal(&answer).0, VaultRefusal::Cancelled);
    assert!(!wrote(&rig));
}

#[tokio::test]
async fn a_blacklisted_vault_takes_no_item() {
    let world = FakeVaultWorld::new();
    std::fs::write(world.blacklist(), "[1password]\nvaults = [\"V2\"]\n").unwrap();
    let rig = rig_with(world).await;
    unlock(&rig).await;
    let answer = rig
        .vault
        .answer(create(
            "new item",
            "Work",
            vec![field("value", FieldKind::Concealed, Some(CAPTURED))],
        ))
        .await;
    let (code, detail) = refusal(&answer);
    assert_eq!(code, VaultRefusal::Blacklisted, "{detail}");
    assert!(!wrote(&rig));
    rig.world.platform.then_approve(Approval::Approved);
    let elsewhere = rig
        .vault
        .answer(create(
            "new item",
            "Private",
            vec![field("value", FieldKind::Concealed, Some(CAPTURED))],
        ))
        .await;
    assert!(
        matches!(elsewhere, VaultAnswer::Created { .. }),
        "the list holds Work alone: {elsewhere:?}"
    );
}

#[tokio::test]
async fn no_window_an_unknown_vault_bitwarden_and_an_old_helper_are_refused() {
    let rig = rig_with(FakeVaultWorld::new()).await;
    let fields = || vec![field("value", FieldKind::Concealed, Some(CAPTURED))];
    let answer = rig.vault.answer(create("x", "Private", fields())).await;
    assert_eq!(refusal(&answer).0, VaultRefusal::NoWindow);

    unlock(&rig).await;
    let answer = rig.vault.answer(create("x", "Nowhere", fields())).await;
    let (code, detail) = refusal(&answer);
    assert_eq!(code, VaultRefusal::BadRef);
    assert!(detail.contains("no vault named \"Nowhere\""), "{detail}");

    let mut bitwarden = create("x", "Private", fields());
    if let VaultCall::Create { provider, .. } = &mut bitwarden {
        *provider = Provider::Bitwarden;
    }
    let (code, detail) = refusal(&rig.vault.answer(bitwarden).await);
    assert_eq!(code, VaultRefusal::Unavailable);
    assert!(
        detail.contains("Bitwarden item is not wired yet"),
        "{detail}"
    );

    let old = FakeVaultWorld::new();
    old.platform.set_capabilities(Some(HelperCapabilities {
        biometric: true,
        sealed: Provider::ALL.to_vec(),
        ..HelperCapabilities::default()
    }));
    let old = rig_with(old).await;
    assert!(
        !old.vault
            .facts()
            .capabilities
            .contains(&"vault-create".to_owned()),
        "a helper without approve-create: no vault-create"
    );
    unlock(&old).await;
    let (code, detail) = refusal(&old.vault.answer(create("x", "Private", fields())).await);
    assert_eq!(code, VaultRefusal::Unavailable);
    assert!(detail.contains("draws no create approval"), "{detail}");
    assert!(!wrote(&old) && !wrote(&rig));
}

#[test]
fn a_create_that_does_not_fit_is_refused_before_anything_runs() {
    type Change = Box<dyn Fn(&mut super::Request)>;
    let base = || super::Request {
        provider: Provider::OnePassword,
        vault: "Private".to_owned(),
        title: "t".to_owned(),
        category: ItemCategory::Login,
        fields: vec![field("a", FieldKind::Text, Some("v"))],
        tags: Vec::new(),
        session: SESSION.to_owned(),
        tickets: Vec::new(),
    };
    assert_eq!(create_problem(&base()), None);
    let cases: Vec<(&str, Change)> = vec![
        ("an empty title", Box::new(|r| r.title = "  ".to_owned())),
        (
            "a title with a newline",
            Box::new(|r| r.title = "a\nb".to_owned()),
        ),
        ("no field", Box::new(|r| r.fields.clear())),
        (
            "nine fields",
            Box::new(|r| {
                r.fields = (0..9)
                    .map(|i| field(&format!("f{i}"), FieldKind::Text, None))
                    .collect();
            }),
        ),
        (
            "two labels differing by case",
            Box::new(|r| r.fields.push(field("A", FieldKind::Text, None))),
        ),
        (
            "an empty value",
            Box::new(|r| r.fields[0].value = Some(String::new())),
        ),
        (
            "a tag with a comma",
            Box::new(|r| r.tags = vec!["a,b".to_owned()]),
        ),
    ];
    for (what, change) in cases {
        let mut request = base();
        change(&mut request);
        assert!(create_problem(&request).is_some(), "{what} passed");
    }
}
