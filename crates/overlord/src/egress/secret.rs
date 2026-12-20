//! The secret an egress call names ([`SecretRef`]) and how overlordd gets its value ([`resolve`]), through the stores
//! that already hold secrets, never a store of its own: a `secret:<scope>/<NAME>` is the host's sealed store
//! (`overlord secret`, [`crate::secrets::SecretStore`]); an `op://…` or `bw://…` is the vault, read on a vault node
//! through the provider's open window, which only the user opens (`unlock_vault`, Touch ID or an SSH login). The value
//! is registered with the vault's cleaner, so no output through it shows it.

use overlord_core::{Env, Error};
use overlord_db::Db;
use overlord_node_proto::vault::Provider;

use super::Owner;
use crate::node::link::Links;
use crate::secrets::{Scope, SecretStore};

/// A secret by reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretRef {
    /// `secret:<scope>/<NAME>`: the host's sealed store.
    Sealed { scope: Scope, name: String },
    /// `op://<vault>/<item>/<field>` or `bw://<item id>/<field>`: the vault, on a node.
    Vault(String),
}

impl SecretRef {
    /// The ref `text` names, or why it names none.
    pub fn parse(text: &str) -> Result<SecretRef, String> {
        let text = text.trim();
        if let Some(rest) = text.strip_prefix("secret:") {
            let (scope, name) = rest
                .split_once('/')
                .and_then(|(scope, name)| Some((Scope::parse(scope)?, name)))
                .filter(|(_, name)| {
                    !name.is_empty()
                        && name
                            .chars()
                            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                })
                .ok_or_else(|| {
                    format!("`secret.ref` {text}: a stored secret is `secret:perso/NAME` or `secret:work/NAME`, NAME in capitals, digits and _")
                })?;
            return Ok(SecretRef::Sealed {
                scope,
                name: name.to_owned(),
            });
        }
        if crate::vault::template::is_ref(text) && vault_item(text).is_some() {
            return Ok(SecretRef::Vault(text.to_owned()));
        }
        Err(format!(
            "`secret.ref` {text}: `op://<vault>/<item>/<field>`, `bw://<item id>/<field>`, or `secret:perso/NAME`"
        ))
    }

    /// The ref as written: what consent binds and the card shows. Never the value.
    pub fn shown(&self) -> String {
        match self {
            SecretRef::Sealed { scope, name } => format!("secret:{scope}/{name}"),
            SecretRef::Vault(reference) => reference.clone(),
        }
    }
}

/// The item `reference` names: `<vault>/<item>` of an `op://` ref, the id of a `bw://` one.
fn vault_item(reference: &str) -> Option<String> {
    if let Some(rest) = reference.strip_prefix("op://") {
        let mut parts = rest.split('/');
        let (vault, item) = (parts.next()?, parts.next()?);
        return (!vault.is_empty() && !item.is_empty() && parts.next().is_some())
            .then(|| format!("{vault}/{item}"));
    }
    let (id, field) = reference.strip_prefix("bw://")?.split_once('/')?;
    (!id.is_empty() && !field.is_empty()).then(|| id.to_owned())
}

/// Who reads through a window for `owner` of workspace `key`, as the vault node's log names the caller.
pub fn vault_session(key: &str, owner: &Owner) -> String {
    format!("{}@{key}", owner.key())
}

/// The value of `reference` for `owner` of workspace `key`. The sealed store opens on this host; the vault reads
/// through the provider's open window. Refused, naming the fix, for a secret never set, or no window open.
pub async fn resolve(
    deps: &crate::api::ApiDeps,
    key: &str,
    owner: &Owner,
    reference: &SecretRef,
) -> Result<Vec<u8>, Error> {
    let (db, env, links, now): (&std::sync::Mutex<Db>, &Env, &Links, f64) =
        (&deps.db, &deps.env, &deps.nodes, deps.now());
    let value = match reference {
        SecretRef::Sealed { scope, name } => {
            let db = crate::locks::lock(db);
            let store = SecretStore::new(&db, env);
            let row = store.stored_one(*scope, name)?.ok_or_else(|| {
                Error::refused(format!(
                    "secret {scope}/{name} is not set: the user sets it with `overlord secret set {scope} {name}`"
                ))
            })?;
            let value = store.open(&row).map_err(|e| {
                Error::refused(format!("secret {scope}/{name} cannot be opened: {}", e.0))
            })?;
            store.mark_read(*scope, name, now);
            value.into_bytes()
        }
        SecretRef::Vault(reference) => resolve_vault(links, key, owner, reference).await?,
    };
    crate::vault::run::hold(&links.vault.cleaner, &value);
    Ok(value)
}

async fn resolve_vault(
    links: &Links,
    key: &str,
    owner: &Owner,
    reference: &str,
) -> Result<Vec<u8>, Error> {
    let provider = Provider::of_ref(reference)
        .ok_or_else(|| Error::refused(format!("{reference}: no vault provider")))?;
    let window = links.window_node(provider).ok_or_else(|| {
        Error::refused(format!(
            "no_window: no {} window is open on an online node: the user opens one with unlock_vault, then the call is \
             made again",
            provider.as_str()
        ))
    })?;
    crate::cli::credential::read_window(
        links,
        &window,
        vec![reference.to_owned()],
        &vault_session(key, owner),
    )
    .await?
    .remove(reference)
    .ok_or_else(|| {
        Error::internal(format!(
            "node {} answered no value for {reference}",
            window.node_name
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::{SecretRef, vault_item};
    use crate::secrets::Scope;

    #[test]
    fn a_ref_names_the_sealed_store_or_a_vault_item_and_nothing_else() {
        assert_eq!(
            SecretRef::parse("secret:perso/OPENWEATHER_KEY"),
            Ok(SecretRef::Sealed {
                scope: Scope::Perso,
                name: "OPENWEATHER_KEY".into()
            })
        );
        assert_eq!(
            SecretRef::parse("op://Private/Open Weather/credential").map(|r| r.shown()),
            Ok("op://Private/Open Weather/credential".to_owned())
        );
        assert_eq!(
            vault_item("op://Private/Open Weather/credential").as_deref(),
            Some("Private/Open Weather")
        );
        assert_eq!(vault_item("bw://0f3a/password").as_deref(), Some("0f3a"));
        for bad in [
            "secret:team/K",
            "secret:perso/lower",
            "secret:perso/",
            "op://Private/item",
            "env:HOME",
            "KEY",
        ] {
            assert!(SecretRef::parse(bad).is_err(), "{bad}");
        }
    }
}
