//! 1Password through `op` (spec section 3 and 4): the account, the sign-in with the password on stdin, the keepalive,
//! the sign-out, the search for refs and the reads of refs. Every call runs with `OP_BIOMETRIC_UNLOCK_ENABLED=false`
//! ([`Clis`]): the CLI's own sign-in, never the desktop app's.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use overlord_node_proto::vault::{
    FieldKind, FoundField, FoundItem, ItemCategory, Provider, ResolvedRef,
};
use serde::Deserialize;

use super::blacklist::{Blacklist, ItemIds};
use super::cli::{Clis, Tool};
use super::matching;
use super::secret::Secret;
use crate::vault::resolved_of;

/// The node setting naming the 1Password account when `op` knows several: a user uuid, account uuid, URL or email.
pub const ACCOUNT_SETTING: &str = "OVERLORD_VAULT_OP_ACCOUNT";

/// One account of `op account list --format json`.
#[derive(Debug, Deserialize)]
struct OpAccount {
    user_uuid: Option<String>,
    account_uuid: Option<String>,
    url: Option<String>,
    email: Option<String>,
}

impl OpAccount {
    fn names(&self, setting: &str) -> bool {
        [&self.user_uuid, &self.account_uuid, &self.url, &self.email]
            .into_iter()
            .flatten()
            .any(|name| name.eq_ignore_ascii_case(setting))
    }
}

/// The user uuid of the account `listed` (`op account list --format json`) names: the one `setting` names, else the
/// only one.
pub fn pick_account(listed: &str, setting: Option<&str>) -> Result<String, String> {
    let accounts: Vec<OpAccount> =
        serde_json::from_str(listed).map_err(|e| format!("`op account list` is not JSON: {e}"))?;
    let chosen = match setting.filter(|s| !s.is_empty()) {
        Some(setting) => accounts
            .iter()
            .find(|account| account.names(setting))
            .ok_or_else(|| {
                format!(
                    "{ACCOUNT_SETTING}={setting} names none of op's {} accounts",
                    accounts.len()
                )
            })?,
        None => match accounts.as_slice() {
            [one] => one,
            [] => return Err("`op` knows no account: `op account add` adds one".to_owned()),
            many => {
                return Err(format!(
                    "`op` knows {} accounts: set {ACCOUNT_SETTING} on the node to the one to open",
                    many.len()
                ));
            }
        },
    };
    chosen
        .user_uuid
        .clone()
        .filter(|uuid| !uuid.is_empty())
        .ok_or_else(|| "the 1Password account has no user uuid".to_owned())
}

/// The account the node opens: the user uuid of `op account list`'s account.
pub async fn account(clis: &Clis) -> Result<String, String> {
    let ran = clis
        .run(
            Tool::Op,
            &["account", "list", "--format", "json"],
            &[],
            None,
        )
        .await?;
    if !ran.ok() {
        return Err(format!("`op account list`: {}", ran.why()));
    }
    pick_account(&ran.text(), clis.env().get(ACCOUNT_SETTING))
}

/// What `op` prints on stderr when 1Password no longer holds the session: it expired after 30 idle minutes, or it was
/// signed out. Seen on op 2.42 (`You are not currently signed in. Please run `op signin --help` …`) and in op 2.43's
/// own strings (`session expired, sign in to create a new session`).
const SIGNED_OUT: [&str; 2] = ["You are not currently signed in", "session expired"];

/// A failed `op` call: why, for an error text, and whether 1Password said the session is gone.
#[derive(Debug)]
pub struct OpFailed {
    pub why: String,
    /// 1Password no longer holds the session: only a new sign-in brings it back, and the node signs in only under a
    /// new approval.
    pub signed_out: bool,
}

/// A failure that is not 1Password's word on the session: `op` could not start or timed out, its output is not JSON.
impl From<String> for OpFailed {
    fn from(why: String) -> OpFailed {
        OpFailed {
            why,
            signed_out: false,
        }
    }
}

impl fmt::Display for OpFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.why)
    }
}

/// The variable `op` reads the session token of `account` from.
pub fn session_var(account: &str) -> String {
    format!("OP_SESSION_{account}")
}

/// `op signin --account <account> --raw`, `password` on stdin: the session token.
pub async fn sign_in(clis: &Clis, account: &str, password: &Secret) -> Result<Secret, String> {
    let ran = clis
        .run(
            Tool::Op,
            &["signin", "--account", account, "--raw"],
            &[],
            Some(password),
        )
        .await?;
    let text = ran.text();
    let token = text.trim();
    if !ran.ok() || token.is_empty() {
        return Err(format!("`op signin`: {}", ran.why()));
    }
    Ok(Secret::new(token))
}

/// Run `op` with `args` in `account`'s session `token`; its stdout's bytes when it succeeded.
async fn in_session(
    clis: &Clis,
    account: &str,
    token: &Secret,
    args: &[&str],
) -> Result<Vec<u8>, OpFailed> {
    in_session_fed(clis, account, token, args, None).await
}

/// [`in_session`], `stdin` written to `op`'s stdin when given.
async fn in_session_fed(
    clis: &Clis,
    account: &str,
    token: &Secret,
    args: &[&str],
    stdin: Option<&Secret>,
) -> Result<Vec<u8>, OpFailed> {
    let var = session_var(account);
    let ran = clis
        .run(Tool::Op, args, &[(var.as_str(), token)], stdin)
        .await?;
    if ran.ok() {
        Ok(ran.stdout)
    } else {
        Err(OpFailed {
            why: format!(
                "`op {}`: {}",
                args.first().copied().unwrap_or_default(),
                ran.why()
            ),
            signed_out: SIGNED_OUT.iter().any(|said| ran.stderr.contains(said)),
        })
    }
}

/// `op vault list --cache=false`: a call 1Password answers itself, so it counts as activity and keeps the session from
/// its 30-minute idle expiry, and it fails `signed_out` once 1Password dropped the session. Not `op whoami`, which
/// asks 1Password nothing: it neither resets the idle timer nor sees the session gone. Not from `op`'s cache, which
/// spares 1Password the call.
pub async fn keepalive(clis: &Clis, account: &str, token: &Secret) -> Result<(), OpFailed> {
    in_session(
        clis,
        account,
        token,
        &["vault", "list", "--account", account, "--cache=false"],
    )
    .await
    .map(drop)
}

/// `op signout --account <account>`, best effort: what ends the window is the node dropping the token (spec "The op
/// session trap"); 1Password expires the session after 30 idle minutes in any case.
pub async fn close(clis: &Clis, account: &str, token: &Secret) -> Result<(), String> {
    in_session(clis, account, token, &["signout", "--account", account])
        .await
        .map(drop)
        .map_err(|failed| failed.why)
}

#[derive(Debug, Deserialize)]
struct OpVault {
    id: String,
    #[serde(default)]
    name: String,
}

/// One item of `op item list`: no value in it.
#[derive(Debug, Deserialize)]
struct OpListed {
    id: String,
    #[serde(default)]
    title: String,
    vault: OpVault,
}

/// One field of `op item get`: its value is never read into memory beyond the raw output.
#[derive(Debug, Deserialize)]
struct OpField {
    id: String,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    label: String,
}

#[derive(Debug, Deserialize)]
struct OpItem {
    #[serde(default)]
    fields: Vec<OpField>,
}

/// A name usable as a ref segment: none holding `/`, and unique among its peers.
fn segment<'a>(name: &'a str, id: &'a str, shared: bool) -> &'a str {
    if name.is_empty() || name.contains('/') || shared {
        id
    } else {
        name
    }
}

/// Items `blacklist` does not hold whose title matches `query`, each with its fields' refs (`op://<vault>/<item>/<field>`): no
/// value. An item it leaves out is never read.
pub async fn search(
    clis: &Clis,
    account: &str,
    token: &Secret,
    query: &str,
    blacklist: &Blacklist,
) -> Result<Vec<FoundItem>, OpFailed> {
    let listed = in_session(clis, account, token, &["item", "list", "--format", "json"]).await?;
    let listed: Vec<OpListed> =
        serde_json::from_slice(&listed).map_err(|e| format!("`op item list` is not JSON: {e}"))?;
    let mut vault_ids: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
    let mut titles: BTreeMap<(&str, String), usize> = BTreeMap::new();
    for item in &listed {
        vault_ids
            .entry(item.vault.name.to_lowercase())
            .or_default()
            .insert(&item.vault.id);
        *titles
            .entry((item.vault.id.as_str(), item.title.to_lowercase()))
            .or_default() += 1;
    }
    let covered: Vec<&OpListed> = listed
        .iter()
        .filter(|item| {
            !blacklist.blocks(&ItemIds::Op {
                vault: item.vault.id.clone(),
                item: item.id.clone(),
            })
        })
        .collect();
    let shown: Vec<&str> = covered.iter().map(|item| item.title.as_str()).collect();
    let mut found = Vec::new();
    for at in matching::pick(&shown, query) {
        let Some(item) = covered.get(at).copied() else {
            continue;
        };
        let got = in_session(
            clis,
            account,
            token,
            &["item", "get", &item.id, "--format", "json"],
        )
        .await?;
        let got: OpItem = serde_json::from_slice(&got)
            .map_err(|e| format!("`op item get {}` is not JSON: {e}", item.id))?;
        drop_values_and_build(item, &got, &vault_ids, &titles, &mut found);
    }
    Ok(found)
}

fn drop_values_and_build(
    item: &OpListed,
    got: &OpItem,
    vault_ids: &BTreeMap<String, BTreeSet<&str>>,
    titles: &BTreeMap<(&str, String), usize>,
    found: &mut Vec<FoundItem>,
) {
    let vault_shared = vault_ids
        .get(&item.vault.name.to_lowercase())
        .is_some_and(|ids| ids.len() > 1);
    let title_shared = titles
        .get(&(item.vault.id.as_str(), item.title.to_lowercase()))
        .is_some_and(|n| *n > 1);
    let vault = segment(&item.vault.name, &item.vault.id, vault_shared);
    let title = segment(&item.title, &item.id, title_shared);
    let mut labels: BTreeMap<String, usize> = BTreeMap::new();
    for field in &got.fields {
        *labels.entry(field.label.to_lowercase()).or_default() += 1;
    }
    let fields = got
        .fields
        .iter()
        .map(|field| {
            let shared = labels
                .get(&field.label.to_lowercase())
                .is_some_and(|n| *n > 1);
            let name = segment(&field.label, &field.id, shared);
            FoundField {
                label: if field.label.is_empty() {
                    field.id.clone()
                } else {
                    field.label.clone()
                },
                kind: field.kind.to_lowercase(),
                reference: format!("op://{vault}/{title}/{name}"),
            }
        })
        .collect();
    found.push(FoundItem {
        provider: Provider::OnePassword,
        vault: Some(item.vault.name.clone()),
        item: item.title.clone(),
        id: item.id.clone(),
        fields,
    });
}

/// The ids of every item a ref segment pair names: `op item list --vault <vault>` (no value in it), then each item
/// whose vault's name or id is `vault` and whose title or id is `item`, ignoring case. Every one is returned: a ref
/// naming a title several items share may read any of them, so each must pass the blacklist. Empty when none.
pub async fn item_ids(
    clis: &Clis,
    account: &str,
    token: &Secret,
    vault: &str,
    item: &str,
) -> Result<Vec<ItemIds>, OpFailed> {
    let listed = in_session(
        clis,
        account,
        token,
        &["item", "list", "--vault", vault, "--format", "json"],
    )
    .await?;
    let listed: Vec<OpListed> =
        serde_json::from_slice(&listed).map_err(|e| format!("`op item list` is not JSON: {e}"))?;
    let same = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
    Ok(listed
        .into_iter()
        .filter(|listed| {
            (same(&listed.vault.name, vault) || same(&listed.vault.id, vault))
                && (same(&listed.title, item) || same(&listed.id, item))
        })
        .map(|listed| ItemIds::Op {
            vault: listed.vault.id,
            item: listed.id,
        })
        .collect())
}

/// A vault of `op vault list`: its id and name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultName {
    pub id: String,
    pub name: String,
}

/// `op vault list --format json`: every vault the account sees, no item in it.
pub async fn vaults(
    clis: &Clis,
    account: &str,
    token: &Secret,
) -> Result<Vec<VaultName>, OpFailed> {
    let listed = in_session(
        clis,
        account,
        token,
        &["vault", "list", "--account", account, "--format", "json"],
    )
    .await?;
    let listed: Vec<OpVault> =
        serde_json::from_slice(&listed).map_err(|e| format!("`op vault list` is not JSON: {e}"))?;
    Ok(listed
        .into_iter()
        .map(|v| VaultName {
            id: v.id,
            name: v.name,
        })
        .collect())
}

/// The titles of the items in the vault of id `vault`: `op item list --vault <id>` (no value in it), kept to those
/// whose vault is `vault`.
pub async fn titles_in(
    clis: &Clis,
    account: &str,
    token: &Secret,
    vault: &str,
) -> Result<Vec<String>, OpFailed> {
    let listed = in_session(
        clis,
        account,
        token,
        &["item", "list", "--vault", vault, "--format", "json"],
    )
    .await?;
    let listed: Vec<OpListed> =
        serde_json::from_slice(&listed).map_err(|e| format!("`op item list` is not JSON: {e}"))?;
    Ok(listed
        .into_iter()
        .filter(|item| item.vault.id == vault)
        .map(|item| item.title)
        .collect())
}

/// 1Password's name of a category, as its item JSON writes it.
const fn op_category(category: ItemCategory) -> &'static str {
    match category {
        ItemCategory::ApiCredential => "API_CREDENTIAL",
        ItemCategory::Password => "PASSWORD",
        ItemCategory::Login => "LOGIN",
        ItemCategory::SecureNote => "SECURE_NOTE",
        ItemCategory::Server => "SERVER",
        ItemCategory::Database => "DATABASE",
    }
}

/// 1Password's name of a field type, as its item JSON writes it.
const fn op_field_type(kind: FieldKind) -> &'static str {
    match kind {
        FieldKind::Concealed => "CONCEALED",
        FieldKind::Text => "STRING",
        FieldKind::Url => "URL",
        FieldKind::Email => "EMAIL",
    }
}

/// One field of an item to create, with its value.
#[derive(Debug)]
pub struct FilledField {
    pub label: String,
    pub kind: FieldKind,
    pub value: Secret,
}

/// The item JSON `op item create -` reads on stdin: the title first, the category, then each field (no id: 1Password
/// makes one). A [`Secret`], since it holds the values.
pub fn item_template(title: &str, category: ItemCategory, fields: &[FilledField]) -> Secret {
    #[derive(serde::Serialize)]
    struct Field<'a> {
        #[serde(rename = "type")]
        kind: &'static str,
        label: &'a str,
        value: &'a str,
    }
    #[derive(serde::Serialize)]
    struct Template<'a> {
        title: &'a str,
        category: &'static str,
        fields: Vec<Field<'a>>,
    }
    let template = Template {
        title,
        category: op_category(category),
        fields: fields
            .iter()
            .map(|f| Field {
                kind: op_field_type(f.kind),
                label: &f.label,
                value: f.value.expose(),
            })
            .collect(),
    };
    // A struct of strings always serializes.
    Secret::new(serde_json::to_string(&template).unwrap_or_default())
}

/// One field of the item `op item create` prints: its value is never read into memory beyond the raw output.
#[derive(Debug, Deserialize)]
struct OpCreatedField {
    #[serde(default)]
    id: String,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    label: String,
}

#[derive(Debug, Deserialize)]
struct OpCreated {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    fields: Vec<OpCreatedField>,
}

/// An item to create: where, its tags, its item JSON ([`item_template`]) and its fields' labels.
#[derive(Debug)]
pub struct NewItem<'a> {
    pub vault: &'a VaultName,
    /// Another vault has the same name, so the refs name the vault by id.
    pub vault_shared: bool,
    pub tags: &'a [String],
    pub template: &'a Secret,
    pub labels: &'a [String],
}

/// `op item create --vault <vault id> --tags <tags> --format json -`, the template on stdin, never in argv: the item
/// made, its fields named by the labels (a category's empty built-in fields left out) with their refs.
pub async fn create(
    clis: &Clis,
    account: &str,
    token: &Secret,
    new: &NewItem<'_>,
) -> Result<FoundItem, OpFailed> {
    let NewItem {
        vault,
        vault_shared,
        tags,
        template,
        labels,
    } = *new;
    let tags = tags.join(",");
    let created = in_session_fed(
        clis,
        account,
        token,
        &[
            "item", "create", "--vault", &vault.id, "--tags", &tags, "--format", "json", "-",
        ],
        Some(template),
    )
    .await?;
    let created: OpCreated = serde_json::from_slice(&created)
        .map_err(|e| format!("`op item create` printed no item JSON: {e}"))?;
    let vault_segment = segment(&vault.name, &vault.id, vault_shared);
    let title_segment = segment(&created.title, &created.id, false);
    let fields = created
        .fields
        .iter()
        .filter(|f| labels.iter().any(|l| l.eq_ignore_ascii_case(&f.label)))
        .map(|f| FoundField {
            label: f.label.clone(),
            kind: f.kind.to_lowercase(),
            reference: format!(
                "op://{vault_segment}/{title_segment}/{}",
                segment(&f.label, &f.id, false)
            ),
        })
        .collect();
    Ok(FoundItem {
        provider: Provider::OnePassword,
        vault: Some(vault.name.clone()),
        item: created.title,
        id: created.id,
        fields,
    })
}

/// Whether `reference` has the shape of a 1Password secret reference: `op://<vault>/<item>/[<section>/]<field>`.
pub fn well_formed(reference: &str) -> bool {
    reference.strip_prefix("op://").is_some_and(|rest| {
        let parts: Vec<&str> = rest.split('/').collect();
        (3..=4).contains(&parts.len()) && parts.iter().all(|p| !p.is_empty())
    })
}

/// What `op read` gives for a one-time password field read without an attribute: its seed, never wanted.
const OTP_SEED_PREFIX: &[u8] = b"otpauth://";

/// Each ref's value, `op read` by `op read`; Err names the first ref that cannot be read. A one-time password field
/// gives its current code: read bare, `op` gives the `otpauth://` seed, so it is read again with `?attribute=otp`.
pub async fn resolve(
    clis: &Clis,
    account: &str,
    token: &Secret,
    refs: &[String],
) -> Result<Vec<ResolvedRef>, OpFailed> {
    fn of_ref(reference: &str) -> impl FnOnce(OpFailed) -> OpFailed + '_ {
        move |failed| OpFailed {
            why: format!("{reference}: {}", failed.why),
            ..failed
        }
    }
    let mut values = Vec::with_capacity(refs.len());
    for reference in refs {
        if !well_formed(reference) {
            return Err(OpFailed::from(format!(
                "{reference}: not an op://<vault>/<item>/<field> ref"
            )));
        }
        let mut value = in_session(clis, account, token, &["read", "--no-newline", reference])
            .await
            .map_err(of_ref(reference))?;
        if value.starts_with(OTP_SEED_PREFIX) && !reference.contains('?') {
            let code = format!("{reference}?attribute=otp");
            value = in_session(clis, account, token, &["read", "--no-newline", &code])
                .await
                .map_err(of_ref(reference))?;
        }
        values.push(resolved_of(reference.clone(), value));
    }
    Ok(values)
}
