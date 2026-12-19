#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use aws_lc_rs::encoding::AsDer as _;
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::{KeyPair as _, RSA_PKCS1_2048_8192_SHA256, UnparsedPublicKey};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use overlord_core::Clock;
use overlord_core::clock::FakeClock;
use serde_json::{Value, json};

use overlord_github_app_key::AppKey;

use super::{
    GithubAppMinter, GithubHttp, GithubRequest, GithubResponse, ORG_PROJECTS, OwnerToken, TokenUse,
};
use crate::rpc::backend::BoxFuture;

const NOW: f64 = 1_800_000_000.0;

/// A key pair and the PEMs of it GitHub could give: PKCS#8 and PKCS#1.
struct Keys {
    pair: KeyPair,
    pkcs8_pem: String,
    pkcs1_pem: String,
}

fn pem(label: &str, der: &[u8]) -> String {
    let body = STANDARD.encode(der);
    let lines: Vec<&str> = body
        .as_bytes()
        .chunks(64)
        .map(|c| std::str::from_utf8(c).unwrap())
        .collect();
    format!(
        "-----BEGIN {label}-----\n{}\n-----END {label}-----\n",
        lines.join("\n")
    )
}

/// The PKCS#1 `RSAPrivateKey` inside a PKCS#8 `PrivateKeyInfo`: its last OCTET STRING.
fn pkcs1_of(pkcs8: &[u8]) -> Vec<u8> {
    fn header(b: &[u8]) -> (usize, usize) {
        match b[1] {
            n if n < 0x80 => (2, usize::from(n)),
            n => {
                let k = usize::from(n & 0x7f);
                (
                    2 + k,
                    b[2..2 + k]
                        .iter()
                        .fold(0, |a, x| (a << 8) | usize::from(*x)),
                )
            }
        }
    }
    let (skip, _) = header(pkcs8);
    let inner = &pkcs8[skip..];
    let inner = &inner[3..]; // version INTEGER 0
    let (h, l) = header(inner); // AlgorithmIdentifier
    let octets = &inner[h + l..];
    assert_eq!(octets[0], 0x04);
    let (h, l) = header(octets);
    octets[h..h + l].to_vec()
}

fn keys() -> Keys {
    let pair = KeyPair::generate(KeySize::Rsa2048).unwrap();
    let der = pair.as_der().unwrap();
    Keys {
        pkcs8_pem: pem("PRIVATE KEY", der.as_ref()),
        pkcs1_pem: pem("RSA PRIVATE KEY", &pkcs1_of(der.as_ref())),
        pair,
    }
}

type Answer = Box<dyn Fn(&GithubRequest) -> GithubResponse + Send + Sync>;

/// api.github.com as a test sets it: every request kept, every answer from `answer`.
struct FakeGithub {
    seen: Mutex<Vec<GithubRequest>>,
    answer: Answer,
}

impl std::fmt::Debug for FakeGithub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FakeGithub")
    }
}

impl GithubHttp for FakeGithub {
    fn send(&self, request: GithubRequest) -> BoxFuture<'_, GithubResponse> {
        Box::pin(async move {
            let response = (self.answer)(&request);
            self.seen.lock().unwrap().push(request);
            Ok(response)
        })
    }
}

impl FakeGithub {
    fn requests(&self) -> Vec<GithubRequest> {
        self.seen.lock().unwrap().clone()
    }
}

fn iso(seconds: f64) -> String {
    #[allow(clippy::as_conversions, clippy::cast_possible_truncation)]
    jiff::Timestamp::from_second(seconds as i64)
        .unwrap()
        .to_string()
}

/// A GitHub that has the App installed (id 77) and answers a token request with what was asked, for an hour.
fn honest(clock: FakeClock) -> Answer {
    Box::new(move |request| {
        if !request.post {
            return GithubResponse {
                status: 200,
                body: json!({"id": 77}),
            };
        }
        let body = request.body.clone().unwrap();
        let mut permissions = body["permissions"].clone();
        permissions["metadata"] = json!("read");
        let names = body["repositories"].as_array().cloned().unwrap_or_default();
        let repositories: Vec<Value> = names.iter().map(|name| json!({"name": name})).collect();
        GithubResponse {
            status: 201,
            body: json!({
                "token": format!("ghs_{}", names.first().and_then(Value::as_str).unwrap_or("owner")),
                "expires_at": iso(clock.now() + 3600.0),
                "permissions": permissions,
                "repositories": repositories,
            }),
        }
    })
}

struct Rig {
    minter: GithubAppMinter,
    github: Arc<FakeGithub>,
    clock: FakeClock,
    keys: Keys,
}

fn rig_with(answer: impl FnOnce(FakeClock) -> Answer) -> Rig {
    let clock = FakeClock::new(NOW);
    let keys = keys();
    let github = Arc::new(FakeGithub {
        seen: Mutex::new(Vec::new()),
        answer: answer(clock.clone()),
    });
    let minter = GithubAppMinter::new(
        "4242".to_owned(),
        AppKey::from_pem(&keys.pkcs8_pem).unwrap(),
        github.clone(),
        Arc::new(clock.clone()),
    )
    .with_slug("overlord-agents".to_owned());
    Rig {
        minter,
        github,
        clock,
        keys,
    }
}

fn rig() -> Rig {
    rig_with(honest)
}

#[test]
fn the_jwt_is_rs256_signed_by_the_app_key_and_lives_at_most_ten_minutes() {
    let rig = rig();
    let jwt = AppKey::from_pem(&rig.keys.pkcs8_pem)
        .unwrap()
        .jwt("4242", 1_800_000_000)
        .unwrap();
    let parts: Vec<&str> = jwt.split('.').collect();
    assert_eq!(parts.len(), 3);
    let part = |i: usize| -> Value {
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[i]).unwrap()).unwrap()
    };
    assert_eq!(part(0), json!({"alg": "RS256", "typ": "JWT"}));
    let claims = part(1);
    assert_eq!(claims["iss"], "4242");
    assert_eq!(claims["iat"], 1_799_999_940);
    assert_eq!(claims["exp"], 1_800_000_540);
    let signature = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
    UnparsedPublicKey::new(
        &RSA_PKCS1_2048_8192_SHA256,
        rig.keys.pair.public_key().as_ref(),
    )
    .verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &signature)
    .expect("the signature verifies with the App's public key");
}

#[test]
fn a_file_that_is_no_rsa_key_is_refused_naming_why() {
    // Built at run time: a literal PEM block in the source is a private key to the leaks scan, fake or not.
    let block =
        |label: &str, body: &str| format!("-----BEGIN {label}-----\n{body}\n-----END {label}-----");
    for (text, needle) in [
        ("not a key".to_owned(), "no PEM block"),
        (block("EC PRIVATE KEY", "AAAA"), "EC PRIVATE KEY"),
        (block("PRIVATE KEY", "!!!!"), "not base64"),
        (block("PRIVATE KEY", "AAAA"), "not a usable RSA key"),
    ] {
        let error = AppKey::from_pem(&text).unwrap_err();
        assert!(
            error.message().contains(needle),
            "{text:?}: {}",
            error.message()
        );
    }
}

#[tokio::test]
async fn a_token_names_one_repository_and_the_session_permissions_and_is_asked_with_the_apps_jwt() {
    let rig = rig();
    let token = rig
        .minter
        .token("Les-Sherpas/overlord", TokenUse::Session)
        .await
        .unwrap();
    assert_eq!(token.token, "ghs_overlord");
    assert_eq!(token.repositories, ["overlord"]);
    assert_eq!(
        token.permissions,
        [
            ("actions", "read"),
            ("checks", "read"),
            ("contents", "write"),
            ("pull_requests", "write"),
            ("statuses", "read"),
        ]
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .into()
    );
    assert_eq!(token.expires_at, iso(NOW + 3600.0));
    let seen = rig.github.requests();
    assert_eq!(seen.len(), 2);
    assert_eq!(
        (seen[0].post, seen[0].path.as_str()),
        (false, "/repos/Les-Sherpas/overlord/installation")
    );
    assert_eq!(
        (seen[1].post, seen[1].path.as_str()),
        (true, "/app/installations/77/access_tokens")
    );
    assert_eq!(
        seen[1].body,
        Some(json!({
            "repositories": ["overlord"],
            "permissions": {"actions": "read", "checks": "read", "contents": "write", "pull_requests": "write", "statuses": "read"},
        }))
    );
    for request in &seen {
        let jwt = request.bearer.split('.').collect::<Vec<_>>();
        assert_eq!(jwt.len(), 3, "the App authenticates with its JWT");
    }
}

#[tokio::test]
async fn no_use_ever_asks_for_administration_and_workflows_is_only_asked_on_demand() {
    for tier in [TokenUse::Session, TokenUse::SessionWithWorkflows] {
        assert!(!tier.permissions().contains_key("administration"));
    }
    assert!(!TokenUse::Session.permissions().contains_key("workflows"));
    assert_eq!(
        TokenUse::SessionWithWorkflows
            .permissions()
            .get("workflows"),
        Some(&"write")
    );

    let rig = rig();
    let plain = rig.minter.token("o/r", TokenUse::Session).await.unwrap();
    let workflows = rig
        .minter
        .token("o/r", TokenUse::SessionWithWorkflows)
        .await
        .unwrap();
    assert!(!plain.permissions.contains_key("workflows"));
    assert_eq!(
        workflows.permissions.get("workflows").map(String::as_str),
        Some("write")
    );
}

#[tokio::test]
async fn a_token_is_reused_until_ten_minutes_before_it_expires_and_the_installation_is_asked_once()
{
    let rig = rig();
    rig.minter.token("o/r", TokenUse::Session).await.unwrap();
    rig.clock.advance(Duration::from_mins(50));
    rig.minter.token("O/R", TokenUse::Session).await.unwrap();
    assert_eq!(rig.github.requests().len(), 2, "still cached: 600 s left");
    rig.clock.advance(Duration::from_secs(10));
    rig.minter.token("o/r", TokenUse::Session).await.unwrap();
    let seen = rig.github.requests();
    assert_eq!(seen.len(), 3, "re-minted, the installation id kept");
    assert!(seen[2].post);
}

#[tokio::test]
async fn only_the_main_session_gets_a_workflows_token() {
    let rig = rig();
    let error = rig
        .minter
        .session_token("o/r", true, false)
        .await
        .unwrap_err();
    assert!(
        error.message().contains("main session only"),
        "{}",
        error.message()
    );
    assert!(error.is_refusal());
    assert!(
        rig.github.requests().is_empty(),
        "refused before GitHub is asked"
    );

    let worker = rig.minter.session_token("o/r", false, false).await.unwrap();
    assert!(!worker.permissions.contains_key("workflows"));
    let main = rig.minter.session_token("o/r", true, true).await.unwrap();
    assert_eq!(
        main.permissions.get("workflows").map(String::as_str),
        Some("write")
    );
}

#[tokio::test]
async fn each_repository_and_each_use_has_its_own_token() {
    let rig = rig();
    let a = rig.minter.token("o/a", TokenUse::Session).await.unwrap();
    let b = rig.minter.token("o/b", TokenUse::Session).await.unwrap();
    assert_ne!(a.token, b.token);
    assert_eq!(a.repositories, ["a"]);
    assert_eq!(b.repositories, ["b"]);
}

#[tokio::test]
async fn a_token_wider_than_asked_is_refused_and_never_cached() {
    let rig = rig_with(|clock| {
        let honest = honest(clock);
        Box::new(move |request| {
            let mut response = honest(request);
            if request.post {
                response.body["permissions"]["administration"] = json!("write");
            }
            response
        })
    });
    let error = rig
        .minter
        .token("o/r", TokenUse::Session)
        .await
        .unwrap_err();
    assert!(
        error.message().contains("administration"),
        "{}",
        error.message()
    );
    assert!(rig.minter.token("o/r", TokenUse::Session).await.is_err());
    assert_eq!(
        rig.github.requests().iter().filter(|r| r.post).count(),
        2,
        "the refused token was not served from the cache"
    );
}

#[tokio::test]
async fn a_token_for_more_repositories_than_asked_is_refused() {
    let rig = rig_with(|clock| {
        let honest = honest(clock);
        Box::new(move |request| {
            let mut response = honest(request);
            if request.post {
                response.body["repositories"] = json!([{"name": "r"}, {"name": "other"}]);
            }
            response
        })
    });
    let error = rig
        .minter
        .token("o/r", TokenUse::Session)
        .await
        .unwrap_err();
    assert!(
        error.message().contains("repositories"),
        "{}",
        error.message()
    );
}

#[tokio::test]
async fn a_repository_the_app_is_not_installed_on_says_how_to_install_it() {
    let rig = rig_with(|_| {
        Box::new(|_| GithubResponse {
            status: 404,
            body: json!({"message": "Not Found"}),
        })
    });
    let error = rig
        .minter
        .token("o/r", TokenUse::Session)
        .await
        .unwrap_err();
    assert!(
        error.message().contains("not installed on o/r"),
        "{}",
        error.message()
    );
    assert!(error.is_refusal());
}

#[tokio::test]
async fn github_refusing_the_jwt_is_a_refusal_naming_the_status() {
    let rig = rig_with(|_| {
        Box::new(|_| GithubResponse {
            status: 401,
            body: json!({"message": "A JSON web token could not be decoded"}),
        })
    });
    let error = rig
        .minter
        .token("o/r", TokenUse::Session)
        .await
        .unwrap_err();
    assert!(error.message().contains("401"), "{}", error.message());
    assert!(error.message().contains("could not be decoded"));
}

#[tokio::test]
async fn debug_output_never_carries_a_token() {
    let rig = rig();
    let token = rig.minter.token("o/r", TokenUse::Session).await.unwrap();
    assert!(!format!("{token:?}").contains(&token.token));
    assert!(!format!("{:?}", rig.minter).contains("BEGIN"));
}

#[test]
fn the_state_dir_holds_no_app_until_it_is_registered_and_a_half_registered_one_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let http: Arc<dyn GithubHttp> = Arc::new(FakeGithub {
        seen: Mutex::new(Vec::new()),
        answer: Box::new(|_| unreachable!()),
    });
    let clock: Arc<dyn Clock> = Arc::new(FakeClock::new(NOW));
    let load = || GithubAppMinter::from_state_dir(dir.path(), http.clone(), clock.clone());
    assert!(load().unwrap().is_none());

    std::fs::write(
        dir.path().join(super::APP_FILE),
        r#"{"app_id":"4242","slug":"overlord-agents"}"#,
    )
    .unwrap();
    assert!(load().is_err(), "the key file is missing");

    std::fs::write(dir.path().join(super::APP_KEY_FILE), keys().pkcs1_pem).unwrap();
    assert_eq!(load().unwrap().unwrap().slug(), "overlord-agents");

    std::fs::write(dir.path().join(super::APP_FILE), r#"{"app_id":"4242"}"#).unwrap();
    assert_eq!(
        load().unwrap().unwrap().slug(),
        "app 4242",
        "an info file naming no slug names the App by its id"
    );

    std::fs::write(
        dir.path().join(super::APP_FILE),
        r#"{"slug":"overlord-agents"}"#,
    )
    .unwrap();
    assert!(load().unwrap_err().message().contains("app_id"));
}

/// The registration manifest Loup submits asks for exactly what a token may need and nothing admin.
#[test]
fn the_manifest_covers_every_session_permission_and_grants_no_administration() {
    let manifest: Value = serde_json::from_str(include_str!(
        "../../../../docs/specs/github-app/manifest.json"
    ))
    .unwrap();
    let granted = manifest["default_permissions"].as_object().unwrap();
    for tier in [TokenUse::Session, TokenUse::SessionWithWorkflows] {
        for (name, level) in tier.permissions() {
            let has = granted.get(name).and_then(Value::as_str);
            assert!(
                has == Some(level) || (level == "read" && has == Some("write")),
                "{name}:{level} is not in the manifest ({has:?})"
            );
        }
    }
    for forbidden in [
        "administration",
        "organization_administration",
        "secrets",
        "environments",
        "members",
    ] {
        assert!(!granted.contains_key(forbidden), "{forbidden}");
    }
    assert_eq!(manifest["public"], false);
    assert_eq!(manifest["hook_attributes"]["active"], false);
}

/// overlordd's App asks for exactly what its own calls need: never an administration write, never a session's
/// workflows ceiling beyond it, and every permission [`TokenUse::Overlordd`] and [`TokenUse::OverlorddRead`] mint.
#[test]
fn the_overlord_manifest_covers_overlordds_permissions_and_writes_no_administration() {
    let manifest: Value = serde_json::from_str(include_str!(
        "../../../../docs/specs/github-app/overlord-manifest.json"
    ))
    .unwrap();
    let granted = manifest["default_permissions"].as_object().unwrap();
    for tier in [
        TokenUse::Overlordd,
        TokenUse::OverlorddRead,
        TokenUse::PluginRead,
    ] {
        for (name, level) in tier.permissions() {
            let has = granted.get(name).and_then(Value::as_str);
            assert!(
                has == Some(level) || (level == "read" && has == Some("write")),
                "{name}:{level} is not in the manifest ({has:?})"
            );
        }
    }
    assert_eq!(granted["administration"], "read");
    for forbidden in [
        "organization_administration",
        "secrets",
        "environments",
        "members",
    ] {
        assert!(!granted.contains_key(forbidden), "{forbidden}");
    }
    assert_eq!(manifest["public"], false);
    assert_eq!(
        manifest.pointer("/hook_attributes/active"),
        Some(&Value::Bool(false)),
        "overlordd's App takes no webhook"
    );
    for tier in [TokenUse::OverlorddRead, TokenUse::PluginRead] {
        assert!(
            tier.permissions().values().all(|level| *level == "read"),
            "{tier:?} writes nothing"
        );
    }
    for tier in [
        TokenUse::Session,
        TokenUse::SessionWithWorkflows,
        TokenUse::Overlordd,
        TokenUse::OverlorddRead,
        TokenUse::PluginRead,
    ] {
        assert_ne!(tier.permissions().get("administration"), Some(&"write"));
    }
}

/// The installation an organisation's admins set up before plugins read projects: it holds only the merge-slot reads.
fn without_issues_or_projects(_: FakeClock) -> Answer {
    Box::new(|request| match (request.post, request.path.as_str()) {
        (false, "/app/installations/77") => GithubResponse {
            status: 200,
            body: json!({ "id": 77, "permissions": {
                "contents": "write", "pull_requests": "write", "checks": "read", "statuses": "read",
                "actions": "write", "metadata": "read" } }),
        },
        (false, _) => GithubResponse {
            status: 200,
            body: json!({"id": 77}),
        },
        (true, _) => GithubResponse {
            status: 422,
            body: json!({ "message": "The permissions requested are not granted to this installation." }),
        },
    })
}

#[tokio::test]
async fn a_plugin_read_on_an_installation_without_issues_or_projects_names_what_it_lacks() {
    let rig = rig_with(without_issues_or_projects);
    let lacks = rig
        .minter
        .owner_token("acme", TokenUse::PluginRead)
        .await
        .unwrap();
    assert!(
        matches!(&lacks, OwnerToken::Lacks(missing)
            if missing == &["issues: read".to_owned(), "organization_projects: read".to_owned()]),
        "{lacks:?}"
    );
    let refused = rig
        .minter
        .owner_token_if_installed("acme", TokenUse::PluginRead)
        .await
        .unwrap_err();
    assert!(
        refused.message().contains("issues: read"),
        "{}",
        refused.message()
    );
}

#[tokio::test]
async fn a_users_installation_is_never_asked_for_organisation_projects() {
    let rig = rig_with(|clock| {
        let honest = honest(clock);
        Box::new(move |request| {
            if request.path.starts_with("/orgs/") {
                return GithubResponse {
                    status: 404,
                    body: json!({ "message": "Not Found" }),
                };
            }
            honest(request)
        })
    });
    let token = rig
        .minter
        .owner_token("someone", TokenUse::PluginRead)
        .await
        .unwrap();
    assert!(matches!(token, OwnerToken::Token(_)), "{token:?}");
    let asked = rig.github.requests().last().unwrap().body.clone().unwrap();
    assert_eq!(asked["permissions"]["issues"], "read");
    assert!(asked["permissions"].get(ORG_PROJECTS).is_none(), "{asked}");
}

#[tokio::test]
async fn an_owner_token_names_no_repository_and_is_cached_per_owner() {
    let rig = rig();
    let token = rig
        .minter
        .owner_token_if_installed("o", TokenUse::OverlorddRead)
        .await
        .unwrap();
    assert!(token.is_some());
    let requests = rig.github.requests();
    assert_eq!(requests[0].path, "/orgs/o/installation");
    assert!(
        requests[1]
            .body
            .as_ref()
            .unwrap()
            .get("repositories")
            .is_none()
    );
    rig.minter
        .owner_token_if_installed("O", TokenUse::OverlorddRead)
        .await
        .unwrap();
    assert_eq!(
        rig.github.requests().len(),
        2,
        "one token per owner, any case"
    );
    assert!(
        rig.minter
            .owner_token_if_installed("o/r", TokenUse::OverlorddRead)
            .await
            .unwrap_err()
            .is_refusal()
    );
}

#[tokio::test]
async fn a_repository_without_the_app_is_none_and_asked_again_only_after_ten_minutes() {
    let rig = rig_with(|_| {
        Box::new(|_| GithubResponse {
            status: 404,
            body: json!({"message": "Not Found"}),
        })
    });
    for _ in 0..2 {
        assert!(
            rig.minter
                .token_if_installed("o/r", TokenUse::Overlordd)
                .await
                .unwrap()
                .is_none()
        );
    }
    assert_eq!(rig.github.requests().len(), 1);
    rig.clock.advance(Duration::from_secs(601));
    rig.minter
        .token_if_installed("o/r", TokenUse::Overlordd)
        .await
        .unwrap();
    assert_eq!(rig.github.requests().len(), 2);
}

#[test]
fn the_overlord_registration_page_posts_its_manifest_file_to_the_org() {
    registration_page_posts(
        include_str!("../../../../docs/specs/github-app/overlord-register.html"),
        include_str!("../../../../docs/specs/github-app/overlord-manifest.json"),
        "overlord",
    );
}

/// `page` posts `manifest` to the org's App registration with `state`.
fn registration_page_posts(page: &str, manifest: &str, state: &str) {
    let manifest: Value = serde_json::from_str(manifest).unwrap();
    let start = page
        .find("name=\"manifest\" value=\"")
        .expect("a manifest field")
        + "name=\"manifest\" value=\"".len();
    let field = &page[start..start + page[start..].find('"').unwrap()];
    let posted = field
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&amp;", "&");
    assert_eq!(
        serde_json::from_str::<Value>(&posted).unwrap(),
        manifest,
        "the registration page is stale: regenerate it from its manifest"
    );
    assert!(page.contains(&format!(
        "https://github.com/organizations/Les-Sherpas/settings/apps/new?state={state}\""
    )));
}

#[test]
fn the_registration_page_posts_the_manifest_file_to_the_org() {
    let page = include_str!("../../../../docs/specs/github-app/register.html");
    let manifest: Value = serde_json::from_str(include_str!(
        "../../../../docs/specs/github-app/manifest.json"
    ))
    .unwrap();
    let start = page
        .find("name=\"manifest\" value=\"")
        .expect("a manifest field")
        + "name=\"manifest\" value=\"".len();
    let field = &page[start..start + page[start..].find('"').unwrap()];
    let posted = field
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&amp;", "&");
    assert_eq!(
        serde_json::from_str::<Value>(&posted).unwrap(),
        manifest,
        "register.html is stale: regenerate it from manifest.json"
    );
    assert!(page.contains(
        "https://github.com/organizations/Les-Sherpas/settings/apps/new?state=overlord-agents"
    ));
}

fn ask(repo: &str, workflows: bool, main_session: bool) -> crate::github_broker::TokenRequest {
    crate::github_broker::TokenRequest {
        session: "s".to_owned(),
        repo: repo.to_owned(),
        account: "octocat".to_owned(),
        workflows,
        main_session,
    }
}

#[tokio::test]
async fn as_the_brokers_source_the_app_issues_an_expiring_app_token() {
    use crate::github_broker::GithubTokenSource as _;
    let rig = rig();
    let issued = rig.minter.issue(&ask("o/r", false, false)).await.unwrap();
    assert_eq!(issued.source, crate::github_broker::TokenSourceKind::App);
    assert_eq!(issued.token, "ghs_r");
    assert_eq!(issued.expires_at, Some(iso(NOW + 3600.0)));
    let refused = rig
        .minter
        .issue(&ask("o/r", true, false))
        .await
        .unwrap_err();
    assert!(refused.message().contains("main session only"));
}

#[tokio::test]
async fn switching_the_broker_to_app_after_registering_one_mints_the_next_token_from_it_without_a_restart()
 {
    use crate::config::daemon::DaemonFile;
    use crate::github_broker::{
        GithubTokenSource as _, LiveTokenSource, TOKEN_SOURCE_SETTING, TokenRequest,
        TokenSourceKind, check_token_source,
    };
    use overlord_core::exec::Ran;
    use overlord_core::{Env, FakeExec};

    let home = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let env = Env::empty()
        .with("HOME", home.path().to_str().unwrap())
        .with("OVERLORD_STATE_DIR", state.path().to_str().unwrap());
    let clock = FakeClock::new(NOW);
    let http: Arc<dyn GithubHttp> = Arc::new(FakeGithub {
        seen: Mutex::new(Vec::new()),
        answer: honest(clock.clone()),
    });
    let source = LiveTokenSource::new(
        env.clone(),
        Arc::new(FakeExec::new().on("auth token -u octocat", Ran::ok("gho_abc\n"))),
        Arc::new(move |dir| {
            let minter =
                GithubAppMinter::from_state_dir(dir, Arc::clone(&http), Arc::new(clock.clone()))?
                    .ok_or_else(|| overlord_core::Error::refused("no App registered"))?;
            let source: Arc<dyn crate::github_broker::GithubTokenSource> = Arc::new(minter);
            Ok(source)
        }),
    );
    let ask = TokenRequest {
        session: "Ann".to_owned(),
        repo: "acme/app".to_owned(),
        account: "octocat".to_owned(),
        workflows: false,
        main_session: false,
    };

    assert!(
        check_token_source(&env, "app").is_err(),
        "no App registered yet"
    );
    std::fs::write(state.path().join(super::APP_FILE), r#"{"app_id":"1"}"#).unwrap();
    std::fs::write(state.path().join(super::APP_KEY_FILE), keys().pkcs1_pem).unwrap();
    check_token_source(&env, "app").unwrap();

    assert_eq!(
        source.issue(&ask).await.unwrap().source,
        TokenSourceKind::Account
    );
    DaemonFile::of(&env)
        .write(TOKEN_SOURCE_SETTING, "app")
        .unwrap();
    let issued = source.issue(&ask).await.unwrap();
    assert_eq!(issued.source, TokenSourceKind::App);
    assert_eq!(issued.token, "ghs_app");
    assert!(issued.expires_at.is_some());
}
