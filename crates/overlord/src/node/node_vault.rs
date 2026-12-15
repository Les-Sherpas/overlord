//! Vault grants held by a node (docs/specs/2026-12-06-privileged-access.md, section 3): the central's `vault` calls
//! run here, in the node daemon, each in its own task, each answered by one `vault_result` on the uplink.
//!
//! - `grant`: a grant of the provider open already is answered as it is (`reused`). Else the user approves through the
//!   platform ([`VaultPlatform::approve`], Touch ID on a Mac), which reads the stored master password; with none
//!   stored, a native prompt asks for it ([`VaultPlatform::ask`]). The node signs in itself ([`onepassword`],
//!   [`bitwarden`]) and keeps the session token in this process; a password typed in that signs in is stored, a stored
//!   one that fails is asked once and retried once. One approval at a time: a second grant meanwhile is `busy`.
//! - `search`: refs only, never a value. `resolve`: each ref's value, the only answer that carries one.
//! - `revoke`, and by itself at the deadline, on a failed keepalive (1Password's `op whoami` every
//!   [`KEEPALIVE_EVERY`]) or at [`NodeVault::close_all`]: the session signs out and `closed` goes to the central.
//!
//! What the node can grant is probed at start and every [`PROBE_EVERY`] ([`NodeVault::run_probes`]): the CLI on the
//! daemon's `PATH`, its account, and the platform's approval; the node's `load` carries it ([`NodeVault::facts`]).
//! The master password and the session token never leave this process but for the `op`/`bw` children's stdin or
//! environment; timers run on the [`Clock`].

pub mod bitwarden;
pub mod cli;
mod matching;
pub mod onepassword;
pub mod platform;
pub mod secret;

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use overlord_core::{Clock, Env};
use overlord_node_proto::Body;
use overlord_node_proto::vault::{
    APPROVAL_WITHIN_S, ClosedWhy, GRANT_MAX_S, GRANT_MIN_S, GrantInfo, Provider, RESOLVE_REFS_MAX,
    VaultAnswer, VaultBody, VaultCall, VaultRefusal, VaultResultBody,
};

use self::bitwarden::BwAccount;
use self::cli::{Clis, Tool};
use self::platform::{Approval, AskKind, Asked, VaultPlatform};
use self::secret::Secret;
use super::session::Outgoing;

/// How often the node probes what it can grant.
pub const PROBE_EVERY: Duration = Duration::from_mins(5);
/// How often an open 1Password grant runs `op whoami`: 1Password drops a session after 30 idle minutes.
pub const KEEPALIVE_EVERY: Duration = Duration::from_mins(10);
/// The longest reason a grant shows, in characters.
pub const REASON_MAX_CHARS: usize = 200;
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
}

/// The account of each provider the last probe found usable, and whether an approval can be drawn.
#[derive(Debug, Clone, Default)]
struct Probed {
    op: Option<String>,
    bw: Option<BwAccount>,
    approval: bool,
}

impl Probed {
    fn account(&self, provider: Provider) -> Option<Account> {
        if !self.approval {
            return None;
        }
        match provider {
            Provider::OnePassword => self.op.clone().map(Account::Op),
            Provider::Bitwarden => self.bw.clone().map(Account::Bw),
        }
    }
}

/// The account a grant signs in to.
#[derive(Debug, Clone)]
enum Account {
    /// A 1Password user uuid.
    Op(String),
    Bw(BwAccount),
}

/// An open grant's vault session: its token, held in this process only.
#[derive(Debug)]
enum Session {
    Op { account: String, token: Secret },
    Bw { token: Secret },
}

#[derive(Debug)]
struct Open {
    info: GrantInfo,
    session: Arc<Session>,
    /// Its deadline and keepalive task, aborted when it closes for another reason.
    watch: Option<tokio::task::AbortHandle>,
}

#[derive(Debug, Default)]
struct State {
    probed: Probed,
    grants: BTreeMap<String, Open>,
    /// An approval (and its sign-in) is under way.
    approving: bool,
}

/// The node's vault: its probe, its open grants and the answers to the central's `vault` calls.
pub struct NodeVault {
    clis: Clis,
    platform: Arc<dyn VaultPlatform>,
    uplink: Arc<dyn Outgoing>,
    clock: Arc<dyn Clock>,
    node: String,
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
    VaultAnswer::Refused {
        code,
        detail: detail.into(),
    }
}

/// `2 h`, `90 min`.
fn duration_text(seconds: u32) -> String {
    if seconds.is_multiple_of(3600) {
        format!("{} h", seconds / 3600)
    } else {
        format!("{} min", seconds / 60)
    }
}

/// The call's problem before anything runs, if any: a duration out of range, a reason empty or too long.
fn grant_problem(duration_s: u32, reason: &str) -> Option<String> {
    if !(GRANT_MIN_S..=GRANT_MAX_S).contains(&duration_s) {
        return Some(format!(
            "duration {duration_s} s; it is {GRANT_MIN_S} to {GRANT_MAX_S} s (1 to 6 hours)"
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

impl NodeVault {
    pub fn new(
        config: VaultConfig,
        platform: Arc<dyn VaultPlatform>,
        uplink: Arc<dyn Outgoing>,
        clock: Arc<dyn Clock>,
    ) -> Arc<NodeVault> {
        Arc::new(NodeVault {
            clis: Clis::new(config.env, config.dir, config.extra_env, Arc::clone(&clock)),
            platform,
            uplink,
            clock,
            node: config.node,
            state: Mutex::new(State::default()),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the node's `load` carries: the capabilities of the last probe (`vault:1password`, `vault:bitwarden`) and
    /// the open grants, oldest first. No secret in either.
    pub fn facts(&self) -> (Vec<String>, Vec<GrantInfo>) {
        let state = self.state();
        let capabilities = Provider::ALL
            .into_iter()
            .filter(|p| state.probed.account(*p).is_some())
            .map(Provider::capability)
            .collect();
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
        (capabilities, grants)
    }

    /// Probe now what the node can grant: each CLI and its account, and the platform's approval.
    pub async fn probe(&self) {
        let approval = self.platform.check().await;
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
        self.state().probed = Probed { op, bw, approval };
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
            } => self.grant(provider, duration_s, &reason, &session).await,
            VaultCall::Search { grant, query } => self.search(&grant, &query).await,
            VaultCall::Resolve { grant, refs } => self.resolve(&grant, &refs).await,
            VaultCall::Revoke { grant } => self.revoke(&grant).await,
        }
    }

    fn open_of(&self, provider: Provider) -> Option<GrantInfo> {
        self.state()
            .grants
            .values()
            .find(|open| open.info.provider == provider)
            .map(|open| open.info.clone())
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
    ) -> VaultAnswer {
        if let Some(open) = self.open_of(provider) {
            return VaultAnswer::Granted {
                grant: open,
                reused: true,
            };
        }
        if let Some(problem) = grant_problem(duration_s, reason) {
            return refused(VaultRefusal::Invalid, problem);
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
        // Recheck under the mark: a grant of the provider may have opened while this one was checked.
        if let Some(open) = self.open_of(provider) {
            return VaultAnswer::Granted {
                grant: open,
                reused: true,
            };
        }
        let shown = format!(
            "{session} asks for {} access for {}: {}",
            provider.as_str(),
            duration_text(duration_s),
            reason.trim()
        );
        let (password, from_item) = match self
            .platform
            .approve(&shown, APPROVAL_WITHIN, provider)
            .await
        {
            Approval::Approved(Some(password)) => (password, true),
            Approval::Approved(None) => match self.ask_password(provider).await {
                Ok(password) => (password, false),
                Err(answer) => return answer,
            },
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
        let session_of = match self
            .sign_in_storing(provider, &account, password, from_item)
            .await
        {
            Ok(opened) => opened,
            Err(answer) => return answer,
        };
        let info = self.open(provider, session_of, duration_s, reason.trim(), session);
        VaultAnswer::Granted {
            grant: info,
            reused: false,
        }
    }

    /// The native prompt for `provider`'s master password.
    async fn ask_password(&self, provider: Provider) -> Result<Secret, VaultAnswer> {
        let title = format!(
            "Overlord: {} account password for {}",
            provider.as_str(),
            self.node
        );
        match self
            .platform
            .ask(&title, AskKind::Password, APPROVAL_WITHIN)
            .await
        {
            Asked::Given(password) if !password.is_empty() => Ok(password),
            Asked::Given(_) | Asked::Cancelled => Err(refused(
                VaultRefusal::Cancelled,
                "the user cancelled the password prompt",
            )),
            Asked::TimedOut => Err(refused(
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
    ) -> Result<Session, VaultAnswer> {
        let (session, typed) = match self.sign_in(account, &password).await {
            Ok(session) => (session, (!from_item).then_some(password)),
            Err(VaultAnswer::Refused {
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
        Ok(session)
    }

    async fn sign_in(&self, account: &Account, password: &Secret) -> Result<Session, VaultAnswer> {
        match account {
            Account::Op(account) => onepassword::sign_in(&self.clis, account, password)
                .await
                .map(|token| Session::Op {
                    account: account.clone(),
                    token,
                })
                .map_err(|why| {
                    refused(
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
                    Ok(token) => Ok(Session::Bw { token }),
                    Err(bitwarden::SignInFailed::Refused(why)) => Err(refused(
                        VaultRefusal::SignInFailed,
                        format!("{} could not sign in to bitwarden: {why}", self.node),
                    )),
                    Err(bitwarden::SignInFailed::Cancelled) => Err(refused(
                        VaultRefusal::Cancelled,
                        "the user cancelled the two-step code prompt",
                    )),
                    Err(bitwarden::SignInFailed::TimedOut) => Err(refused(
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

    /// Hold `session` as a new grant until its deadline, with its timers.
    fn open(
        self: &Arc<Self>,
        provider: Provider,
        session: Session,
        duration_s: u32,
        reason: &str,
        asker: &str,
    ) -> GrantInfo {
        let now = self.clock.now();
        let info = GrantInfo {
            grant: self.new_grant_id(),
            provider,
            session: asker.to_owned(),
            reason: reason.to_owned(),
            opened_ts: now,
            until_ts: now + f64::from(duration_s),
        };
        let id = info.grant.clone();
        self.state().grants.insert(
            id.clone(),
            Open {
                info: info.clone(),
                session: Arc::new(session),
                watch: None,
            },
        );
        let watch = tokio::spawn(Arc::clone(self).watch(
            id.clone(),
            provider,
            Duration::from_secs(u64::from(duration_s)),
        ));
        if let Some(open) = self.state().grants.get_mut(&id) {
            open.watch = Some(watch.abort_handle());
        }
        info
    }

    /// The grant's timers: its deadline, and for 1Password its keepalive.
    async fn watch(self: Arc<Self>, grant: String, provider: Provider, lasts: Duration) {
        let mut deadline = self.clock.sleep(lasts);
        loop {
            let keepalive: platform::Pending<'static, ()> = match provider {
                Provider::OnePassword => self.clock.sleep(KEEPALIVE_EVERY),
                Provider::Bitwarden => Box::pin(std::future::pending()),
            };
            tokio::select! {
                () = &mut deadline => {
                    self.close_by_itself(&grant, ClosedWhy::Expired).await;
                    return;
                }
                () = keepalive => {
                    let Some(session) = self.session_of(&grant) else { return };
                    if let Session::Op { account, token } = session.as_ref()
                        && let Err(why) = onepassword::keepalive(&self.clis, account, token).await
                    {
                        tracing::warn!("node vault: grant {grant}'s 1Password session failed: {why}");
                        self.close_by_itself(&grant, ClosedWhy::Failed).await;
                        return;
                    }
                }
            }
        }
    }

    fn session_of(&self, grant: &str) -> Option<Arc<Session>> {
        self.state()
            .grants
            .get(grant)
            .map(|open| Arc::clone(&open.session))
    }

    /// Sign `session` out: its token is dropped with it.
    async fn sign_out(&self, grant: &str, session: Arc<Session>) {
        let done = match session.as_ref() {
            Session::Op { account, token } => onepassword::close(&self.clis, account, token).await,
            Session::Bw { token } => bitwarden::close(&self.clis, token).await,
        };
        if let Err(why) = done {
            tracing::warn!("node vault: grant {grant} did not sign out: {why}");
        }
    }

    /// Close `grant` from its own timer: signed out, `closed` sent.
    async fn close_by_itself(&self, grant: &str, why: ClosedWhy) {
        let Some(open) = self.state().grants.remove(grant) else {
            return;
        };
        self.sign_out(grant, open.session).await;
        self.send(
            None,
            VaultAnswer::Closed {
                grant: grant.to_owned(),
                why,
            },
        );
    }

    async fn revoke(&self, grant: &str) -> VaultAnswer {
        let Some(open) = self.state().grants.remove(grant) else {
            return refused(
                VaultRefusal::NoGrant,
                format!("no grant {grant} is open on {}", self.node),
            );
        };
        if let Some(watch) = open.watch {
            watch.abort();
        }
        self.sign_out(grant, open.session).await;
        VaultAnswer::Revoked {
            grant: grant.to_owned(),
        }
    }

    /// The node daemon stops: every grant signs out and its `closed` (`stopped`) is queued.
    pub async fn close_all(&self) {
        let open: Vec<(String, Open)> = std::mem::take(&mut self.state().grants)
            .into_iter()
            .collect();
        for (grant, open) in open {
            if let Some(watch) = open.watch {
                watch.abort();
            }
            self.sign_out(&grant, open.session).await;
            self.send(
                None,
                VaultAnswer::Closed {
                    grant,
                    why: ClosedWhy::Stopped,
                },
            );
        }
    }

    fn no_grant(&self, grant: &str) -> VaultAnswer {
        refused(
            VaultRefusal::NoGrant,
            format!("no grant {grant} is open on {}", self.node),
        )
    }

    async fn search(&self, grant: &str, query: &str) -> VaultAnswer {
        let Some(session) = self.session_of(grant) else {
            return self.no_grant(grant);
        };
        if query.trim().is_empty() {
            return refused(
                VaultRefusal::Invalid,
                "an empty query: give words of the item's title",
            );
        }
        let found = match session.as_ref() {
            Session::Op { account, token } => {
                onepassword::search(&self.clis, account, token, query).await
            }
            Session::Bw { token } => bitwarden::search(&self.clis, token, query).await,
        };
        match found {
            Ok(items) => VaultAnswer::Found { items },
            Err(why) => refused(
                VaultRefusal::Unavailable,
                format!("the search on {} failed: {why}", self.node),
            ),
        }
    }

    async fn resolve(&self, grant: &str, refs: &[String]) -> VaultAnswer {
        let Some(session) = self.session_of(grant) else {
            return self.no_grant(grant);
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
        let provider = match session.as_ref() {
            Session::Op { .. } => Provider::OnePassword,
            Session::Bw { .. } => Provider::Bitwarden,
        };
        if let Some(other) = refs.iter().find(|r| Provider::of_ref(r) != Some(provider)) {
            return refused(
                VaultRefusal::BadRef,
                format!(
                    "{other}: not a ref of the grant's provider, {}",
                    provider.as_str()
                ),
            );
        }
        let values = match session.as_ref() {
            Session::Op { account, token } => {
                onepassword::resolve(&self.clis, account, token, refs).await
            }
            Session::Bw { token } => bitwarden::resolve(&self.clis, token, refs).await,
        };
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
