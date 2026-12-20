//! Vault grants held by a node (docs/specs/2026-12-06-privileged-access.md, section 3): the central's `vault` calls
//! run here, in the node daemon, each in its own task, each answered by one `vault_result` on the uplink.
//!
//! - `grant`: a call without a session or items is refused `invalid`. A grant of the provider open already for the
//!   same session, covering every item asked and with refs left, is answered as it is (`reused`) once the vault
//!   session's keepalive passes ([`NodeVault::live_shared_session`]). Else the user
//!   approves through the platform ([`VaultPlatform::approve`], Touch ID on a Mac) a text the node writes
//!   ([`approval_text`]), which reads the stored master password; with none stored, a native prompt asks for it
//!   ([`VaultPlatform::ask`]). The node signs in itself ([`onepassword`], [`bitwarden`]) and keeps the vault session
//!   token in this process; a password typed in that signs in is stored, a stored one that fails is asked once and
//!   retried once. The open grants of one provider share its vault session, which signs out when the last of them
//!   closes. A vault session that stopped working closes every grant on it (`failed`): the next grant signs in again,
//!   under its own approval; the node never signs in without one. One approval at a time: a second grant meanwhile is
//!   `busy`.
//! - `search`, `resolve` and `revoke` answer only the session the grant belongs to: another session's grant is
//!   `no_grant`, as one not open. `search`: refs only, never a value, of the items the grant covers. `resolve`: each
//!   ref's value, the only answer that carries one, for refs of covered items only (`out_of_scope`), at most
//!   [`GRANT_REFS_MAX`] over the grant's life: past it the grant closes `exhausted`.
//! - `revoke`, and by itself at its `until_ts` (on the wall clock: a Mac's sleep stops the monotonic clock its timer
//!   runs on), on a failed keepalive ([`onepassword::keepalive`] every [`KEEPALIVE_EVERY`]), when 1Password answers a
//!   `search` or `resolve` that its session is gone (that call is refused `no_grant`, "expired on the node"), or at
//!   [`NodeVault::close_all`]: the grant closes and `closed` goes to the central.
//!
//! What the node can grant is probed at start and every [`PROBE_EVERY`] ([`NodeVault::run_probes`]): the CLI on the
//! daemon's `PATH`, its account, and the platform's approval; the node's `load` carries it ([`NodeVault::facts`]).
//! The master password and the vault session token never leave this process but for the `op`/`bw` children's stdin or
//! environment; timers run on the [`Clock`].

pub mod bitwarden;
pub mod blacklist;
pub mod cli;
mod matching;
pub mod onepassword;
pub mod platform;
pub mod secret;
mod unlock;
pub mod unlock_socket;
mod window;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use overlord_core::{Clock, Env};
use overlord_node_proto::Body;
use overlord_node_proto::vault::{
    APPROVAL_WITHIN_S, Authenticate, CAPABILITY_UNLOCK, ClosedWhy, GRANT_ITEM_MAX_CHARS,
    GRANT_MAX_S, GRANT_MIN_S, GRANT_REFS_MAX, GrantInfo, Provider, RESOLVE_REFS_MAX, VaultAnswer,
    VaultBody, VaultCall, VaultRefusal, VaultResultBody, WindowInfo, grant_items, items_cover,
    items_problem,
};

use self::bitwarden::BwAccount;
use self::blacklist::{Blacklist, Loaded};
use self::cli::{Clis, Tool};
use self::matching::{Scope, Seen, Within, ref_item};
use self::onepassword::OpFailed;
use self::platform::{Approval, AskKind, Asked, VaultPlatform};
use self::secret::Secret;
use super::session::Outgoing;

/// How often the node probes what it can grant.
pub const PROBE_EVERY: Duration = Duration::from_mins(5);
/// How often an open 1Password grant runs its keepalive ([`onepassword::keepalive`]): 1Password drops a session after
/// 30 idle minutes.
pub const KEEPALIVE_EVERY: Duration = Duration::from_mins(10);
/// The longest reason a grant takes, in characters.
pub const REASON_MAX_CHARS: usize = 200;
/// The most of the reason the approval shows, in characters, `…` included: the grant keeps it whole.
pub const REASON_SHOWN_CHARS: usize = 60;
/// The longest session name a grant takes, in characters.
pub const SESSION_MAX_CHARS: usize = 100;
/// How long the user has to approve, and to answer a prompt.
#[allow(
    clippy::as_conversions,
    reason = "a u32 widens to u64 losslessly; `u64::from` is not const"
)]
pub const APPROVAL_WITHIN: Duration = Duration::from_secs(APPROVAL_WITHIN_S as u64);

/// Where and how the node's vault runs.
#[derive(Debug, Clone)]
pub struct VaultConfig {
    /// The node daemon's environment: `PATH`, `HOME`, `TMPDIR` for the CLIs, and the vault settings
    /// (`OVERLORD_VAULT_OP_ACCOUNT`, `OVERLORD_VAULT_BW_TWO_STEP`).
    pub env: Env,
    /// `<node state>/vault`: `bw`'s own data dir is `bw/` under it.
    pub dir: PathBuf,
    /// The machine's name, in the password prompt's title.
    pub node: String,
    /// Set on every `op`/`bw` child besides the fixed variables: empty on a node; a test names its fake CLIs' log.
    pub extra_env: Vec<(String, String)>,
    /// What the vault answers: per-session grants (a node that runs sessions), or unlock windows (a vault node).
    pub mode: VaultMode,
    /// A vault node's blacklist file ([`blacklist`]); none: an empty list.
    pub blacklist: Option<PathBuf>,
}

/// What a node's vault answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultMode {
    /// A node that runs sessions: grants approved per session (`grant`, `search`, `resolve`, `revoke`).
    Grants,
    /// A vault node (`overlord daemon --node <central> --vault-only`): workspace-wide windows (`unlock`, `lock`,
    /// `find`, `read`), opened by Touch ID through the Mac's helper or by an SSH login on the node's machine.
    Windows(Authenticate),
}

/// The account of each provider the last probe found usable, and whether an approval (grants) or an unlock (windows)
/// can be drawn.
#[derive(Debug, Clone, Default)]
struct Probed {
    op: Option<String>,
    bw: Option<BwAccount>,
    approval: bool,
    unlockable: bool,
}

impl Probed {
    fn account_of(&self, provider: Provider) -> Option<Account> {
        match provider {
            Provider::OnePassword => self.op.clone().map(Account::Op),
            Provider::Bitwarden => self.bw.clone().map(Account::Bw),
        }
    }

    fn account(&self, provider: Provider) -> Option<Account> {
        self.approval.then(|| self.account_of(provider)).flatten()
    }

    /// The account a window of `provider` signs in to, when the node can unlock it.
    fn window_account(&self, provider: Provider) -> Option<Account> {
        self.unlockable.then(|| self.account_of(provider)).flatten()
    }
}

/// What the node's `load` carries of its vault: no secret in any of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NodeVaultFacts {
    /// `vault:<provider>`, and on a vault node `vault-unlock` and `authenticate:<how>`.
    pub capabilities: Vec<String>,
    pub grants: Vec<GrantInfo>,
    pub windows: Vec<WindowInfo>,
}

/// The account a grant signs in to.
#[derive(Debug, Clone)]
enum Account {
    /// A 1Password user uuid.
    Op(String),
    Bw(BwAccount),
}

/// A signed-in vault: its token, held in this process only. The open grants of one provider share it.
#[derive(Debug)]
enum VaultSession {
    Op { account: String, token: Secret },
    Bw { token: Secret },
}

impl VaultSession {
    fn provider(&self) -> Provider {
        match self {
            VaultSession::Op { .. } => Provider::OnePassword,
            VaultSession::Bw { .. } => Provider::Bitwarden,
        }
    }
}

#[derive(Debug)]
struct Open {
    info: GrantInfo,
    vault_session: Arc<VaultSession>,
    /// The items it covers, from `info.items`.
    scope: Scope,
    /// The covered items its searches found, by every name a ref may give them.
    seen: Vec<Seen>,
    /// How many refs it has resolved, of [`GRANT_REFS_MAX`].
    resolved: usize,
    /// Its deadline and keepalive task, aborted when it closes for another reason.
    watch: Option<tokio::task::AbortHandle>,
}

impl Open {
    /// Whether `reference` names an item the grant covers: by one of its items, or by a name a search of it found the
    /// item under.
    fn covers_ref(&self, reference: &str) -> bool {
        ref_item(reference).is_some_and(|(vault, item)| {
            self.scope.covers(vault.as_slice(), &[item])
                || self.seen.iter().any(|seen| seen.named_by(vault, item))
        })
    }
}

#[derive(Debug, Default)]
struct State {
    probed: Probed,
    grants: BTreeMap<String, Open>,
    /// An approval (and its sign-in) is under way.
    approving: bool,
    /// A vault node's windows, by provider.
    windows: window::Windows<Arc<VaultSession>, VaultAnswer>,
}

/// The node's vault: its probe, its open grants or windows and the answers to the central's `vault` calls.
pub struct NodeVault {
    clis: Clis,
    platform: Arc<dyn VaultPlatform>,
    uplink: Arc<dyn Outgoing>,
    clock: Arc<dyn Clock>,
    node: String,
    mode: VaultMode,
    /// Read once at the start: a change takes a restart.
    blacklist: Loaded,
    state: Mutex<State>,
}

impl fmt::Debug for NodeVault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NodeVault")
            .field("node", &self.node)
            .field("platform", &self.platform)
            .finish_non_exhaustive()
    }
}

/// Clears the approval mark when the grant that set it ends, however it ends.
struct Approving<'a>(&'a NodeVault);

impl Drop for Approving<'_> {
    fn drop(&mut self) {
        self.0.state().approving = false;
    }
}

fn refused(code: VaultRefusal, detail: impl Into<String>) -> VaultAnswer {
    refusal(code, detail).into()
}

/// A refusal on its way to becoming a call's answer: the error of the steps a call goes through.
#[derive(Debug, Clone)]
struct Refusal {
    code: VaultRefusal,
    detail: String,
}

impl From<Refusal> for VaultAnswer {
    fn from(refusal: Refusal) -> VaultAnswer {
        VaultAnswer::Refused {
            code: refusal.code,
            detail: refusal.detail,
        }
    }
}

fn refusal(code: VaultRefusal, detail: impl Into<String>) -> Refusal {
    Refusal {
        code,
        detail: detail.into(),
    }
}

/// `1 hour`, `15 minutes`, `1 hour 30 minutes`.
fn duration_text(seconds: u32) -> String {
    let unit = |n: u32, one: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    };
    match (seconds / 3600, seconds % 3600 / 60) {
        (0, minutes) => unit(minutes, "minute"),
        (hours, 0) => unit(hours, "hour"),
        (hours, minutes) => format!("{} {}", unit(hours, "hour"), unit(minutes, "minute")),
    }
}

/// The provider as its maker writes it.
const fn provider_name(provider: Provider) -> &'static str {
    match provider {
        Provider::OnePassword => "1Password",
        Provider::Bitwarden => "Bitwarden",
    }
}

/// `text` cut to at most `max` characters at a word, `…` marking the cut.
fn cut_at_word(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let head: String = text.chars().take(max).collect();
    let head: String = match head.rfind(' ') {
        Some(space) if space > 0 => head[..space].to_owned(),
        _ => head.chars().take(max.saturating_sub(1)).collect(),
    };
    format!("{}…", head.trim_end_matches([' ', ',', ';', ':', '.']))
}

/// Whether `c` reorders the text around it when shown (a bidirectional formatting character).
fn is_bidi(c: char) -> bool {
    matches!(
        c,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// `text` as the approval shows words the central wrote: each control or bidirectional formatting character (a
/// newline included) a space, curly double quotes straight so none closes the quote around it, runs of spaces one
/// space, at most `max` characters.
fn shown(text: &str, max: usize) -> String {
    let plain: String = text
        .chars()
        .map(|c| match c {
            '\u{201C}' | '\u{201D}' => '"',
            c if c.is_control() || is_bidi(c) => ' ',
            c => c,
        })
        .collect();
    plain
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

/// What the approval shows for a grant, three lines the node writes: what (`unlock 1Password for 1 hour`, macOS puts
/// the app's name before it), who and why (the session, then the central's reason quoted as its words, cut to
/// [`REASON_SHOWN_CHARS`]), and every item. Words from the central are [`shown`] on one line, so none adds a line.
pub fn approval_text(
    session: &str,
    provider: Provider,
    duration_s: u32,
    items: &[String],
    reason: &str,
) -> String {
    let items = items
        .iter()
        .map(|item| shown(item, GRANT_ITEM_MAX_CHARS))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "unlock {} for {}\nRequested by {}: \u{201C}{}\u{201D}\nItems: {items}",
        provider_name(provider),
        duration_text(duration_s),
        shown(session, SESSION_MAX_CHARS),
        cut_at_word(&shown(reason, REASON_MAX_CHARS), REASON_SHOWN_CHARS)
    )
}

/// The call's problem before anything runs, if any: a duration out of range, no session, no items or too many, a
/// reason empty or too long.
fn grant_problem(duration_s: u32, reason: &str, session: &str, items: &[String]) -> Option<String> {
    if !(GRANT_MIN_S..=GRANT_MAX_S).contains(&duration_s) {
        return Some(format!(
            "duration {duration_s} s; it is {GRANT_MIN_S} to {GRANT_MAX_S} s (5 minutes to 6 hours)"
        ));
    }
    let session_chars = session.trim().chars().count();
    if session_chars == 0 {
        return Some(
            "no session named: a grant belongs to the session that asks for it; upgrade the central, which predates that"
                .to_owned(),
        );
    }
    if session_chars > SESSION_MAX_CHARS || session.contains(char::is_control) {
        return Some(format!(
            "the session name is {session_chars} characters or holds a control character; it is 1 to {SESSION_MAX_CHARS} plain characters"
        ));
    }
    if items.is_empty() {
        return Some(
            "no items named: a grant covers the items it names; upgrade the central, which predates that".to_owned(),
        );
    }
    if let Some(problem) = items_problem(items) {
        return Some(problem);
    }
    let chars = reason.trim().chars().count();
    if chars == 0 || chars > REASON_MAX_CHARS {
        return Some(format!(
            "the reason is {chars} characters; it is 1 to {REASON_MAX_CHARS}"
        ));
    }
    None
}

impl NodeVault {
    pub fn new(
        config: VaultConfig,
        platform: Arc<dyn VaultPlatform>,
        uplink: Arc<dyn Outgoing>,
        clock: Arc<dyn Clock>,
    ) -> Arc<NodeVault> {
        let blacklist = Blacklist::load(config.blacklist.as_deref());
        if let Loaded::Broken(why) = &blacklist {
            tracing::warn!(
                "node vault: the blacklist does not parse, every read is refused until it is fixed and the vault node restarts: {why}"
            );
        }
        Arc::new(NodeVault {
            clis: Clis::new(config.env, config.dir, config.extra_env, Arc::clone(&clock)),
            platform,
            uplink,
            clock,
            node: config.node,
            mode: config.mode,
            blacklist,
            state: Mutex::new(State::default()),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        crate::locks::lock(&self.state)
    }

    /// What the node's `load` carries: the capabilities of the last probe (`vault:1password`, `vault:bitwarden`; on a
    /// vault node with at least one, `vault-unlock` and `authenticate:<how>`), the open grants, oldest first, and the
    /// open windows. No secret in any.
    pub fn facts(&self) -> NodeVaultFacts {
        let state = self.state();
        let mut capabilities: Vec<String> = Provider::ALL
            .into_iter()
            .filter(|p| match self.mode {
                VaultMode::Grants => state.probed.account(*p).is_some(),
                VaultMode::Windows(_) => state.probed.window_account(*p).is_some(),
            })
            .map(Provider::capability)
            .collect();
        if let VaultMode::Windows(how) = self.mode
            && !capabilities.is_empty()
        {
            capabilities.push(CAPABILITY_UNLOCK.to_owned());
            capabilities.push(how.capability());
        }
        let mut grants: Vec<GrantInfo> = state
            .grants
            .values()
            .map(|open| open.info.clone())
            .collect();
        grants.sort_by(|a, b| {
            a.opened_ts
                .total_cmp(&b.opened_ts)
                .then_with(|| a.grant.cmp(&b.grant))
        });
        NodeVaultFacts {
            capabilities,
            grants,
            windows: state.windows.infos(),
        }
    }

    /// Probe now what the node can grant: each CLI and its account, and the platform's approval (grants) or whether it
    /// can unlock (windows: the helper's `capabilities` answer on a biometric vault node; always on an SSH one).
    pub async fn probe(&self) {
        let (approval, unlockable) = match self.mode {
            VaultMode::Grants => (self.platform.check().await, false),
            VaultMode::Windows(Authenticate::Biometric) => {
                (false, self.platform.capabilities().await.is_some())
            }
            VaultMode::Windows(Authenticate::Ssh) => (false, true),
        };
        let op = if self.clis.find(Tool::Op).is_some() {
            onepassword::account(&self.clis)
                .await
                .map_err(|why| tracing::info!("node vault: no 1Password grant: {why}"))
                .ok()
        } else {
            None
        };
        let bw = if self.clis.find(Tool::Bw).is_some() {
            bitwarden::account(&self.clis)
                .await
                .map_err(|why| tracing::info!("node vault: no Bitwarden grant: {why}"))
                .ok()
        } else {
            None
        };
        self.state().probed = Probed {
            op,
            bw,
            approval,
            unlockable,
        };
    }

    /// Probe now and every [`PROBE_EVERY`], for ever: the node daemon spawns it.
    pub async fn run_probes(self: Arc<Self>) {
        loop {
            self.probe().await;
            self.clock.sleep(PROBE_EVERY).await;
        }
    }

    /// Answer `body` in a task of its own: its `vault_result` goes on the uplink.
    pub fn handle(self: &Arc<Self>, body: VaultBody) {
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let answer = this.answer(body.call).await;
            this.send(Some(body.request), answer);
        });
    }

    fn send(&self, request: Option<String>, answer: VaultAnswer) {
        let body = Body::VaultResult(VaultResultBody { request, answer });
        if let Err(full) = self.uplink.send(body) {
            tracing::warn!("node vault: a vault_result is dropped: {full}");
        }
    }

    /// The answer to `call`.
    pub async fn answer(self: &Arc<Self>, call: VaultCall) -> VaultAnswer {
        match call {
            VaultCall::Grant {
                provider,
                duration_s,
                reason,
                session,
                items,
            } => {
                self.grant(provider, duration_s, &reason, &session, &items)
                    .await
            }
            VaultCall::Search {
                grant,
                query,
                session,
            } => self.search(&grant, session.as_deref(), &query).await,
            VaultCall::Resolve {
                grant,
                refs,
                session,
            } => self.resolve(&grant, session.as_deref(), &refs).await,
            VaultCall::Revoke { grant, session } => self.revoke(&grant, session.as_deref()).await,
            VaultCall::Unlock {
                provider,
                duration_s,
                reason,
                session,
            } => self.unlock(provider, duration_s, &reason, &session).await,
            VaultCall::Lock { provider, session } => self.lock(provider, &session).await,
            VaultCall::Find {
                provider,
                query,
                session: _,
            } => self.find(provider, &query).await,
            VaultCall::Read { refs, session: _ } => self.read(&refs).await,
        }
    }

    /// An open grant `session` may take again for `items` of `provider`: its own, covering every item, refs left,
    /// before its `until_ts`, on a vault session whose keepalive passes.
    async fn reusable(
        &self,
        provider: Provider,
        session: &str,
        items: &[String],
    ) -> Option<GrantInfo> {
        let now = self.clock.now();
        let found = self
            .state()
            .grants
            .values()
            .find(|open| {
                open.info.provider == provider
                    && open.info.session == session
                    && open.resolved < GRANT_REFS_MAX
                    && open.info.until_ts > now
                    && items_cover(&open.info.items, items)
            })
            .map(|open| open.info.clone())?;
        self.live_shared_session(provider).await?;
        Some(found)
    }

    /// The vault session the open grants of `provider` share, when one is open.
    fn shared_session(&self, provider: Provider) -> Option<Arc<VaultSession>> {
        self.state()
            .grants
            .values()
            .find(|open| open.info.provider == provider)
            .map(|open| Arc::clone(&open.vault_session))
    }

    /// The vault session `provider`'s open grants share, once its keepalive passes. One whose keepalive fails is gone:
    /// every grant on it closes `failed` ([`NodeVault::session_gone`]), and none is answered.
    async fn live_shared_session(&self, provider: Provider) -> Option<Arc<VaultSession>> {
        let shared = self.shared_session(provider)?;
        match self.keepalive(&shared).await {
            Ok(()) => Some(shared),
            Err(failed) => {
                self.session_gone(&shared, &failed).await;
                None
            }
        }
    }

    /// The keepalive of `vault_session`: 1Password's ([`onepassword::keepalive`]); a Bitwarden session has none.
    async fn keepalive(&self, vault_session: &VaultSession) -> Result<(), OpFailed> {
        match vault_session {
            VaultSession::Op { account, token } => {
                onepassword::keepalive(&self.clis, account, token).await
            }
            VaultSession::Bw { .. } => Ok(()),
        }
    }

    /// `vault_session` stopped working (`failed`, 1Password's word or the keepalive's): every grant on it closes
    /// `failed` and it signs out, best effort. Their timers are left to end themselves at their next wake.
    async fn session_gone(&self, vault_session: &Arc<VaultSession>, failed: &OpFailed) {
        let gone: Vec<String> = {
            let mut state = self.state();
            let ids: Vec<String> = state
                .grants
                .iter()
                .filter(|(_, open)| Arc::ptr_eq(&open.vault_session, vault_session))
                .map(|(id, _)| id.clone())
                .collect();
            for id in &ids {
                state.grants.remove(id);
            }
            ids
        };
        let Some(first) = gone.first() else {
            return;
        };
        tracing::warn!(
            "node vault: the {} session of grants {} stopped working: {failed}",
            vault_session.provider().as_str(),
            gone.join(", ")
        );
        self.sign_out(first, Arc::clone(vault_session)).await;
        for grant in gone {
            self.send(
                None,
                VaultAnswer::Closed {
                    grant,
                    why: ClosedWhy::Failed,
                },
            );
        }
    }

    /// `grant` is past its `until_ts` on the wall clock: it closes `expired` now, since its timer may lag behind a
    /// Mac's sleep. True when it closed.
    async fn close_if_past(&self, grant: &str) -> bool {
        let past = self
            .state()
            .grants
            .get(grant)
            .is_some_and(|open| self.clock.now() >= open.info.until_ts);
        if past {
            self.close_by_itself(grant, ClosedWhy::Expired).await;
        }
        past
    }

    /// Mark an approval under way; none when one is already.
    fn begin_approval(&self) -> Option<Approving<'_>> {
        let mut state = self.state();
        if state.approving {
            return None;
        }
        state.approving = true;
        Some(Approving(self))
    }

    async fn grant(
        self: &Arc<Self>,
        provider: Provider,
        duration_s: u32,
        reason: &str,
        session: &str,
        items: &[String],
    ) -> VaultAnswer {
        if let Some(problem) = grant_problem(duration_s, reason, session, items) {
            return refused(VaultRefusal::Invalid, problem);
        }
        let items = grant_items(items);
        if let Some(open) = self.reusable(provider, session, &items).await {
            return VaultAnswer::Granted {
                grant: open,
                reused: true,
            };
        }
        let Some(account) = self.state().probed.account(provider) else {
            return refused(
                VaultRefusal::Unavailable,
                format!(
                    "{} cannot grant {} now: its `{}` CLI, its account or its approval is missing",
                    self.node,
                    provider.as_str(),
                    if provider == Provider::OnePassword {
                        "op"
                    } else {
                        "bw"
                    }
                ),
            );
        };
        let Some(_approving) = self.begin_approval() else {
            return refused(
                VaultRefusal::Busy,
                format!(
                    "another grant waits on the user's approval on {}",
                    self.node
                ),
            );
        };
        // Recheck under the mark: a grant the session can reuse may have opened while this one was checked.
        if let Some(open) = self.reusable(provider, session, &items).await {
            return VaultAnswer::Granted {
                grant: open,
                reused: true,
            };
        }
        let text = approval_text(session, provider, duration_s, &items, reason);
        let stored = match self
            .platform
            .approve(&text, APPROVAL_WITHIN, provider)
            .await
        {
            Approval::Approved(stored) => stored,
            Approval::Denied => {
                return refused(VaultRefusal::Denied, "the user refused the approval");
            }
            Approval::Cancelled => {
                return refused(VaultRefusal::Cancelled, "the user cancelled the approval");
            }
            Approval::TimedOut => {
                return refused(
                    VaultRefusal::TimedOut,
                    format!("no answer from the user within {APPROVAL_WITHIN_S} s"),
                );
            }
            Approval::Unavailable => {
                return refused(
                    VaultRefusal::Unavailable,
                    "no approval can be drawn on this node",
                );
            }
        };
        let vault_session = if let Some(shared) = self.live_shared_session(provider).await {
            shared
        } else {
            let (password, from_item) = match stored {
                Some(password) => (password, true),
                None => match self.ask_password(provider).await {
                    Ok(password) => (password, false),
                    Err(refusal) => return refusal.into(),
                },
            };
            match self
                .sign_in_storing(provider, &account, password, from_item)
                .await
            {
                Ok(signed_in) => Arc::new(signed_in),
                Err(refusal) => return refusal.into(),
            }
        };
        let info = self.open(vault_session, duration_s, reason.trim(), session, items);
        VaultAnswer::Granted {
            grant: info,
            reused: false,
        }
    }

    /// The native prompt for `provider`'s master password.
    async fn ask_password(&self, provider: Provider) -> Result<Secret, Refusal> {
        let title = format!("Your {} password", provider_name(provider));
        match self
            .platform
            .ask(&title, AskKind::Password, APPROVAL_WITHIN)
            .await
        {
            Asked::Given(password) if !password.is_empty() => Ok(password),
            Asked::Given(_) | Asked::Cancelled => Err(refusal(
                VaultRefusal::Cancelled,
                "the user cancelled the password prompt",
            )),
            Asked::TimedOut => Err(refusal(
                VaultRefusal::TimedOut,
                format!("no password typed within {APPROVAL_WITHIN_S} s"),
            )),
        }
    }

    /// Sign in with `password`; one from the item that fails is asked once and retried once. A password that signs in
    /// and did not come from the item is stored.
    async fn sign_in_storing(
        &self,
        provider: Provider,
        account: &Account,
        password: Secret,
        from_item: bool,
    ) -> Result<VaultSession, Refusal> {
        let (signed_in, typed) = match self.sign_in(account, &password).await {
            Ok(signed_in) => (signed_in, (!from_item).then_some(password)),
            Err(Refusal {
                code: VaultRefusal::SignInFailed,
                detail,
            }) if from_item => {
                tracing::info!(
                    "node vault: the stored {} password did not sign in ({detail}): asking again",
                    provider.as_str()
                );
                drop(password);
                let typed = self.ask_password(provider).await?;
                (self.sign_in(account, &typed).await?, Some(typed))
            }
            Err(answer) => return Err(answer),
        };
        if let Some(typed) = typed
            && let Err(why) = self.platform.store(provider, &typed).await
        {
            tracing::warn!(
                "node vault: the {} password signed in and was not stored: {why}",
                provider.as_str()
            );
        }
        Ok(signed_in)
    }

    async fn sign_in(&self, account: &Account, password: &Secret) -> Result<VaultSession, Refusal> {
        match account {
            Account::Op(account) => onepassword::sign_in(&self.clis, account, password)
                .await
                .map(|token| VaultSession::Op {
                    account: account.clone(),
                    token,
                })
                .map_err(|why| {
                    refusal(
                        VaultRefusal::SignInFailed,
                        format!("{} could not sign in to 1password: {why}", self.node),
                    )
                }),
            Account::Bw(account) => {
                match bitwarden::sign_in(
                    &self.clis,
                    account,
                    password,
                    self.platform.as_ref(),
                    APPROVAL_WITHIN,
                )
                .await
                {
                    Ok(token) => Ok(VaultSession::Bw { token }),
                    Err(bitwarden::SignInFailed::Refused(why)) => Err(refusal(
                        VaultRefusal::SignInFailed,
                        format!("{} could not sign in to bitwarden: {why}", self.node),
                    )),
                    Err(bitwarden::SignInFailed::Cancelled) => Err(refusal(
                        VaultRefusal::Cancelled,
                        "the user cancelled the two-step code prompt",
                    )),
                    Err(bitwarden::SignInFailed::TimedOut) => Err(refusal(
                        VaultRefusal::TimedOut,
                        format!("no two-step code typed within {APPROVAL_WITHIN_S} s"),
                    )),
                }
            }
        }
    }

    fn new_grant_id(&self) -> String {
        let random: [u8; 10] = crate::digest::random_bytes(10)
            .ok()
            .and_then(|bytes| bytes.try_into().ok())
            .unwrap_or_default();
        crate::vigie::outbox::ulid(self.clock.now(), &random)
    }

    /// Hold a new grant of `session` on `vault_session`, covering `items`, until its deadline, with its timers.
    fn open(
        self: &Arc<Self>,
        vault_session: Arc<VaultSession>,
        duration_s: u32,
        reason: &str,
        session: &str,
        items: Vec<String>,
    ) -> GrantInfo {
        let now = self.clock.now();
        let provider = vault_session.provider();
        let info = GrantInfo {
            grant: self.new_grant_id(),
            provider,
            session: session.to_owned(),
            items,
            reason: reason.to_owned(),
            opened_ts: now,
            until_ts: now + f64::from(duration_s),
        };
        let id = info.grant.clone();
        self.state().grants.insert(
            id.clone(),
            Open {
                scope: Scope::new(&info.items),
                info: info.clone(),
                vault_session,
                seen: Vec::new(),
                resolved: 0,
                watch: None,
            },
        );
        let watch = tokio::spawn(Arc::clone(self).watch(id.clone(), provider, info.until_ts));
        if let Some(open) = self.state().grants.get_mut(&id) {
            open.watch = Some(watch.abort_handle());
        }
        info
    }

    /// The grant's timer: it closes `expired` at `until_ts`, and a 1Password one runs its vault session's keepalive
    /// every [`KEEPALIVE_EVERY`] until then, never past it; a failed one closes every grant on the session
    /// ([`NodeVault::session_gone`]). Each wake reads the wall clock again: the timer runs on the monotonic clock,
    /// which a Mac's sleep stops.
    async fn watch(self: Arc<Self>, grant: String, provider: Provider, until_ts: f64) {
        loop {
            let left = Duration::try_from_secs_f64(until_ts - self.clock.now()).unwrap_or_default();
            if left.is_zero() {
                self.close_by_itself(&grant, ClosedWhy::Expired).await;
                return;
            }
            let keeps_alive = provider == Provider::OnePassword && left > KEEPALIVE_EVERY;
            self.clock
                .sleep(if keeps_alive { KEEPALIVE_EVERY } else { left })
                .await;
            if !keeps_alive || self.close_if_past(&grant).await {
                continue;
            }
            let Some(vault_session) = self.vault_session_of(&grant) else {
                return;
            };
            if let Err(failed) = self.keepalive(&vault_session).await {
                self.session_gone(&vault_session, &failed).await;
                return;
            }
        }
    }

    fn vault_session_of(&self, grant: &str) -> Option<Arc<VaultSession>> {
        self.state()
            .grants
            .get(grant)
            .map(|open| Arc::clone(&open.vault_session))
    }

    /// Sign `vault_session` out: its token is dropped with it.
    async fn sign_out(&self, grant: &str, vault_session: Arc<VaultSession>) {
        let done = match vault_session.as_ref() {
            VaultSession::Op { account, token } => {
                onepassword::close(&self.clis, account, token).await
            }
            VaultSession::Bw { token } => bitwarden::close(&self.clis, token).await,
        };
        if let Err(why) = done {
            tracing::warn!("node vault: grant {grant} did not sign out: {why}");
        }
    }

    /// End `open`, taken out of the grants already: its vault session signs out unless another open grant shares it.
    async fn release(&self, grant: &str, open: Open) {
        let shared = self
            .state()
            .grants
            .values()
            .any(|other| Arc::ptr_eq(&other.vault_session, &open.vault_session));
        if !shared {
            self.sign_out(grant, open.vault_session).await;
        }
    }

    /// Close `grant` unasked, `closed` sent with `why`; its own timer calls this, so the timer is left to end itself.
    async fn close_by_itself(&self, grant: &str, why: ClosedWhy) {
        let Some(open) = self.state().grants.remove(grant) else {
            return;
        };
        self.release(grant, open).await;
        self.send(
            None,
            VaultAnswer::Closed {
                grant: grant.to_owned(),
                why,
            },
        );
    }

    /// Close `grant` for its refs are spent: its timer stopped, `closed` (`exhausted`) sent.
    async fn exhaust(&self, grant: &str) {
        if let Some(watch) = self
            .state()
            .grants
            .get_mut(grant)
            .and_then(|open| open.watch.take())
        {
            watch.abort();
        }
        self.close_by_itself(grant, ClosedWhy::Exhausted).await;
    }

    fn no_grant(&self, grant: &str, session: &str) -> Refusal {
        refusal(
            VaultRefusal::NoGrant,
            format!(
                "no grant {grant} of session {} is open on {}",
                shown(session, SESSION_MAX_CHARS),
                self.node
            ),
        )
    }

    /// The open grant `grant` when `session` is the one it belongs to. Refused `invalid` with no session (a central
    /// predating session-bound grants), `no_grant` for another session's grant as for one not open.
    fn own<'s>(
        &self,
        state: &'s mut State,
        grant: &str,
        session: Option<&str>,
    ) -> Result<&'s mut Open, Refusal> {
        let Some(session) = session else {
            return Err(refusal(
                VaultRefusal::Invalid,
                "no session named: a grant answers only the session it belongs to; upgrade the central, which predates that",
            ));
        };
        match state.grants.get_mut(grant) {
            Some(open) if open.info.session == session => Ok(open),
            _ => Err(self.no_grant(grant, session)),
        }
    }

    async fn revoke(&self, grant: &str, session: Option<&str>) -> VaultAnswer {
        let open = {
            let mut state = self.state();
            if let Err(refusal) = self.own(&mut state, grant, session) {
                return refusal.into();
            }
            state.grants.remove(grant)
        };
        if let Some(mut open) = open {
            if let Some(watch) = open.watch.take() {
                watch.abort();
            }
            self.release(grant, open).await;
        }
        VaultAnswer::Revoked {
            grant: grant.to_owned(),
        }
    }

    /// The node daemon stops: every grant and window closes, each vault session signs out once, and each `closed` and
    /// `window_closed` (`stopped`) is queued.
    pub async fn close_all(&self) {
        self.close_windows().await;
        let mut open: Vec<(String, Open)> = std::mem::take(&mut self.state().grants)
            .into_iter()
            .collect();
        while let Some((grant, mut one)) = open.pop() {
            if let Some(watch) = one.watch.take() {
                watch.abort();
            }
            let shared = open
                .iter()
                .any(|(_, other)| Arc::ptr_eq(&other.vault_session, &one.vault_session));
            if !shared {
                self.sign_out(&grant, one.vault_session).await;
            }
            self.send(
                None,
                VaultAnswer::Closed {
                    grant,
                    why: ClosedWhy::Stopped,
                },
            );
        }
    }

    /// 1Password answered a call in `grant`'s `vault_session` that the session is gone: every grant on it closes
    /// `failed`, and the call is refused `no_grant` with 1Password's own error kept out of it.
    async fn expired_on_node(
        &self,
        grant: &str,
        vault_session: &Arc<VaultSession>,
        failed: &OpFailed,
    ) -> VaultAnswer {
        self.session_gone(vault_session, failed).await;
        refused(
            VaultRefusal::NoGrant,
            format!(
                "grant {grant} expired on {}: 1Password signed its session out",
                self.node
            ),
        )
    }

    async fn search(&self, grant: &str, session: Option<&str>, query: &str) -> VaultAnswer {
        self.close_if_past(grant).await;
        let (vault_session, scope) = {
            let mut state = self.state();
            match self.own(&mut state, grant, session) {
                Ok(open) => (Arc::clone(&open.vault_session), open.scope.clone()),
                Err(refusal) => return refusal.into(),
            }
        };
        if query.trim().is_empty() {
            return refused(
                VaultRefusal::Invalid,
                "an empty query: give words of the item's title",
            );
        }
        let found = match vault_session.as_ref() {
            VaultSession::Op { account, token } => {
                match onepassword::search(&self.clis, account, token, query, Within::Scope(&scope))
                    .await
                {
                    Err(failed) if failed.signed_out => {
                        return self.expired_on_node(grant, &vault_session, &failed).await;
                    }
                    found => found.map_err(|failed| failed.why),
                }
            }
            VaultSession::Bw { token } => {
                bitwarden::search(&self.clis, token, query, Within::Scope(&scope)).await
            }
        };
        match found {
            Ok(items) => {
                if let Some(open) = self.state().grants.get_mut(grant) {
                    for seen in items.iter().map(Seen::of) {
                        if !open.seen.contains(&seen) {
                            open.seen.push(seen);
                        }
                    }
                }
                VaultAnswer::Found { items }
            }
            Err(why) => refused(
                VaultRefusal::Unavailable,
                format!("the search on {} failed: {why}", self.node),
            ),
        }
    }

    async fn resolve(&self, grant: &str, session: Option<&str>, refs: &[String]) -> VaultAnswer {
        self.close_if_past(grant).await;
        let (vault_session, spent) = {
            let mut state = self.state();
            let open = match self.own(&mut state, grant, session) {
                Ok(open) => open,
                Err(refusal) => return refusal.into(),
            };
            if refs.is_empty() || refs.len() > RESOLVE_REFS_MAX {
                return refused(
                    VaultRefusal::Invalid,
                    format!(
                        "{} refs; a resolve names 1 to {RESOLVE_REFS_MAX}",
                        refs.len()
                    ),
                );
            }
            let provider = open.info.provider;
            if let Some(other) = refs
                .iter()
                .find(|r| Provider::of_ref(r) != Some(provider) || ref_item(r).is_none())
            {
                return refused(
                    VaultRefusal::BadRef,
                    format!(
                        "{other}: not a ref of the grant's provider, {}: op://<vault>/<item>/<field> or bw://<item id>/<field>",
                        provider.as_str()
                    ),
                );
            }
            if let Some(outside) = refs.iter().find(|r| !open.covers_ref(r)) {
                return refused(
                    VaultRefusal::OutOfScope,
                    format!(
                        "{outside}: grant {grant} covers {}, not this item; name it in a new credential_grant, which the user approves",
                        open.info.items.join(", ")
                    ),
                );
            }
            let resolved = open.resolved.saturating_add(refs.len());
            if resolved > GRANT_REFS_MAX {
                (None, true)
            } else {
                open.resolved = resolved;
                (
                    Some(Arc::clone(&open.vault_session)),
                    resolved == GRANT_REFS_MAX,
                )
            }
        };
        let Some(vault_session) = vault_session else {
            self.exhaust(grant).await;
            return refused(
                VaultRefusal::Exhausted,
                format!(
                    "grant {grant} has resolved its {GRANT_REFS_MAX} refs and is closed: call credential_grant again"
                ),
            );
        };
        let values = match vault_session.as_ref() {
            VaultSession::Op { account, token } => {
                match onepassword::resolve(&self.clis, account, token, refs).await {
                    Err(failed) if failed.signed_out => {
                        return self.expired_on_node(grant, &vault_session, &failed).await;
                    }
                    values => values.map_err(|failed| failed.why),
                }
            }
            VaultSession::Bw { token } => bitwarden::resolve(&self.clis, token, refs).await,
        };
        if spent {
            self.exhaust(grant).await;
        }
        match values {
            Ok(values) => VaultAnswer::Resolved { values },
            Err(why) => refused(VaultRefusal::BadRef, why),
        }
    }
}

/// The machine's name for the password prompt: the host name, `.local` dropped.
pub fn machine_name() -> String {
    let name = rustix::system::uname()
        .nodename()
        .to_string_lossy()
        .into_owned();
    name.strip_suffix(".local")
        .map_or_else(|| name.clone(), str::to_owned)
}
