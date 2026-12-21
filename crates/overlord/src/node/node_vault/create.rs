//! A vault node's `create` (ticket `vault-write-tool`): one new item through the open 1Password window, after its own
//! approval on the Mac. The order, each step refusing the whole call:
//!
//! 1. the call fits ([`create_problem`]), the node is a Mac's (biometric) vault node whose helper draws the approval,
//!    the provider is 1Password (Bitwarden items are not created yet), and its window is open;
//! 2. the vault exists, the blacklist does not hold it, and it holds no item of that title (never an overwrite, never a
//!    duplicate);
//! 3. the user approves on the Mac ([`approval_text`]: provider, vault, title, category, field labels, never a value,
//!    the session and its tickets), then a fresh Touch ID: one approval, one item;
//! 4. the fields the central sent no value for are pasted by the user in the helper's window;
//! 5. the title is checked again (the approval took time), then `op item create` reads the item JSON on its stdin.
//!
//! Values move only from the frame or the paste window to `op`'s stdin, held as [`Secret`]s; no log line, refusal or
//! answer carries one.

use std::collections::BTreeSet;
use std::time::Duration;

use overlord_node_proto::vault::{
    APPROVE_WITHIN_S, Authenticate, CREATE_FIELDS_MAX, CREATE_TAGS_MAX, CREATED_TAG, FieldKind,
    ItemCategory, NewField, Provider, VaultAnswer, VaultRefusal,
};

use super::onepassword::{self, FilledField, OpFailed, VaultName};
use super::platform::{Approval, PASTE_FIELDS_MAX, PasteField, Pasted};
use super::secret::Secret;
use super::{
    NodeVault, Refusal, SESSION_MAX_CHARS, VaultSession, provider_name, refusal, refused, shown,
};

/// How long the user has for the approval (the dialog, then Touch ID), and then for each paste window.
#[allow(
    clippy::as_conversions,
    reason = "a u32 widens to u64 losslessly; `u64::from` is not const"
)]
pub const APPROVE_WITHIN: Duration = Duration::from_secs(APPROVE_WITHIN_S as u64);
/// The longest title, vault name or field label, in characters.
const TITLE_MAX_CHARS: usize = 200;
const LABEL_MAX_CHARS: usize = 100;
const TAG_MAX_CHARS: usize = 64;
/// The longest value a field holds, in bytes.
pub const VALUE_MAX_BYTES: usize = 64 * 1024;

/// A `create` call's fields.
#[derive(Debug)]
pub struct Request {
    pub provider: Provider,
    pub vault: String,
    pub title: String,
    pub category: ItemCategory,
    pub fields: Vec<NewField>,
    pub tags: Vec<String>,
    pub session: String,
    pub tickets: Vec<String>,
}

/// Whether `text` is 1 to `max` characters once trimmed, with no control character.
fn plain(text: &str, max: usize) -> bool {
    let chars = text.trim().chars().count();
    (1..=max).contains(&chars) && !text.contains(char::is_control)
}

/// The problem with a create before anything runs, if any: each text plain and bounded, the labels unique (ignoring
/// case), each value given non-empty and bounded, each tag free of commas (`--tags` splits on them).
pub fn create_problem(request: &Request) -> Option<String> {
    if !plain(&request.title, TITLE_MAX_CHARS) {
        return Some(format!(
            "the title is 1 to {TITLE_MAX_CHARS} plain characters"
        ));
    }
    if !plain(&request.vault, TITLE_MAX_CHARS) {
        return Some(format!(
            "the vault is named in 1 to {TITLE_MAX_CHARS} plain characters"
        ));
    }
    if !plain(&request.session, SESSION_MAX_CHARS) {
        return Some(format!(
            "the session name is 1 to {SESSION_MAX_CHARS} plain characters"
        ));
    }
    if request.fields.is_empty() || request.fields.len() > CREATE_FIELDS_MAX {
        return Some(format!(
            "{} fields; an item is created with 1 to {CREATE_FIELDS_MAX}",
            request.fields.len()
        ));
    }
    let mut labels = BTreeSet::new();
    for field in &request.fields {
        if !plain(&field.label, LABEL_MAX_CHARS) {
            return Some(format!(
                "a field's label is 1 to {LABEL_MAX_CHARS} plain characters"
            ));
        }
        if !labels.insert(field.label.trim().to_lowercase()) {
            return Some(format!("two fields are labelled {:?}", field.label.trim()));
        }
        if let Some(value) = &field.value
            && (value.is_empty() || value.len() > VALUE_MAX_BYTES)
        {
            return Some(format!(
                "the value of {:?} is empty or over {VALUE_MAX_BYTES} bytes",
                field.label.trim()
            ));
        }
    }
    if request.tags.len() > CREATE_TAGS_MAX {
        return Some(format!(
            "{} tags; a create names at most {CREATE_TAGS_MAX}",
            request.tags.len()
        ));
    }
    if let Some(tag) = request
        .tags
        .iter()
        .chain(&request.tickets)
        .find(|t| !plain(t, TAG_MAX_CHARS) || t.contains(','))
    {
        return Some(format!(
            "the tag {tag:?} is not 1 to {TAG_MAX_CHARS} plain characters without a comma"
        ));
    }
    None
}

/// Every tag the item gets: [`CREATED_TAG`], each ticket, then the call's own, each once.
pub fn tags_of(request: &Request) -> Vec<String> {
    let mut seen = BTreeSet::new();
    std::iter::once(CREATED_TAG.to_owned())
        .chain(request.tickets.iter().map(|t| t.trim().to_owned()))
        .chain(request.tags.iter().map(|t| t.trim().to_owned()))
        .filter(|t| seen.insert(t.to_lowercase()))
        .collect()
}

/// A category as the approval shows it.
const fn category_name(category: ItemCategory) -> &'static str {
    match category {
        ItemCategory::ApiCredential => "API credential",
        ItemCategory::Password => "Password",
        ItemCategory::Login => "Login",
        ItemCategory::SecureNote => "Secure note",
        ItemCategory::Server => "Server",
        ItemCategory::Database => "Database",
    }
}

/// What the Mac shows for a create's approval: what, where, every field's label and type and where its value comes
/// from (never the value), the tags, and who asks for which tickets. Each text the central wrote goes through
/// [`shown`].
pub fn approval_text(request: &Request, vault: &VaultName, tags: &[String]) -> String {
    use std::fmt::Write as _;
    let joined = |items: &[String]| {
        items
            .iter()
            .map(|t| shown(t, TAG_MAX_CHARS))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut text = format!(
        "Create a {} item\n\nVault: {}\nTitle: \u{201C}{}\u{201D}\nCategory: {}\n\nFields (values are never shown):\n",
        provider_name(request.provider),
        shown(&vault.name, TITLE_MAX_CHARS),
        shown(&request.title, TITLE_MAX_CHARS),
        category_name(request.category),
    );
    for field in &request.fields {
        let from = if field.value.is_some() {
            "captured by the session"
        } else {
            "you paste it next"
        };
        let _ = writeln!(
            text,
            "  \u{2022} {} ({}, {from})",
            shown(&field.label, LABEL_MAX_CHARS),
            field.kind.as_str()
        );
    }
    let _ = write!(
        text,
        "\nTags: {}\n\nRequested by {}",
        joined(tags),
        shown(&request.session, SESSION_MAX_CHARS)
    );
    if request.tickets.is_empty() {
        text.push_str(", which holds no ticket");
    } else {
        let _ = write!(text, " for {}", joined(&request.tickets));
    }
    text
}

/// Whether two titles name the same item: equal once trimmed, ignoring case.
fn same_title(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

impl NodeVault {
    /// 1Password's failure of a create step: the window closes when 1Password signed it out.
    async fn create_failed(&self, epoch: u64, failed: OpFailed, what: &str) -> VaultAnswer {
        if failed.signed_out {
            return self.window_gone(Provider::OnePassword, epoch).await;
        }
        refused(
            VaultRefusal::Unavailable,
            format!("{what} on {} failed: {}", self.node, failed.why),
        )
    }

    /// The vault `name` names (its name, else its id, ignoring case): refused `bad_ref` for none or several, and
    /// whether another vault shares its name.
    fn pick_vault(&self, vaults: &[VaultName], name: &str) -> Result<(VaultName, bool), Refusal> {
        let by_name: Vec<&VaultName> = vaults
            .iter()
            .filter(|v| same_title(&v.name, name))
            .collect();
        let chosen = match by_name.as_slice() {
            [one] => (*one).clone(),
            [] => vaults
                .iter()
                .find(|v| same_title(&v.id, name))
                .cloned()
                .ok_or_else(|| {
                    refusal(
                        VaultRefusal::BadRef,
                        format!("1password on {} has no vault named {name:?}", self.node),
                    )
                })?,
            many => {
                return Err(refusal(
                    VaultRefusal::BadRef,
                    format!(
                        "{} vaults are named {name:?}: name one by its id ({})",
                        many.len(),
                        many.iter()
                            .map(|v| v.id.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ));
            }
        };
        let shared = vaults
            .iter()
            .filter(|v| same_title(&v.name, &chosen.name))
            .count()
            > 1;
        Ok((chosen, shared))
    }

    /// Refused `exists` when the vault holds an item titled `title`; `Ok(Err)` a failed `op` call.
    async fn check_new(
        &self,
        account: &str,
        token: &Secret,
        vault: &VaultName,
        title: &str,
    ) -> Result<Result<(), Refusal>, OpFailed> {
        let titles = onepassword::titles_in(&self.clis, account, token, &vault.id).await?;
        Ok(if titles.iter().any(|t| same_title(t, title)) {
            Err(refusal(
                VaultRefusal::Exists,
                format!(
                    "the vault {} already holds an item titled {:?}: nothing was written (a create never overwrites nor duplicates an item)",
                    vault.name,
                    title.trim()
                ),
            ))
        } else {
            Ok(())
        })
    }

    /// Every field with its value: the frame's, or pasted by the user in the helper's window, [`PASTE_FIELDS_MAX`] at a
    /// time.
    async fn fill(
        &self,
        request: &Request,
        vault: &VaultName,
    ) -> Result<Vec<FilledField>, Refusal> {
        let to_paste: Vec<PasteField> = request
            .fields
            .iter()
            .filter(|f| f.value.is_none())
            .map(|f| PasteField {
                label: f.label.trim().to_owned(),
                hidden: f.kind == FieldKind::Concealed,
            })
            .collect();
        let title = format!(
            "Paste the values for \u{201C}{}\u{201D}",
            shown(&request.title, TITLE_MAX_CHARS)
        );
        let message = format!(
            "They go straight to {} (vault {}); Overlord's agents never see them.",
            provider_name(request.provider),
            shown(&vault.name, TITLE_MAX_CHARS)
        );
        let mut pasted: Vec<Secret> = Vec::with_capacity(to_paste.len());
        for chunk in to_paste.chunks(PASTE_FIELDS_MAX) {
            match self
                .platform
                .paste(&title, &message, chunk, APPROVE_WITHIN)
                .await
            {
                Pasted::Given(values) if values.len() == chunk.len() => pasted.extend(values),
                Pasted::Given(_) | Pasted::Cancelled => {
                    return Err(refusal(
                        VaultRefusal::Cancelled,
                        "the user cancelled the paste window: nothing was written",
                    ));
                }
                Pasted::TimedOut => {
                    return Err(refusal(
                        VaultRefusal::TimedOut,
                        format!("nothing pasted within {APPROVE_WITHIN_S} s: nothing was written"),
                    ));
                }
            }
        }
        let mut pasted = pasted.into_iter();
        request
            .fields
            .iter()
            .map(|f| {
                let value = match &f.value {
                    Some(value) => Secret::new(value.clone()),
                    None => pasted.next().ok_or_else(|| {
                        refusal(VaultRefusal::Cancelled, "a pasted value is missing")
                    })?,
                };
                Ok(FilledField {
                    label: f.label.trim().to_owned(),
                    kind: f.kind,
                    value,
                })
            })
            .collect()
    }

    pub(super) async fn create(&self, request: Request) -> VaultAnswer {
        if self.authenticate != Authenticate::Biometric {
            return refused(
                VaultRefusal::Unavailable,
                format!(
                    "{} creates no item: only a Mac's vault node draws the Touch ID approval a create needs",
                    self.node
                ),
            );
        }
        if request.provider != Provider::OnePassword {
            return refused(
                VaultRefusal::Unavailable,
                "creating a Bitwarden item is not wired yet: only 1password items are created",
            );
        }
        if let Some(problem) = create_problem(&request) {
            return refused(VaultRefusal::Invalid, problem);
        }
        if !self.state().probed.create {
            return refused(
                VaultRefusal::Unavailable,
                format!(
                    "the Mac's helper of {} draws no create approval: run `overlord-mac-node upgrade` on the Mac",
                    self.node
                ),
            );
        }
        let (epoch, session) = match self.window_session(request.provider).await {
            Ok(open) => open,
            Err(refusal) => return refusal.into(),
        };
        let VaultSession::Op { account, token } = session.as_ref() else {
            return refused(VaultRefusal::Unavailable, "not a 1password window");
        };
        let blacklist = match self.blacklist() {
            Ok(listed) => listed,
            Err(refusal) => return refusal.into(),
        };
        let vaults = match onepassword::vaults(&self.clis, account, token).await {
            Ok(vaults) => vaults,
            Err(failed) => {
                return self
                    .create_failed(epoch, failed, "listing the vaults")
                    .await;
            }
        };
        let (vault, vault_shared) = match self.pick_vault(&vaults, &request.vault) {
            Ok(picked) => picked,
            Err(refusal) => return refusal.into(),
        };
        if blacklist.blocks_op_vault(&vault.id) {
            return refused(
                VaultRefusal::Blacklisted,
                format!(
                    "the vault {} is on the blacklist of {}: no item is created in it",
                    vault.name, self.node
                ),
            );
        }
        match self.check_new(account, token, &vault, &request.title).await {
            Ok(Ok(())) => {}
            Ok(Err(exists)) => return exists.into(),
            Err(failed) => return self.create_failed(epoch, failed, "listing the items").await,
        }
        let tags = tags_of(&request);
        let text = approval_text(&request, &vault, &tags);
        match self.platform.approve_create(&text, APPROVE_WITHIN).await {
            Approval::Approved => {}
            Approval::Denied => {
                return refused(
                    VaultRefusal::Denied,
                    format!(
                        "the user denied the item on {}: nothing was written",
                        self.node
                    ),
                );
            }
            Approval::Cancelled => {
                return refused(
                    VaultRefusal::Cancelled,
                    format!(
                        "the user cancelled Touch ID on {}: nothing was written",
                        self.node
                    ),
                );
            }
            Approval::TimedOut => {
                return refused(
                    VaultRefusal::TimedOut,
                    format!(
                        "no approval on {} within {APPROVE_WITHIN_S} s: nothing was written",
                        self.node
                    ),
                );
            }
            Approval::Unavailable => {
                return refused(
                    VaultRefusal::Unavailable,
                    format!(
                        "Touch ID cannot run on {} now (the lid closed, no finger enrolled): nothing was written",
                        self.node
                    ),
                );
            }
        }
        let filled = match self.fill(&request, &vault).await {
            Ok(filled) => filled,
            Err(refusal) => return refusal.into(),
        };
        match self.check_new(account, token, &vault, &request.title).await {
            Ok(Ok(())) => {}
            Ok(Err(exists)) => return exists.into(),
            Err(failed) => return self.create_failed(epoch, failed, "listing the items").await,
        }
        let labels: Vec<String> = filled.iter().map(|f| f.label.clone()).collect();
        let template = onepassword::item_template(request.title.trim(), request.category, &filled);
        drop(filled);
        let created = onepassword::create(
            &self.clis,
            account,
            token,
            &onepassword::NewItem {
                vault: &vault,
                vault_shared,
                tags: &tags,
                template: &template,
                labels: &labels,
            },
        )
        .await;
        drop(template);
        match created {
            Ok(item) => {
                tracing::info!(
                    "node vault: {} created {:?} ({}) in {} with fields {labels:?}",
                    request.session,
                    item.item,
                    item.id,
                    vault.name
                );
                VaultAnswer::Created { item }
            }
            Err(failed) => self.create_failed(epoch, failed, "`op item create`").await,
        }
    }
}

#[cfg(test)]
mod tests;
