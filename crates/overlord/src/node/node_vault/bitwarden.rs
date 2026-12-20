//! Bitwarden through `bw` (spec section 3 and 4), in the node's own data dir (`<vault dir>/bw`, 0700), never the
//! user's: the account learnt from the user's `bw status`, the login or unlock with the password in
//! `OVERLORD_BW_PASSWORD` (`--passwordenv`), a two-step code asked through the platform, the lock, the search for refs
//! (`bw://<item id>/<field>`) and the reads of refs.

use std::collections::BTreeMap;
use std::time::Duration;

use overlord_node_proto::vault::{FoundField, FoundItem, Provider, ResolvedRef};
use serde::Deserialize;
use serde::de::IgnoredAny;

use super::blacklist::{Blacklist, ItemIds};
use super::cli::{Clis, Tool};
use super::matching;
use super::platform::{AskKind, Asked, VaultPlatform};
use super::secret::Secret;
use crate::vault::resolved_of;

/// The variable `--passwordenv` names: the password is set there on the one `bw login`/`bw unlock` child.
pub const PASSWORD_VAR: &str = "OVERLORD_BW_PASSWORD";
/// The variable `bw` reads the session token from.
pub const SESSION_VAR: &str = "BW_SESSION";
/// The node setting naming the two-step method of a `bw login --method` (default 0, an authenticator app).
pub const TWO_STEP_SETTING: &str = "OVERLORD_VAULT_BW_TWO_STEP";

/// The Bitwarden account the node signs in to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BwAccount {
    pub email: String,
    /// A self-hosted server's URL; none for bitwarden.com.
    pub server: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BwStatus {
    server_url: Option<String>,
    user_email: Option<String>,
    #[serde(default)]
    status: String,
}

async fn status(clis: &Clis, tool: Tool) -> Result<BwStatus, String> {
    let ran = clis.run(tool, &["status"], &[], None).await?;
    if !ran.ok() {
        return Err(format!("`bw status`: {}", ran.why()));
    }
    serde_json::from_str(ran.text().trim()).map_err(|e| format!("`bw status` is not JSON: {e}"))
}

/// The account: the user's own `bw status` (their default data dir, read only), else the node's own logged-in one.
pub async fn account(clis: &Clis) -> Result<BwAccount, String> {
    let of_user = status(clis, Tool::BwOfUser).await?;
    if let Some(email) = of_user.user_email.filter(|e| !e.is_empty()) {
        return Ok(BwAccount {
            email,
            server: of_user.server_url.filter(|s| !s.is_empty()),
        });
    }
    if clis.bw_data_dir().is_dir() {
        let own = status(clis, Tool::Bw).await?;
        if own.status != "unauthenticated"
            && let Some(email) = own.user_email.filter(|e| !e.is_empty())
        {
            return Ok(BwAccount {
                email,
                server: own.server_url.filter(|s| !s.is_empty()),
            });
        }
    }
    Err("`bw status` names no account: `bw login` once on this machine".to_owned())
}

/// Why a sign-in did not open a session.
#[derive(Debug)]
pub enum SignInFailed {
    /// The vault refused it, or `bw` failed: the text says why.
    Refused(String),
    /// The two-step code prompt was cancelled.
    Cancelled,
    /// The two-step code prompt had no answer in time.
    TimedOut,
}

fn demands_two_step(ran: &super::cli::Ran) -> bool {
    let said = format!("{}\n{}", ran.stderr, ran.text()).to_lowercase();
    said.contains("two-step") || said.contains("two step") || said.contains("--code")
}

/// Log in (logged out) or unlock (logged in) with `password`, then `bw sync`: the session token.
pub async fn sign_in(
    clis: &Clis,
    account: &BwAccount,
    password: &Secret,
    platform: &dyn VaultPlatform,
    within: Duration,
) -> Result<Secret, SignInFailed> {
    clis.make_bw_data_dir().map_err(SignInFailed::Refused)?;
    let own = status(clis, Tool::Bw)
        .await
        .map_err(SignInFailed::Refused)?;
    let with_password = [(PASSWORD_VAR, password)];
    let ran = if own.status == "unauthenticated" {
        if let Some(server) = &account.server {
            let set = clis
                .run(Tool::Bw, &["config", "server", server], &[], None)
                .await
                .map_err(SignInFailed::Refused)?;
            if !set.ok() {
                return Err(SignInFailed::Refused(format!(
                    "`bw config server`: {}",
                    set.why()
                )));
            }
        }
        let login = [
            "login",
            account.email.as_str(),
            "--passwordenv",
            PASSWORD_VAR,
            "--raw",
        ];
        let ran = clis
            .run(Tool::Bw, &login, &with_password, None)
            .await
            .map_err(SignInFailed::Refused)?;
        if ran.ok() || !demands_two_step(&ran) {
            ran
        } else {
            let code = match platform
                .ask("Your Bitwarden two-step code", AskKind::Code, within)
                .await
            {
                Asked::Given(code) => code,
                Asked::Cancelled => return Err(SignInFailed::Cancelled),
                Asked::TimedOut => return Err(SignInFailed::TimedOut),
            };
            let method = clis.env().get(TWO_STEP_SETTING).unwrap_or("0").to_owned();
            let mut args = login.to_vec();
            args.extend(["--method", method.as_str(), "--code", code.expose()]);
            clis.run(Tool::Bw, &args, &with_password, None)
                .await
                .map_err(SignInFailed::Refused)?
        }
    } else {
        clis.run(
            Tool::Bw,
            &["unlock", "--passwordenv", PASSWORD_VAR, "--raw"],
            &with_password,
            None,
        )
        .await
        .map_err(SignInFailed::Refused)?
    };
    let text = ran.text();
    let token = text.trim();
    if !ran.ok() || token.is_empty() {
        return Err(SignInFailed::Refused(format!("`bw`: {}", ran.why())));
    }
    let token = Secret::new(token);
    if let Err(why) = in_session(clis, &token, &["sync"]).await {
        tracing::warn!("node vault: Bitwarden opened, its sync failed: {why}");
    }
    Ok(token)
}

/// Run `bw` with `args` in the session `token`; its stdout when it succeeded.
async fn in_session(clis: &Clis, token: &Secret, args: &[&str]) -> Result<String, String> {
    let ran = clis
        .run(Tool::Bw, args, &[(SESSION_VAR, token)], None)
        .await?;
    if ran.ok() {
        Ok(ran.text().into_owned())
    } else {
        Err(format!(
            "`bw {}`: {}",
            args.first().copied().unwrap_or_default(),
            ran.why()
        ))
    }
}

/// `bw lock`: the session ends.
pub async fn close(clis: &Clis, token: &Secret) -> Result<(), String> {
    in_session(clis, token, &["lock"]).await.map(drop)
}

/// A login's parts, present or not: their values are skipped as they are read.
#[derive(Debug, Default, Deserialize)]
struct BwLogin {
    username: Option<IgnoredAny>,
    password: Option<IgnoredAny>,
    totp: Option<IgnoredAny>,
    #[serde(default)]
    uris: Option<Vec<IgnoredAny>>,
}

#[derive(Debug, Deserialize)]
struct BwCustom {
    #[serde(default)]
    name: String,
    #[serde(default, rename = "type")]
    kind: u8,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BwItem {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    folder_id: Option<String>,
    #[serde(default)]
    organization_id: Option<String>,
    #[serde(default)]
    collection_ids: Option<Vec<String>>,
    login: Option<BwLogin>,
    notes: Option<IgnoredAny>,
    #[serde(default)]
    fields: Option<Vec<BwCustom>>,
}

impl BwItem {
    fn ids(&self) -> ItemIds {
        ItemIds::Bw {
            item: self.id.clone(),
            folder: self.folder_id.clone(),
            organization: self.organization_id.clone(),
            collections: self.collection_ids.clone().unwrap_or_default(),
        }
    }
}

fn field(item: &BwItem, name: &str, kind: &str) -> FoundField {
    FoundField {
        label: name.to_owned(),
        kind: kind.to_owned(),
        reference: format!("bw://{}/{name}", item.id),
    }
}

fn fields_of(item: &BwItem) -> Vec<FoundField> {
    let mut fields = Vec::new();
    if let Some(login) = &item.login {
        if login.username.is_some() {
            fields.push(field(item, "username", "string"));
        }
        if login.password.is_some() {
            fields.push(field(item, "password", "password"));
        }
        if login.totp.is_some() {
            fields.push(field(item, "totp", "totp"));
        }
        if login.uris.as_ref().is_some_and(|uris| !uris.is_empty()) {
            fields.push(field(item, "uri", "uri"));
        }
    }
    if item.notes.is_some() {
        fields.push(field(item, "notes", "notes"));
    }
    for custom in item.fields.iter().flatten().filter(|f| !f.name.is_empty()) {
        let kind = match custom.kind {
            0 => "text",
            1 => "hidden",
            2 => "boolean",
            _ => "linked",
        };
        fields.push(field(item, &custom.name, kind));
    }
    fields
}

/// Items `blacklist` does not hold whose name matches `query`, each with its fields' refs (`bw://<item id>/<field>`): no value.
pub async fn search(
    clis: &Clis,
    token: &Secret,
    query: &str,
    blacklist: &Blacklist,
) -> Result<Vec<FoundItem>, String> {
    let listed = in_session(clis, token, &["list", "items", "--search", query]).await?;
    let listed: Vec<BwItem> = serde_json::from_str(listed.trim())
        .map_err(|e| format!("`bw list items` is not JSON: {e}"))?;
    let covered: Vec<&BwItem> = listed
        .iter()
        .filter(|item| !blacklist.blocks(&item.ids()))
        .collect();
    let names: Vec<&str> = covered.iter().map(|item| item.name.as_str()).collect();
    Ok(matching::pick(&names, query)
        .into_iter()
        .filter_map(|at| covered.get(at).copied())
        .map(|item| FoundItem {
            provider: Provider::Bitwarden,
            vault: None,
            item: item.name.clone(),
            id: item.id.clone(),
            fields: fields_of(item),
        })
        .collect())
}

/// The ids of the item `id` names (`bw get item <id>`): its own, its folder's, organization's and collections'. The
/// values in the answer are skipped as it is read.
pub async fn item_ids(clis: &Clis, token: &Secret, id: &str) -> Result<ItemIds, String> {
    let got = in_session(clis, token, &["get", "item", id]).await?;
    let item: BwItem = serde_json::from_str(got.trim())
        .map_err(|e| format!("`bw get item {id}` is not JSON: {e}"))?;
    Ok(item.ids())
}

/// `bw://<id>/<field>` as its id and field.
pub fn split_ref(reference: &str) -> Option<(&str, &str)> {
    let (id, field) = reference.strip_prefix("bw://")?.split_once('/')?;
    (!id.is_empty() && !field.is_empty()).then_some((id, field))
}

/// The text of `value` when it is a string, or a boolean or number as text.
fn text_of(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// `field` of the item `bw get item` answered.
fn pick_field(item: &serde_json::Value, field: &str) -> Option<String> {
    let login = item.get("login");
    match field {
        "username" | "password" => login?.get(field).and_then(text_of),
        "notes" => item.get("notes").and_then(text_of),
        "uri" => login?.get("uris")?.get(0)?.get("uri").and_then(text_of),
        _ => item
            .get("fields")?
            .as_array()?
            .iter()
            .find(|f| f.get("name").and_then(serde_json::Value::as_str) == Some(field))?
            .get("value")
            .and_then(text_of),
    }
}

/// Each ref's value, read out of `bw get item <id>` (`bw get totp <id>` for `totp`); Err names the first ref that
/// cannot be read.
pub async fn resolve(
    clis: &Clis,
    token: &Secret,
    refs: &[String],
) -> Result<Vec<ResolvedRef>, String> {
    let mut items: BTreeMap<String, serde_json::Value> = BTreeMap::new();
    let mut values = Vec::with_capacity(refs.len());
    for reference in refs {
        let (id, field) = split_ref(reference)
            .ok_or_else(|| format!("{reference}: not a bw://<item id>/<field> ref"))?;
        let value = if field == "totp" {
            in_session(clis, token, &["get", "totp", id])
                .await
                .map(|code| code.trim().to_owned())
                .map_err(|why| format!("{reference}: {why}"))?
        } else {
            if !items.contains_key(id) {
                let got = in_session(clis, token, &["get", "item", id])
                    .await
                    .map_err(|why| format!("{reference}: {why}"))?;
                let item = serde_json::from_str(got.trim())
                    .map_err(|e| format!("{reference}: `bw get item` is not JSON: {e}"))?;
                items.insert(id.to_owned(), item);
            }
            items
                .get(id)
                .and_then(|item| pick_field(item, field))
                .ok_or_else(|| format!("{reference}: item {id} has no field {field}"))?
        };
        values.push(resolved_of(reference.clone(), value.into_bytes()));
    }
    Ok(values)
}
