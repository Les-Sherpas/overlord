#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Test doubles of the node vault: [`FakePlatform`] (scripted unlocks and prompts, a sealed password or none) and
//! [`FakeVaultWorld`], a scratch machine with the fake `op` and `bw` of `testdata/` on its `PATH`, a home, a node state
//! dir, a [`FakeClock`] and the fake CLIs' log. Shared by this module's tests and by `rpc::remote::fake_node`.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use overlord_core::Env;
use overlord_core::clock::FakeClock;
use overlord_node_proto::Body;
use overlord_node_proto::host_exec::{HostExecAnswer, HostExecRefusal};
use overlord_node_proto::vault::{Authenticate, Provider};
use tokio::sync::{Notify, mpsc};

use super::cli::Tool;
use super::host_exec::HostExecRequest;
use super::platform::{
    Approval, AskKind, Asked, HelperCapabilities, PasteField, Pasted, Pending, ProbeBusy,
    UnlockAnswer, VaultPlatform,
};
use super::secret::Secret;
use super::{NodeVault, VaultConfig};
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
}

#[derive(Debug, Default)]
struct FakeState {
    /// What `capabilities` answers; none: no helper answers.
    capabilities: Option<HelperCapabilities>,
    probe_busy: bool,
    unlocks: VecDeque<FakeUnlock>,
    asks: VecDeque<FakeAsk>,
    /// What the next create approvals answer, in order; none scripted: denied.
    approvals: VecDeque<Approval>,
    /// What the next paste prompts answer, in order (one value a field); none scripted: cancelled.
    pastes: VecDeque<Option<Vec<String>>>,
    stored: BTreeMap<&'static str, String>,
    /// What the next `host-exec`s answer, in order; none scripted: `unavailable`.
    host_execs: VecDeque<HostExecAnswer>,
    calls: Vec<String>,
}

/// A scripted [`VaultPlatform`]: prompts answer [`FakeAsk::Cancel`] unless scripted otherwise; it records each call
/// (never a secret).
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

    pub fn then_ask(&self, answer: FakeAsk) {
        self.state().asks.push_back(answer);
    }

    /// The next create approval answers `answer`.
    pub fn then_approve(&self, answer: Approval) {
        self.state().approvals.push_back(answer);
    }

    /// The next paste prompt gives `values` (one a field, in order); none: the user cancels it.
    pub fn then_paste(&self, values: Option<&[&str]>) {
        self.state()
            .pastes
            .push_back(values.map(|v| v.iter().map(|s| (*s).to_owned()).collect()));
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

    pub fn set_probe_busy(&self, busy: bool) {
        self.state().probe_busy = busy;
    }

    /// Hold `password` as `provider`'s sealed master password.
    pub fn hold(&self, provider: Provider, password: &str) {
        self.state()
            .stored
            .insert(provider.as_str(), password.to_owned());
    }

    /// The next `host-exec` answers `answer`.
    pub fn then_host_exec(&self, answer: HostExecAnswer) {
        self.state().host_execs.push_back(answer);
    }

    pub fn stored(&self, provider: Provider) -> Option<String> {
        self.state().stored.get(provider.as_str()).cloned()
    }

    /// Each call: `ask <kind>: <title>`, `capabilities`, `unlock <item>: <text>`, `sheet <item>: <text>`,
    /// `reseal <item>` (`reseal <item> keygen`), `approve-create: <text>`, `paste <title>: <label>[ hidden], …`,
    /// `host-exec <args…>` (the helper's arguments, then `--`, then the command's argv), `host-exec-lock`.
    pub fn calls(&self) -> Vec<String> {
        self.state().calls.clone()
    }
}

impl VaultPlatform for FakePlatform {
    fn capabilities(&self) -> Pending<'_, Result<Option<HelperCapabilities>, ProbeBusy>> {
        let mut state = self.state();
        state.calls.push("capabilities".to_owned());
        let reply = if state.probe_busy {
            Err(ProbeBusy)
        } else {
            Ok(state.capabilities.clone())
        };
        Box::pin(std::future::ready(reply))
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

    fn ask<'a>(&'a self, title: &'a str, kind: AskKind, _: Duration) -> Pending<'a, Asked> {
        let mut state = self.state();
        state.calls.push(format!("ask {}: {title}", kind.as_str()));
        let answer = match state.asks.pop_front().unwrap_or(FakeAsk::Cancel) {
            FakeAsk::Give(text) => Asked::Given(Secret::new(text)),
            FakeAsk::Cancel => Asked::Cancelled,
        };
        Box::pin(std::future::ready(answer))
    }

    fn approve_create<'a>(&'a self, text: &'a str, _: Duration) -> Pending<'a, Approval> {
        let mut state = self.state();
        state.calls.push(format!("approve-create: {text}"));
        let answer = state.approvals.pop_front().unwrap_or(Approval::Denied);
        Box::pin(std::future::ready(answer))
    }

    fn paste<'a>(
        &'a self,
        title: &'a str,
        _: &'a str,
        fields: &'a [PasteField],
        _: Duration,
    ) -> Pending<'a, Pasted> {
        let mut state = self.state();
        let labels: Vec<String> = fields
            .iter()
            .map(|f| {
                if f.hidden {
                    format!("{} hidden", f.label)
                } else {
                    f.label.clone()
                }
            })
            .collect();
        state
            .calls
            .push(format!("paste {title}: {}", labels.join(", ")));
        let answer = match state.pastes.pop_front().flatten() {
            Some(values) => Pasted::Given(values.into_iter().map(Secret::new).collect()),
            None => Pasted::Cancelled,
        };
        Box::pin(std::future::ready(answer))
    }

    fn host_exec<'a>(&'a self, request: HostExecRequest<'a>) -> Pending<'a, HostExecAnswer> {
        let mut state = self.state();
        let mut call = request.args();
        call.push("--".to_owned());
        call.extend(request.argv.iter().cloned());
        state.calls.push(call.join(" "));
        let answer = state
            .host_execs
            .pop_front()
            .unwrap_or(HostExecAnswer::Refused {
                code: HostExecRefusal::Unavailable,
                mode: None,
                detail: "no host-exec scripted".to_owned(),
            });
        Box::pin(std::future::ready(answer))
    }

    fn host_exec_lock(&self) -> Pending<'_, HostExecAnswer> {
        self.state().calls.push("host-exec-lock".to_owned());
        Box::pin(std::future::ready(HostExecAnswer::Locked))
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
    /// Both fake CLIs installed; the platform holds no sealed password.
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

    /// A biometric vault node's config on this machine, with no blacklist.
    pub fn config(&self) -> VaultConfig {
        VaultConfig {
            env: self.env(),
            dir: self.dir.path().join("state").join("vault"),
            node: "laptop".to_owned(),
            extra_env: vec![(
                LOG_VAR.to_owned(),
                self.dir.path().join("log").to_string_lossy().into_owned(),
            )],
            authenticate: Authenticate::Biometric,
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
                create: true,
                ..HelperCapabilities::default()
            }));
        }
        let platform: Arc<dyn VaultPlatform> = self.platform.clone();
        NodeVault::new(
            VaultConfig {
                authenticate: how,
                blacklist: Some(self.blacklist()),
                ..self.config()
            },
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
