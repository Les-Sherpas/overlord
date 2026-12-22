//! A vault node's vault (`overlord daemon --node <central> --vault-only`, design art-kteplztg): the central's `vault`
//! calls run here, in the node daemon, each in its own task, each answered by one `vault_result` on the uplink. The
//! windows themselves, `unlock`, `lock`, `find` and `read`, are [`unlock`]'s.
//!
//! What the node can open is probed at start and every [`PROBE_EVERY`] ([`NodeVault::run_probes`]): the CLI on the
//! daemon's `PATH`, its account, and whether it can unlock (the Mac helper's `capabilities` on a biometric vault node);
//! the node's `load` carries it ([`NodeVault::facts`]). The master password and the vault session token never leave
//! this process but for the `op`/`bw` children's stdin or environment; timers run on the [`Clock`].

pub mod bitwarden;
pub mod blacklist;
pub mod cli;
mod create;
pub mod host_exec;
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

use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use overlord_core::{Clock, Env};
use overlord_node_proto::Body;
use overlord_node_proto::host_exec::{
    CAPABILITY_HOST_EXEC, HostExecAnswer, HostExecBody, HostExecCall, HostExecMode,
    HostExecRefusal, HostExecResultBody, host_exec_problem,
};
use overlord_node_proto::vault::{
    Authenticate, CAPABILITY_CREATE, CAPABILITY_UNLOCK, PROMPT_WITHIN_S, Provider, VaultAnswer,
    VaultBody, VaultCall, VaultRefusal, VaultResultBody, WindowInfo,
};

use self::bitwarden::BwAccount;
use self::blacklist::{Blacklist, Loaded};
use self::cli::{Clis, Tool};
use self::onepassword::OpFailed;
use self::platform::VaultPlatform;
use self::secret::Secret;
use super::session::Outgoing;

/// How often the node probes what it can open.
pub const PROBE_EVERY: Duration = Duration::from_mins(5);
/// A provider operation can outlast a probe; re-read its state without waiting for the normal interval.
const PROBE_BUSY_RETRY: Duration = Duration::from_secs(2);
/// How often an open 1Password window runs its keepalive ([`onepassword::keepalive`]): 1Password drops a session
/// after 30 idle minutes.
pub const KEEPALIVE_EVERY: Duration = Duration::from_mins(10);
/// The longest reason an unlock takes, in characters.
pub const REASON_MAX_CHARS: usize = 200;
/// The most of the reason the Mac shows, in characters, `…` included: the window keeps it whole.
pub const REASON_SHOWN_CHARS: usize = 60;
/// The longest session name an unlock takes, in characters.
pub const SESSION_MAX_CHARS: usize = 100;
/// How long the user has to answer a two-step code prompt.
#[allow(
    clippy::as_conversions,
    reason = "a u32 widens to u64 losslessly; `u64::from` is not const"
)]
pub const PROMPT_WITHIN: Duration = Duration::from_secs(PROMPT_WITHIN_S as u64);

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
    /// How the vault node opens a window: Touch ID through the Mac's helper, or an SSH login on its machine.
    pub authenticate: Authenticate,
    /// A vault node's blacklist file ([`blacklist`]); none: an empty list.
    pub blacklist: Option<PathBuf>,
}

/// The account of each provider the last probe found usable, whether an unlock can be drawn, the Mac's
/// `host-exec` floor (none: no helper, or a helper without `host-exec`), and whether the Mac's helper draws a create's
/// approval.
#[derive(Debug, Clone, Default)]
struct Probed {
    op: Option<String>,
    bw: Option<BwAccount>,
    unlockable: bool,
    host_exec: Option<HostExecMode>,
    create: bool,
}

impl Probed {
    fn account_of(&self, provider: Provider) -> Option<Account> {
        match provider {
            Provider::OnePassword => self.op.clone().map(Account::Op),
            Provider::Bitwarden => self.bw.clone().map(Account::Bw),
        }
    }

    /// The account a window of `provider` signs in to, when the node can unlock it.
    fn window_account(&self, provider: Provider) -> Option<Account> {
        self.unlockable.then(|| self.account_of(provider)).flatten()
    }

    /// Whether the node creates items: a 1Password window it can open, and a Mac's helper that draws the approval.
    fn creatable(&self) -> bool {
        self.create && self.window_account(Provider::OnePassword).is_some()
    }
}

/// What the node's `load` carries of its vault: no secret in any of it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NodeVaultFacts {
    /// `vault:<provider>`, `vault-unlock`, `authenticate:<how>`, `vault-create` and `host-exec`.
    pub capabilities: Vec<String>,
    pub windows: Vec<WindowInfo>,
}

/// The account a window signs in to.
#[derive(Debug, Clone)]
enum Account {
    /// A 1Password user uuid.
    Op(String),
    Bw(BwAccount),
}

/// A signed-in vault: its token, held in this process only, for one window.
#[derive(Debug)]
enum VaultSession {
    Op { account: String, token: Secret },
    Bw { token: Secret },
}

#[derive(Debug, Default)]
struct State {
    probed: Probed,
    /// Presentation only. Operations use `probed`, which is cleared on contention until a definitive probe.
    advertised_during_contention: Option<Probed>,
    /// The windows, by provider.
    windows: window::Windows<Arc<VaultSession>, VaultAnswer>,
}

/// The vault node's vault: its probe, its open windows and the answers to the central's `vault` calls.
pub struct NodeVault {
    clis: Clis,
    platform: Arc<dyn VaultPlatform>,
    uplink: Arc<dyn Outgoing>,
    clock: Arc<dyn Clock>,
    node: String,
    authenticate: Authenticate,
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

/// `text` as the Mac shows words the central wrote: each control or bidirectional formatting character (a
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
            authenticate: config.authenticate,
            blacklist,
            state: Mutex::new(State::default()),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        crate::locks::lock(&self.state)
    }

    /// What the node's `load` carries: the capabilities of the last probe (`vault:1password`, `vault:bitwarden`; with
    /// at least one, `vault-unlock` and `authenticate:<how>`; [`CAPABILITY_CREATE`] when it can open a 1Password window
    /// and its Mac's helper draws a create's approval; [`CAPABILITY_HOST_EXEC`] when its Mac's helper runs `host-exec`
    /// and the Mac's floor is not `off`) and the open windows. No secret in any.
    pub fn facts(&self) -> NodeVaultFacts {
        let state = self.state();
        let advertised = state
            .advertised_during_contention
            .as_ref()
            .unwrap_or(&state.probed);
        let mut capabilities: Vec<String> = Provider::ALL
            .into_iter()
            .filter(|p| advertised.window_account(*p).is_some())
            .map(Provider::capability)
            .collect();
        if !capabilities.is_empty() {
            capabilities.push(CAPABILITY_UNLOCK.to_owned());
            capabilities.push(self.authenticate.capability());
        }
        if advertised.creatable() {
            capabilities.push(CAPABILITY_CREATE.to_owned());
        }
        if advertised
            .host_exec
            .is_some_and(|floor| floor != HostExecMode::Off)
        {
            capabilities.push(CAPABILITY_HOST_EXEC.to_owned());
        }
        NodeVaultFacts {
            capabilities,
            windows: state.windows.infos(),
        }
    }

    /// Probe now what the node can open: each CLI and its account, whether it can unlock (the helper's
    /// `capabilities` answer on a biometric vault node; always on an SSH one), and the Mac's `host-exec` floor (none on
    /// an SSH one, which has no Mac helper).
    pub async fn probe(&self) {
        let (host_exec, create) = match self.authenticate {
            Authenticate::Biometric => match self.platform.capabilities().await {
                Ok(Some(caps)) => (Some(caps.host_exec), caps.create),
                Ok(None) => {
                    // Without a helper no biometric operation is available. Revoke before any
                    // account lookup can delay that decision.
                    let mut state = self.state();
                    state.probed = Probed::default();
                    state.advertised_during_contention = None;
                    return;
                }
                Err(_) => {
                    let mut state = self.state();
                    if state.advertised_during_contention.is_none() {
                        state.advertised_during_contention =
                            Some(std::mem::take(&mut state.probed));
                    }
                    return;
                }
            },
            Authenticate::Ssh => (None, false),
        };
        let op = if self.clis.find(Tool::Op).is_some() {
            onepassword::account(&self.clis)
                .await
                .map_err(|why| tracing::info!("node vault: no 1Password window: {why}"))
                .ok()
        } else {
            None
        };
        let bw = if self.clis.find(Tool::Bw).is_some() {
            bitwarden::account(&self.clis)
                .await
                .map_err(|why| tracing::info!("node vault: no Bitwarden window: {why}"))
                .ok()
        } else {
            None
        };
        let mut state = self.state();
        state.probed = Probed {
            op,
            bw,
            unlockable: true,
            host_exec,
            create,
        };
        state.advertised_during_contention = None;
    }

    /// Probe now and every [`PROBE_EVERY`], for ever: the node daemon spawns it.
    pub async fn run_probes(self: Arc<Self>) {
        loop {
            self.probe().await;
            let delay = if self.state().advertised_during_contention.is_some() {
                PROBE_BUSY_RETRY
            } else {
                PROBE_EVERY
            };
            self.clock.sleep(delay).await;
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

    /// Answer a `host_exec` in a task of its own: its `host_exec_result` goes on the uplink. The command and how it
    /// ended are logged; its output never is.
    pub fn handle_host_exec(self: &Arc<Self>, body: HostExecBody) {
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let answer = this.host_exec(&body.call).await;
            let outcome = match &answer {
                HostExecAnswer::Ran {
                    mode, exit_code, ..
                } => format!("ran under {}, exit {exit_code}", mode.as_str()),
                HostExecAnswer::Locked => "locked".to_owned(),
                HostExecAnswer::Refused { code, detail, .. } => {
                    format!("refused {}: {detail}", code.as_str())
                }
            };
            match &body.call {
                HostExecCall::Run { argv, who, .. } => {
                    tracing::info!(
                        "node host-exec {}: {who} ran {argv:?}: {outcome}",
                        body.request
                    );
                }
                HostExecCall::Lock { who } => {
                    tracing::info!("node host-exec {}: {who} locked: {outcome}", body.request);
                }
            }
            let result = Body::HostExecResult(HostExecResultBody {
                request: body.request,
                answer,
            });
            if let Err(full) = this.uplink.send(result) {
                tracing::warn!("node host-exec: a host_exec_result is dropped: {full}");
            }
        });
    }

    /// The answer to `call`: refused before the helper is asked for a command [`host_exec_problem`] names, an `off`
    /// mode (the central sends none) and a node whose Mac's helper reports no `host-exec`.
    pub async fn host_exec(&self, call: &HostExecCall) -> HostExecAnswer {
        let refused = |code, detail: String| HostExecAnswer::Refused {
            code,
            mode: None,
            detail,
        };
        let (floor, probing) = {
            let state = self.state();
            (
                state.probed.host_exec,
                state.advertised_during_contention.is_some(),
            )
        };
        match call {
            HostExecCall::Lock { .. } => self.platform.host_exec_lock().await,
            HostExecCall::Run {
                argv,
                cwd,
                timeout_s,
                mode,
                who,
            } => {
                if let Some(problem) = host_exec_problem(argv, cwd.as_deref(), *timeout_s) {
                    return refused(HostExecRefusal::Invalid, problem);
                }
                if *mode == HostExecMode::Off {
                    return refused(
                        HostExecRefusal::Off,
                        "the central's nodes.host-exec is off: it runs no command".to_owned(),
                    );
                }
                match floor {
                    None if probing => {
                        return refused(
                            HostExecRefusal::Unavailable,
                            format!(
                                "{}'s Mac vault is busy; retry after its capability probe",
                                self.node
                            ),
                        );
                    }
                    None => {
                        return refused(
                            HostExecRefusal::Unavailable,
                            format!(
                                "{} has no Mac helper that runs host-exec (its last probe found none): run \
                                 `overlord-mac-node pull` and `up` on the Mac with a release that has it",
                                self.node
                            ),
                        );
                    }
                    Some(HostExecMode::Off) => {
                        return HostExecAnswer::Refused {
                            code: HostExecRefusal::Off,
                            mode: Some(HostExecMode::Off),
                            detail: format!(
                                "the Mac {} sets OVERLORD_MAC_HOST_EXEC=off in ~/.config/overlord-mac-node/config: \
                                 it runs no command",
                                self.node
                            ),
                        };
                    }
                    Some(_) => {}
                }
                self.platform
                    .host_exec(host_exec::HostExecRequest {
                        argv,
                        cwd: cwd.as_deref(),
                        timeout_s: *timeout_s,
                        mode: *mode,
                        who,
                    })
                    .await
            }
        }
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
            VaultCall::Create {
                provider,
                vault,
                title,
                category,
                fields,
                tags,
                session,
                tickets,
            } => {
                self.create(create::Request {
                    provider,
                    vault,
                    title,
                    category,
                    fields,
                    tags,
                    session,
                    tickets,
                })
                .await
            }
            VaultCall::Grant { .. }
            | VaultCall::Search { .. }
            | VaultCall::Resolve { .. }
            | VaultCall::Revoke { .. } => refused(
                VaultRefusal::Unavailable,
                "grants are gone (vault cutover): unlock_vault opens a window",
            ),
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
                    PROMPT_WITHIN,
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
                        format!("no two-step code typed within {PROMPT_WITHIN_S} s"),
                    )),
                }
            }
        }
    }

    /// Sign `vault_session` out, `what` naming it in the log: its token is dropped with it.
    async fn sign_out(&self, what: &str, vault_session: Arc<VaultSession>) {
        let done = match vault_session.as_ref() {
            VaultSession::Op { account, token } => {
                onepassword::close(&self.clis, account, token).await
            }
            VaultSession::Bw { token } => bitwarden::close(&self.clis, token).await,
        };
        if let Err(why) = done {
            tracing::warn!("node vault: the {what} window did not sign out: {why}");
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
