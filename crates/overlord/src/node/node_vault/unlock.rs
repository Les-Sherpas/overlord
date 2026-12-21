//! A vault node's windows (design art-kteplztg §3, §5): `unlock`, `lock`, `find` and `read`, and the window an SSH login
//! opens ([`NodeVault::open_from_ssh`]). One window per provider, workspace-wide, held in [`super::window::Windows`].
//!
//! - `unlock` (a biometric vault node only): the Mac's helper decrypts the sealed master password with Touch ID; when
//!   Touch ID cannot run (unavailable, failed) or the enrolled fingers changed (rekey), the helper's password sheet asks
//!   for it instead. A cancel or a timeout of Touch ID is the user's answer: no sheet follows. The node signs in, drops
//!   the password, and keeps the vault session for the window. A sealed password that no longer signs in is asked
//!   once on the sheet; a password typed after a rekey or a stale seal is sealed again ([`VaultPlatform::reseal`]),
//!   only once it signed in, so a typo is never sealed.
//! - The window closes at its `until_ts` (on the wall clock), on `lock`, on a failed keepalive and when the node stops;
//!   each but `lock` sends `window_closed` unprompted.
//! - `find` and `read` go through the open window. The blacklist ([`super::blacklist`]) is matched by ids the node
//!   resolves itself before any read: a ref whose ids cannot be resolved is refused, and a blacklist that does not
//!   parse refuses every `find` and `read`.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use overlord_node_proto::vault::{
    Authenticate, ClosedWhy, Provider, RESOLVE_REFS_MAX, UNLOCK_WITHIN_S, VaultAnswer,
    VaultRefusal, Via, WINDOW_MAX_S, WINDOW_MIN_S, WindowInfo,
};

use super::blacklist::{Blacklist, ItemIds, Loaded};
use super::matching::ref_item;
use super::platform::UnlockAnswer;
use super::secret::Secret;
use super::window::{Begin, Opened, SshRefused};
use super::{
    Account, KEEPALIVE_EVERY, NodeVault, REASON_MAX_CHARS, REASON_SHOWN_CHARS, Refusal,
    SESSION_MAX_CHARS, VaultSession, bitwarden, cut_at_word, duration_text, onepassword,
    provider_name, refusal, refused, shown,
};

/// How long the user has for Touch ID, then again for the password sheet.
#[allow(
    clippy::as_conversions,
    reason = "a u32 widens to u64 losslessly; `u64::from` is not const"
)]
pub const UNLOCK_WITHIN: Duration = Duration::from_secs(UNLOCK_WITHIN_S as u64);

/// What the Mac shows for an unlock, two lines the node writes: what (`unlock 1Password for 1 hour`), then who and why
/// (the session, then the central's reason quoted, cut to [`REASON_SHOWN_CHARS`]).
pub fn unlock_text(session: &str, provider: Provider, duration_s: u32, reason: &str) -> String {
    format!(
        "unlock {} for {}\nRequested by {}: \u{201C}{}\u{201D}",
        provider_name(provider),
        duration_text(duration_s),
        shown(session, SESSION_MAX_CHARS),
        cut_at_word(&shown(reason, REASON_MAX_CHARS), REASON_SHOWN_CHARS)
    )
}

/// The problem with an unlock before anything runs, if any.
fn unlock_problem(duration_s: u32, reason: &str, session: &str) -> Option<String> {
    if !(WINDOW_MIN_S..=WINDOW_MAX_S).contains(&duration_s) {
        return Some(format!(
            "duration {duration_s} s; a window is {WINDOW_MIN_S} to {WINDOW_MAX_S} s (30 minutes to 6 hours)"
        ));
    }
    let session_chars = session.trim().chars().count();
    if session_chars == 0 || session_chars > SESSION_MAX_CHARS || session.contains(char::is_control)
    {
        return Some(format!(
            "the session name is {session_chars} characters or holds a control character; it is 1 to {SESSION_MAX_CHARS} plain characters"
        ));
    }
    let chars = reason.trim().chars().count();
    if chars == 0 || chars > REASON_MAX_CHARS {
        return Some(format!(
            "the reason is {chars} characters; it is 1 to {REASON_MAX_CHARS}"
        ));
    }
    None
}

/// Why an SSH login did not open a window: a code and words for the login's client, never the password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshError {
    pub code: &'static str,
    pub message: String,
}

fn ssh_error(code: &'static str, message: impl Into<String>) -> SshError {
    SshError {
        code,
        message: message.into(),
    }
}

impl NodeVault {
    fn no_window(&self, provider: Provider) -> Refusal {
        refusal(
            VaultRefusal::NoWindow,
            format!(
                "no {} window is open on {}: call unlock_vault",
                provider.as_str(),
                self.node
            ),
        )
    }

    /// The blacklist, or the refusal every read gets while it does not parse.
    pub(super) fn blacklist(&self) -> Result<&Blacklist, Refusal> {
        match &self.blacklist {
            Loaded::Listed(listed) => Ok(listed),
            Loaded::Broken(why) => Err(refusal(
                VaultRefusal::Blacklisted,
                format!(
                    "the blacklist of {} does not parse ({why}): every read is refused until it is fixed and the vault node restarts",
                    self.node
                ),
            )),
        }
    }

    pub(super) async fn unlock(
        self: &Arc<Self>,
        provider: Provider,
        duration_s: u32,
        reason: &str,
        session: &str,
    ) -> VaultAnswer {
        if self.authenticate == Authenticate::Ssh {
            return refused(
                VaultRefusal::Unavailable,
                format!(
                    "{} opens a window only from an SSH login on its machine",
                    self.node
                ),
            );
        }
        if let Some(problem) = unlock_problem(duration_s, reason, session) {
            return refused(VaultRefusal::Invalid, problem);
        }
        self.close_window_if_past(provider).await;
        let Some(account) = self.state().probed.window_account(provider) else {
            return refused(
                VaultRefusal::Unavailable,
                format!(
                    "{} cannot unlock {} now: its CLI, its account or the Mac's helper is missing",
                    self.node,
                    provider.as_str()
                ),
            );
        };
        let begin = self.state().windows.begin(provider);
        match begin {
            Begin::Open(window) => VaultAnswer::Unlocked {
                window,
                reused: true,
            },
            Begin::Join(outcome) => outcome.await.unwrap_or_else(|_| {
                refused(
                    VaultRefusal::Cancelled,
                    "the unlock this call waited on was dropped",
                )
            }),
            Begin::Lead(epoch) => {
                let text = unlock_text(session, provider, duration_s, reason);
                match self.sign_in_window(provider, &account, &text).await {
                    Ok((vault_session, via)) => {
                        let now = self.clock.now();
                        let window = WindowInfo {
                            provider,
                            via,
                            opened_by: Some(session.to_owned()),
                            reason: Some(reason.trim().to_owned()),
                            opened_ts: now,
                            until_ts: now + f64::from(duration_s),
                        };
                        self.install_window(epoch, window, vault_session).await
                    }
                    Err(refusal) => {
                        let joiners = self.state().windows.failed(provider, epoch);
                        for joiner in joiners {
                            let _ = joiner.send(refusal.clone().into());
                        }
                        refusal.into()
                    }
                }
            }
        }
    }

    /// The window `epoch` signed in: open it with its timer, answer the joiners. A `lock` that closed the slot
    /// meanwhile wins: the session signs out and the unlock is refused `cancelled`.
    async fn install_window(
        self: &Arc<Self>,
        epoch: u64,
        window: WindowInfo,
        vault_session: Arc<VaultSession>,
    ) -> VaultAnswer {
        let provider = window.provider;
        let until_ts = window.until_ts;
        let installed = self.state().windows.opened(Opened {
            info: window.clone(),
            session: vault_session,
            epoch,
            watch: None,
        });
        match installed {
            Ok(joiners) => {
                let watch = tokio::spawn(Arc::clone(self).watch_window(provider, epoch, until_ts));
                match self.state().windows.open_mut(provider) {
                    Some(open) if open.epoch == epoch => open.watch = Some(watch.abort_handle()),
                    _ => watch.abort(),
                }
                for joiner in joiners {
                    let _ = joiner.send(VaultAnswer::Unlocked {
                        window: window.clone(),
                        reused: true,
                    });
                }
                VaultAnswer::Unlocked {
                    window,
                    reused: false,
                }
            }
            Err(late) => {
                self.sign_out(provider.as_str(), late.session).await;
                refused(
                    VaultRefusal::Cancelled,
                    "the window was locked while it unlocked",
                )
            }
        }
    }

    /// The helper's password sheet; `after_rekey` names the refusal when no sheet can be drawn.
    async fn sheet(
        &self,
        provider: Provider,
        text: &str,
        after_rekey: bool,
    ) -> Result<Secret, Refusal> {
        match self
            .platform
            .unlock(provider, text, UNLOCK_WITHIN, true)
            .await
        {
            UnlockAnswer::Password(password) if !password.is_empty() => Ok(password),
            UnlockAnswer::Password(_) | UnlockAnswer::Cancelled => Err(refusal(
                VaultRefusal::Cancelled,
                "the user cancelled the password sheet",
            )),
            UnlockAnswer::TimedOut => Err(refusal(
                VaultRefusal::TimedOut,
                format!("no password typed within {UNLOCK_WITHIN_S} s"),
            )),
            UnlockAnswer::Unavailable | UnlockAnswer::Rekey | UnlockAnswer::Failed(_)
                if after_rekey =>
            {
                Err(refusal(
                    VaultRefusal::Rekey,
                    format!(
                        "the enrolled fingers on {} changed and no password sheet could be drawn: run the Mac's vault setup again",
                        self.node
                    ),
                ))
            }
            UnlockAnswer::Unavailable | UnlockAnswer::Rekey | UnlockAnswer::Failed(_) => {
                Err(refusal(
                    VaultRefusal::Unavailable,
                    format!(
                        "neither Touch ID nor the password sheet can be drawn on {}",
                        self.node
                    ),
                ))
            }
        }
    }

    /// Touch ID, else the sheet; then the sign-in. The vault session and how the window opened.
    async fn sign_in_window(
        &self,
        provider: Provider,
        account: &Account,
        text: &str,
    ) -> Result<(Arc<VaultSession>, Via), Refusal> {
        let (password, via, reseal) = match self
            .platform
            .unlock(provider, text, UNLOCK_WITHIN, false)
            .await
        {
            UnlockAnswer::Password(password) if !password.is_empty() => {
                (password, Via::Biometric, None)
            }
            UnlockAnswer::Password(_) | UnlockAnswer::Cancelled => {
                return Err(refusal(
                    VaultRefusal::Cancelled,
                    "the user cancelled Touch ID",
                ));
            }
            UnlockAnswer::TimedOut => {
                return Err(refusal(
                    VaultRefusal::TimedOut,
                    format!("no Touch ID within {UNLOCK_WITHIN_S} s"),
                ));
            }
            UnlockAnswer::Rekey => {
                tracing::info!(
                    "node vault: the {} seal needs a new identity: asking on the sheet",
                    provider.as_str()
                );
                (
                    self.sheet(provider, text, true).await?,
                    Via::Password,
                    Some(true),
                )
            }
            UnlockAnswer::Unavailable => (
                self.sheet(provider, text, false).await?,
                Via::Password,
                None,
            ),
            UnlockAnswer::Failed(why) => {
                tracing::warn!(
                    "node vault: Touch ID unlock of {} failed: {why}",
                    provider.as_str()
                );
                (
                    self.sheet(provider, text, false).await?,
                    Via::Password,
                    None,
                )
            }
        };
        let (signed_in, sealed, via, keygen) = match self.sign_in(account, &password).await {
            Ok(signed_in) => (signed_in, password, via, reseal),
            Err(Refusal {
                code: VaultRefusal::SignInFailed,
                detail,
            }) if via == Via::Biometric => {
                tracing::info!(
                    "node vault: the sealed {} password did not sign in ({detail}): asking on the sheet",
                    provider.as_str()
                );
                drop(password);
                let typed = self.sheet(provider, text, false).await?;
                (
                    self.sign_in(account, &typed).await?,
                    typed,
                    Via::Password,
                    Some(false),
                )
            }
            Err(refusal) => return Err(refusal),
        };
        if let Some(keygen) = keygen
            && let Err(why) = self.platform.reseal(provider, &sealed, keygen).await
        {
            tracing::warn!(
                "node vault: the {} password signed in and was not sealed again: {why}",
                provider.as_str()
            );
        }
        Ok((Arc::new(signed_in), via))
    }

    /// An SSH login on this vault node typed `password` for a window of `provider` lasting `duration_s`: the node signs
    /// in, opens the window (`via: ssh`) and tells the central unprompted. The window's `until_ts`, or why not.
    pub async fn open_from_ssh(
        self: &Arc<Self>,
        provider: Provider,
        duration_s: u32,
        password: Secret,
    ) -> Result<f64, SshError> {
        if self.authenticate != Authenticate::Ssh {
            return Err(ssh_error(
                "provider_unavailable",
                format!("{} opens no window from an SSH login", self.node),
            ));
        }
        if !(WINDOW_MIN_S..=WINDOW_MAX_S).contains(&duration_s) {
            return Err(ssh_error(
                "duration",
                format!(
                    "a window lasts {WINDOW_MIN_S} to {WINDOW_MAX_S} s (30 minutes to 6 hours)"
                ),
            ));
        }
        if password.is_empty() {
            return Err(ssh_error("bad_request", "an empty password"));
        }
        self.close_window_if_past(provider).await;
        let Some(account) = self.state().probed.window_account(provider) else {
            return Err(ssh_error(
                "provider_unavailable",
                format!(
                    "{} cannot sign in to {}: its CLI or account is missing",
                    self.node,
                    provider.as_str()
                ),
            ));
        };
        let begin = self.state().windows.begin_ssh(provider);
        let epoch = match begin {
            Ok(epoch) => epoch,
            Err(SshRefused::Busy) => {
                return Err(ssh_error(
                    "busy",
                    format!("a {} unlock is under way", provider.as_str()),
                ));
            }
            Err(SshRefused::AlreadyOpen(until)) => {
                return Err(ssh_error(
                    "already_open",
                    format!(
                        "the {} window is open already, until {until:.0} (epoch seconds)",
                        provider.as_str()
                    ),
                ));
            }
        };
        let signed_in = match self.sign_in(&account, &password).await {
            Ok(signed_in) => signed_in,
            Err(refusal) => {
                let joiners = self.state().windows.failed(provider, epoch);
                drop(joiners);
                let code = if refusal.code == VaultRefusal::SignInFailed {
                    "sign_in_failed"
                } else {
                    "provider_unavailable"
                };
                return Err(ssh_error(code, refusal.detail));
            }
        };
        drop(password);
        let now = self.clock.now();
        let window = WindowInfo {
            provider,
            via: Via::Ssh,
            opened_by: None,
            reason: None,
            opened_ts: now,
            until_ts: now + f64::from(duration_s),
        };
        match self
            .install_window(epoch, window, Arc::new(signed_in))
            .await
        {
            VaultAnswer::Unlocked { window, .. } => {
                let until = window.until_ts;
                self.send(
                    None,
                    VaultAnswer::Unlocked {
                        window,
                        reused: false,
                    },
                );
                Ok(until)
            }
            _ => Err(ssh_error("busy", "the window was locked while it opened")),
        }
    }

    pub(super) async fn lock(&self, provider: Provider, session: &str) -> VaultAnswer {
        let closed = self.state().windows.close(provider);
        for joiner in closed.joiners {
            let _ = joiner.send(refused(
                VaultRefusal::Cancelled,
                "the window was locked while it unlocked",
            ));
        }
        if let Some(mut opened) = closed.opened {
            if let Some(watch) = opened.watch.take() {
                watch.abort();
            }
            tracing::info!(
                "node vault: the {} window is locked by {}",
                provider.as_str(),
                shown(session, SESSION_MAX_CHARS)
            );
            self.sign_out(provider.as_str(), opened.session).await;
        }
        VaultAnswer::Locked { provider }
    }

    /// Close the window `epoch` opened, unasked: signed out, `window_closed` sent with `why`.
    async fn close_window_by_itself(&self, provider: Provider, epoch: u64, why: ClosedWhy) {
        let Some(opened) = self.state().windows.close_epoch(provider, epoch) else {
            return;
        };
        self.sign_out(provider.as_str(), opened.session).await;
        self.send(None, VaultAnswer::WindowClosed { provider, why });
    }

    /// `provider`'s window is past its `until_ts` on the wall clock: it closes `expired` now.
    async fn close_window_if_past(&self, provider: Provider) {
        let past = self
            .state()
            .windows
            .open(provider)
            .filter(|open| self.clock.now() >= open.info.until_ts)
            .map(|open| open.epoch);
        if let Some(epoch) = past {
            self.close_window_by_itself(provider, epoch, ClosedWhy::Expired)
                .await;
        }
    }

    /// The window's timer: it closes `expired` at `until_ts`, and a 1Password one runs its keepalive every
    /// [`KEEPALIVE_EVERY`] until then. Each wake reads the wall clock again: the timer runs on the monotonic clock,
    /// which a Mac's sleep stops.
    async fn watch_window(self: Arc<Self>, provider: Provider, epoch: u64, until_ts: f64) {
        loop {
            let left = Duration::try_from_secs_f64(until_ts - self.clock.now()).unwrap_or_default();
            if left.is_zero() {
                self.close_window_by_itself(provider, epoch, ClosedWhy::Expired)
                    .await;
                return;
            }
            let keeps_alive = provider == Provider::OnePassword && left > KEEPALIVE_EVERY;
            self.clock
                .sleep(if keeps_alive { KEEPALIVE_EVERY } else { left })
                .await;
            if !keeps_alive {
                continue;
            }
            let session = match self.state().windows.open(provider) {
                Some(open) if open.epoch == epoch => Arc::clone(&open.session),
                _ => return,
            };
            if self.clock.now() >= until_ts {
                continue;
            }
            if let Err(failed) = self.keepalive(&session).await {
                tracing::warn!(
                    "node vault: the {} window's session stopped working: {failed}",
                    provider.as_str()
                );
                self.close_window_by_itself(provider, epoch, ClosedWhy::Failed)
                    .await;
                return;
            }
        }
    }

    /// The node daemon stops: every window closes and signs out, `window_closed` (`stopped`) sent; an unlock under way
    /// is refused.
    pub async fn close_all(&self) {
        let closed = self.state().windows.take_all();
        for one in closed {
            for joiner in one.joiners {
                let _ = joiner.send(refused(VaultRefusal::Cancelled, "the vault node stopped"));
            }
            if let Some(mut opened) = one.opened {
                if let Some(watch) = opened.watch.take() {
                    watch.abort();
                }
                let provider = opened.info.provider;
                self.sign_out(provider.as_str(), opened.session).await;
                self.send(
                    None,
                    VaultAnswer::WindowClosed {
                        provider,
                        why: ClosedWhy::Stopped,
                    },
                );
            }
        }
    }

    /// The open window's session of `provider`, once past-deadline windows closed.
    pub(super) async fn window_session(
        &self,
        provider: Provider,
    ) -> Result<(u64, Arc<VaultSession>), Refusal> {
        self.close_window_if_past(provider).await;
        self.state()
            .windows
            .open(provider)
            .map(|open| (open.epoch, Arc::clone(&open.session)))
            .ok_or_else(|| self.no_window(provider))
    }

    /// 1Password said the window's session is gone: the window closes `failed` and the call is refused `no_window`.
    pub(super) async fn window_gone(&self, provider: Provider, epoch: u64) -> VaultAnswer {
        self.close_window_by_itself(provider, epoch, ClosedWhy::Failed)
            .await;
        refused(
            VaultRefusal::NoWindow,
            format!(
                "the {} window on {} closed: 1Password signed its session out",
                provider.as_str(),
                self.node
            ),
        )
    }

    pub(super) async fn find(&self, provider: Provider, query: &str) -> VaultAnswer {
        let (epoch, session) = match self.window_session(provider).await {
            Ok(open) => open,
            Err(refusal) => return refusal.into(),
        };
        let blacklist = match self.blacklist() {
            Ok(listed) => listed,
            Err(refusal) => return refusal.into(),
        };
        if query.trim().is_empty() {
            return refused(
                VaultRefusal::Invalid,
                "an empty query: give words of the item's title",
            );
        }
        let found = match session.as_ref() {
            VaultSession::Op { account, token } => {
                match onepassword::search(&self.clis, account, token, query, blacklist).await {
                    Err(failed) if failed.signed_out => {
                        return self.window_gone(provider, epoch).await;
                    }
                    found => found.map_err(|failed| failed.why),
                }
            }
            VaultSession::Bw { token } => {
                bitwarden::search(&self.clis, token, query, blacklist).await
            }
        };
        match found {
            Ok(items) => VaultAnswer::Found { items },
            Err(why) => refused(
                VaultRefusal::Unavailable,
                format!("the search on {} failed: {why}", self.node),
            ),
        }
    }

    /// The ids of the item `reference` names, every one when a title names several. Err: the refusal that fails the
    /// read closed (no item, or ids that cannot be resolved), or `Ok(None)` when 1Password signed the session out.
    async fn ref_ids(
        &self,
        session: &VaultSession,
        reference: &str,
    ) -> Result<Option<Vec<ItemIds>>, Refusal> {
        let unresolved = |why: &str| {
            refusal(
                VaultRefusal::Blacklisted,
                format!(
                    "{reference}: its item's ids could not be resolved ({why}); the blacklist matches ids, so the read is refused"
                ),
            )
        };
        let Some((vault, item)) = ref_item(reference) else {
            return Err(refusal(
                VaultRefusal::BadRef,
                format!("{reference}: not a ref"),
            ));
        };
        let ids = match session {
            VaultSession::Op { account, token } => {
                let Some(vault) = vault else {
                    return Err(unresolved("no vault segment"));
                };
                match onepassword::item_ids(&self.clis, account, token, vault, item).await {
                    Ok(ids) => ids,
                    Err(failed) if failed.signed_out => return Ok(None),
                    Err(failed) => return Err(unresolved(&failed.why)),
                }
            }
            VaultSession::Bw { token } => vec![
                bitwarden::item_ids(&self.clis, token, item)
                    .await
                    .map_err(|why| unresolved(&why))?,
            ],
        };
        if ids.is_empty() {
            return Err(refusal(
                VaultRefusal::BadRef,
                format!("{reference}: names no item the vault holds"),
            ));
        }
        Ok(Some(ids))
    }

    /// The values of `refs` through their provider's open window; refused when any is empty (a field the item has,
    /// holding nothing).
    pub(super) async fn read(&self, refs: &[String]) -> VaultAnswer {
        if refs.is_empty() || refs.len() > RESOLVE_REFS_MAX {
            return refused(
                VaultRefusal::Invalid,
                format!("{} refs; a read names 1 to {RESOLVE_REFS_MAX}", refs.len()),
            );
        }
        let Some(provider) = refs.first().and_then(|r| Provider::of_ref(r)) else {
            return refused(
                VaultRefusal::BadRef,
                "the first ref is neither op://<vault>/<item>/<field> nor bw://<item id>/<field>",
            );
        };
        if let Some(other) = refs.iter().find(|r| {
            Provider::of_ref(r) != Some(provider)
                || ref_item(r).is_none()
                || (provider == Provider::OnePassword && !onepassword::well_formed(r))
        }) {
            return refused(
                VaultRefusal::BadRef,
                format!(
                    "{other}: not a {} ref like the first: one read names refs of one provider",
                    provider.as_str()
                ),
            );
        }
        let (epoch, session) = match self.window_session(provider).await {
            Ok(open) => open,
            Err(refusal) => return refusal.into(),
        };
        let blacklist = match self.blacklist() {
            Ok(listed) => listed,
            Err(refusal) => return refusal.into(),
        };
        let mut checked: BTreeSet<(Option<String>, String)> = BTreeSet::new();
        for reference in refs {
            let Some((vault, item)) = ref_item(reference) else {
                continue;
            };
            if !checked.insert((vault.map(str::to_lowercase), item.to_lowercase())) {
                continue;
            }
            match self.ref_ids(&session, reference).await {
                Ok(None) => return self.window_gone(provider, epoch).await,
                Ok(Some(ids)) if ids.iter().any(|ids| blacklist.blocks(ids)) => {
                    return refused(
                        VaultRefusal::Blacklisted,
                        format!("{reference}: its item is on the blacklist of {}", self.node),
                    );
                }
                Ok(Some(_)) => {}
                Err(refusal) => return refusal.into(),
            }
        }
        let values = match session.as_ref() {
            VaultSession::Op { account, token } => {
                match onepassword::resolve(&self.clis, account, token, refs).await {
                    Err(failed) if failed.signed_out => {
                        return self.window_gone(provider, epoch).await;
                    }
                    values => values.map_err(|failed| failed.why),
                }
            }
            VaultSession::Bw { token } => bitwarden::resolve(&self.clis, token, refs).await,
        };
        match values {
            Ok(values) => match values
                .iter()
                .find(|v| v.value.is_empty() && v.value_base64.is_none())
            {
                // An empty field is never a credential: filled as it is, the caller's command would run with an empty
                // variable and fail without saying why.
                Some(empty) => refused(
                    VaultRefusal::BadRef,
                    format!(
                        "{}: the {} field is empty: search_credential lists the item's fields and their refs",
                        empty.reference,
                        provider.as_str()
                    ),
                ),
                None => VaultAnswer::Resolved { values },
            },
            Err(why) => refused(VaultRefusal::BadRef, why),
        }
    }
}

#[cfg(test)]
mod tests;
