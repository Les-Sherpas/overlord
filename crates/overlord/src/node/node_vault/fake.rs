#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Test doubles of the node vault: [`FakePlatform`] (scripted approvals and prompts, a stored password or none) and
//! [`FakeVaultWorld`], a scratch machine with the fake `op` and `bw` of `testdata/` on its `PATH`, a home, a node state
//! dir, a [`FakeClock`] and the fake CLIs' log. Shared by this module's tests and by `rpc::remote::fake_node`.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use overlord_core::Env;
use overlord_core::clock::FakeClock;
use overlord_node_proto::Body;
use overlord_node_proto::vault::{Authenticate, Provider};
use tokio::sync::{Notify, mpsc};

use super::cli::Tool;
use super::platform::{
    Approval, AskKind, Asked, HelperCapabilities, Pending, UnlockAnswer, VaultPlatform,
};
use super::secret::Secret;
use super::{NodeVault, VaultConfig, VaultMode};
use crate::node::session::Outgoing;
use crate::node::uplink::OutboxFull;

/// The fake `op`'s master password.
pub const OP_PASSWORD: &str = "op-master-Correct-Horse-7731";
/// The session token the fake `op` issues.
pub const OP_TOKEN: &str = "opsession-TOKEN-8a7f1c2e9b";
/// The fake `bw`'s master password.
pub const BW_PASSWORD: &str = "bw-master-Battery-Staple-4410";
/// The session token the fake `bw` issues.
pub const BW_TOKEN: &str = "bwsession-TOKEN-3c4d5e6f7a";
/// The two-step code the fake `bw` takes.
pub const BW_CODE: &str = "123456";
/// Every credential value the fake vaults hold: none may appear in a search answer, a log or an argv.
pub const FIXTURE_VALUES: [&str; 16] = [
    "octocat-op",
    "ghp_FAKEVALUE0000000000000000001",
    "ghe_FAKEVALUE000002",
    "AKIAFAKEVALUE0003",
    "aws-secret-FAKE-VALUE-42",
    "octocat-bw",
    "bw-pass-FAKE-VALUE-99",
    "JBSWY3DPEHPK3PXP",
    "bw-notes-FAKE-VALUE",
    "https://github.com/login",
    "bw-api-FAKE-VALUE-77",
    "aws-user-bw",
    "bw-aws-pass-FAKE-11",
    "aws-loup-secret-FAKE-55",
    "OTPSEEDFAKEVALUE7",
    "246810",
];
/// The fake CLIs' log variable.
pub const LOG_VAR: &str = "FAKE_VAULT_LOG";

/// The fake CLIs, linked from each world's `bin/` rather than written there: a script written by a test and run at
/// once can fail `ETXTBSY`, while another test thread's fork still holds the written file open.
const TESTDATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/node/node_vault/testdata");

/// What the next approval answers.
#[derive(Debug)]
pub enum FakeApproval {
    Approve,
    Deny,
    Cancel,
    TimeOut,
    Unavailable,
    /// Approve once `Notify` is notified: the approval waits on the user meanwhile.
    WaitFor(Arc<Notify>),
}

/// What the next helper `unlock` answers (Touch ID or the sheet, in the order they are asked).
#[derive(Debug)]
pub enum FakeUnlock {
    Password(String),
    /// Answer `Password` once `Notify` is notified: the user's finger is awaited meanwhile.
    WaitFor(Arc<Notify>, String),
    Cancel,
    TimeOut,
    Unavailable,
    Rekey,
    Fail,
}

/// What the next prompt answers.
#[derive(Debug)]
pub enum FakeAsk {
    Give(String),
    Cancel,
    TimeOut,
}

#[derive(Debug, Default)]
struct FakeState {
    unavailable: bool,
    /// What `capabilities` answers; none: no helper answers.
    capabilities: Option<HelperCapabilities>,
    unlocks: VecDeque<FakeUnlock>,
    approvals: VecDeque<FakeApproval>,
    asks: VecDeque<FakeAsk>,
    stored: BTreeMap<&'static str, String>,
    calls: Vec<String>,
}

/// A scripted [`VaultPlatform`]: approvals answer [`FakeApproval::Approve`] and prompts [`FakeAsk::Cancel`] unless
/// scripted otherwise; it records each call (never a secret).
#[derive(Debug, Default)]
pub struct FakePlatform {
    state: Mutex<FakeState>,
}

impl FakePlatform {
    pub fn new() -> Arc<FakePlatform> {
        Arc::new(FakePlatform::default())
    }

    fn state(&self) -> MutexGuard<'_, FakeState> {
        crate::locks::lock(&self.state)
    }

    /// No approval can be drawn: `check` says no.
    pub fn set_unavailable(&self) {
        self.state().unavailable = true;
    }

    pub fn then_approve(&self, answer: FakeApproval) {
        self.state().approvals.push_back(answer);
    }

    pub fn then_ask(&self, answer: FakeAsk) {
        self.state().asks.push_back(answer);
    }

    /// The next `unlock` (Touch ID or sheet) answers `answer`. With none scripted, Touch ID gives the held password
    /// (unavailable when none is held) and the sheet is cancelled.
    pub fn then_unlock(&self, answer: FakeUnlock) {
        self.state().unlocks.push_back(answer);
    }

    /// `capabilities` answers `capabilities` (none: no helper answers).
    pub fn set_capabilities(&self, capabilities: Option<HelperCapabilities>) {
        self.state().capabilities = capabilities;
    }

    /// Hold `password` as `provider`'s stored master password.
    pub fn hold(&self, provider: Provider, password: &str) {
        self.state()
            .stored
            .insert(provider.as_str(), password.to_owned());
    }

    pub fn stored(&self, provider: Provider) -> Option<String> {
        self.state().stored.get(provider.as_str()).cloned()
    }

    /// Each call: `check`, `approve <item>: <text>`, `ask <kind>: <title>`, `store <item>`, `capabilities`,
    /// `unlock <item>: <text>`, `sheet <item>: <text>`, `reseal <item>` (`reseal <item> keygen`).
    pub fn calls(&self) -> Vec<String> {
        self.state().calls.clone()
    }
}

impl VaultPlatform for FakePlatform {
    fn capabilities(&self) -> Pending<'_, Option<HelperCapabilities>> {
        let mut state = self.state();
        state.calls.push("capabilities".to_owned());
        Box::pin(std::future::ready(state.capabilities.clone()))
    }

    fn unlock<'a>(
        &'a self,
        provider: Provider,
        reason: &'a str,
        _: Duration,
        sheet: bool,
    ) -> Pending<'a, UnlockAnswer> {
        let next = {
            let mut state = self.state();
            let kind = if sheet { "sheet" } else { "unlock" };
            state
                .calls
                .push(format!("{kind} {}: {reason}", provider.as_str()));
            state.unlocks.pop_front()
        };
        Box::pin(async move {
            match next {
                None if sheet => UnlockAnswer::Cancelled,
                None => self
                    .stored(provider)
                    .map_or(UnlockAnswer::Unavailable, |held| {
                        UnlockAnswer::Password(Secret::new(held))
                    }),
                Some(FakeUnlock::Password(password)) => {
                    UnlockAnswer::Password(Secret::new(password))
                }
                Some(FakeUnlock::WaitFor(notify, password)) => {
                    notify.notified().await;
                    UnlockAnswer::Password(Secret::new(password))
                }
                Some(FakeUnlock::Cancel) => UnlockAnswer::Cancelled,
                Some(FakeUnlock::TimeOut) => UnlockAnswer::TimedOut,
                Some(FakeUnlock::Unavailable) => UnlockAnswer::Unavailable,
                Some(FakeUnlock::Rekey) => UnlockAnswer::Rekey,
                Some(FakeUnlock::Fail) => UnlockAnswer::Failed("age: plugin failed".to_owned()),
            }
        })
    }

    fn reseal<'a>(
        &'a self,
        provider: Provider,
        secret: &'a Secret,
        keygen: bool,
    ) -> Pending<'a, Result<(), String>> {
        let mut state = self.state();
        state.calls.push(format!(
            "reseal {}{}",
            provider.as_str(),
            if keygen { " keygen" } else { "" }
        ));
        state
            .stored
            .insert(provider.as_str(), secret.expose().to_owned());
        Box::pin(std::future::ready(Ok(())))
    }

    fn check(&self) -> Pending<'_, bool> {
        let mut state = self.state();
        state.calls.push("check".to_owned());
        Box::pin(std::future::ready(!state.unavailable))
    }

    fn approve<'a>(
        &'a self,
        reason: &'a str,
        _: Duration,
        provider: Provider,
    ) -> Pending<'a, Approval> {
        let next = {
            let mut state = self.state();
            state
                .calls
                .push(format!("approve {}: {reason}", provider.as_str()));
            state.approvals.pop_front().unwrap_or(FakeApproval::Approve)
        };
        Box::pin(async move {
            let approved = || Approval::Approved(self.stored(provider).map(Secret::new));
            match next {
                FakeApproval::Approve => approved(),
                FakeApproval::WaitFor(notify) => {
                    notify.notified().await;
                    approved()
                }
                FakeApproval::Deny => Approval::Denied,
                FakeApproval::Cancel => Approval::Cancelled,
                FakeApproval::TimeOut => Approval::TimedOut,
                FakeApproval::Unavailable => Approval::Unavailable,
            }
        })
    }

    fn ask<'a>(&'a self, title: &'a str, kind: AskKind, _: Duration) -> Pending<'a, Asked> {
        let mut state = self.state();
        state.calls.push(format!("ask {}: {title}", kind.as_str()));
        let answer = match state.asks.pop_front().unwrap_or(FakeAsk::Cancel) {
            FakeAsk::Give(text) => Asked::Given(Secret::new(text)),
            FakeAsk::Cancel => Asked::Cancelled,
            FakeAsk::TimeOut => Asked::TimedOut,
        };
        Box::pin(std::future::ready(answer))
    }

    fn store<'a>(
        &'a self,
        provider: Provider,
        secret: &'a Secret,
    ) -> Pending<'a, Result<(), String>> {
        let mut state = self.state();
        state.calls.push(format!("store {}", provider.as_str()));
        state
            .stored
            .insert(provider.as_str(), secret.expose().to_owned());
        Box::pin(std::future::ready(Ok(())))
    }
}

/// What the node sends the central, as a channel a test reads.
#[derive(Debug)]
pub struct Sent(pub mpsc::UnboundedSender<Body>);

impl Outgoing for Sent {
    fn send(&self, body: Body) -> Result<u64, OutboxFull> {
        let _ = self.0.send(body);
        Ok(0)
    }
}

/// A scratch machine for a node vault: the fake `op` and `bw` on its `PATH`, a home, a state dir, a clock and the
/// fake CLIs' log.
#[derive(Debug)]
pub struct FakeVaultWorld {
    pub dir: tempfile::TempDir,
    pub platform: Arc<FakePlatform>,
    pub clock: FakeClock,
}

impl Default for FakeVaultWorld {
    fn default() -> Self {
        FakeVaultWorld::new()
    }
}

impl FakeVaultWorld {
    /// Both fake CLIs installed; the platform approves, holding no password.
    pub fn new() -> FakeVaultWorld {
        let dir = tempfile::tempdir().unwrap();
        for sub in ["bin", "home", "tmp", "state"] {
            std::fs::create_dir_all(dir.path().join(sub)).unwrap();
        }
        for name in ["op", "bw"] {
            std::os::unix::fs::symlink(
                std::path::Path::new(TESTDATA).join(name),
                dir.path().join("bin").join(name),
            )
            .unwrap();
        }
        std::fs::write(dir.path().join("log"), "").unwrap();
        FakeVaultWorld {
            dir,
            platform: FakePlatform::new(),
            clock: FakeClock::new(1_000_000.0),
        }
    }

    /// Without `tool`'s CLI on the `PATH`.
    pub fn without(self, tool: Tool) -> FakeVaultWorld {
        std::fs::remove_file(self.dir.path().join("bin").join(tool.program())).unwrap();
        self
    }

    pub fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    /// 1Password drops the fake `op`'s session, as it does after 30 idle minutes: the node's token stays, and every
    /// call in it but `whoami` says "You are not currently signed in".
    pub fn sign_op_out(&self) {
        std::fs::remove_file(self.home().join(".fake-op/session")).unwrap();
    }

    /// The node's environment: the fake CLIs first on `PATH`, then the system's tools the scripts use.
    pub fn env(&self) -> Env {
        Env::empty()
            .with(
                "PATH",
                format!("{}:/usr/bin:/bin", self.dir.path().join("bin").display()),
            )
            .with("HOME", self.home().to_string_lossy())
            .with("TMPDIR", self.dir.path().join("tmp").to_string_lossy())
    }

    pub fn config(&self) -> VaultConfig {
        VaultConfig {
            env: self.env(),
            dir: self.dir.path().join("state").join("vault"),
            node: "laptop".to_owned(),
            extra_env: vec![(
                LOG_VAR.to_owned(),
                self.dir.path().join("log").to_string_lossy().into_owned(),
            )],
            mode: VaultMode::Grants,
            blacklist: None,
        }
    }

    /// The vault node's blacklist file on this machine (absent until a test writes it).
    pub fn blacklist(&self) -> PathBuf {
        self.dir.path().join("blacklist.toml")
    }

    /// A vault node (`--vault-only`) on this machine opening windows `how`, sending on `uplink`. A biometric one's
    /// helper reports Touch ID and both providers sealed unless the test set its capabilities.
    pub fn vault_node(&self, how: Authenticate, uplink: Arc<dyn Outgoing>) -> Arc<NodeVault> {
        if how == Authenticate::Biometric && self.platform.state().capabilities.is_none() {
            self.platform.set_capabilities(Some(HelperCapabilities {
                biometric: true,
                sealed: Provider::ALL.to_vec(),
            }));
        }
        let platform: Arc<dyn VaultPlatform> = self.platform.clone();
        NodeVault::new(
            VaultConfig {
                mode: VaultMode::Windows(how),
                blacklist: Some(self.blacklist()),
                ..self.config()
            },
            platform,
            uplink,
            Arc::new(self.clock.clone()),
        )
    }

    /// A node vault on this machine, sending on `uplink`.
    pub fn vault(&self, uplink: Arc<dyn Outgoing>) -> Arc<NodeVault> {
        let platform: Arc<dyn VaultPlatform> = self.platform.clone();
        NodeVault::new(
            self.config(),
            platform,
            uplink,
            Arc::new(self.clock.clone()),
        )
    }

    /// The fake CLIs' log: one line per call, `op <argv> | env: <names>`.
    pub fn log(&self) -> String {
        std::fs::read_to_string(self.dir.path().join("log")).unwrap()
    }
}
