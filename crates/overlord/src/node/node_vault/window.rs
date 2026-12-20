//! The unlock window's state machine (design art-kteplztg §5), one slot per provider on a vault node:
//!
//! - closed (no slot) → unlocking, on an `unlock` ([`Windows::begin`] answers [`Begin::Lead`]) or an SSH login
//!   ([`Windows::begin_ssh`]);
//! - unlocking: one prompt per provider; a second `unlock` meanwhile joins it ([`Begin::Join`]) and gets the same
//!   outcome. It becomes open on success ([`Windows::opened`]), closed again on failure ([`Windows::failed`]);
//! - open: an `unlock` gets it unchanged, no prompt ([`Begin::Open`]); an SSH login is refused, the window open
//!   already. It closes on its deadline, a `lock`, a failed keepalive or the node stopping ([`Windows::close`]).
//!
//! A `lock` while unlocking closes the slot at once: the unlock that finishes later finds another epoch, and its
//! caller signs the session it opened out ([`Windows::opened`] gives it back). Generic over the signed-in session `S`
//! and what a joiner receives `T`, so the transitions are tested alone; [`super::NodeVault`] holds one.

use std::collections::BTreeMap;

use overlord_node_proto::vault::{Provider, WindowInfo};
use tokio::sync::oneshot;

/// An open window: its facts, the vault session it reads through, which unlock opened it, and its timer.
#[derive(Debug)]
pub struct Opened<S> {
    pub info: WindowInfo,
    pub session: S,
    pub epoch: u64,
    pub watch: Option<tokio::task::AbortHandle>,
}

#[derive(Debug)]
enum Slot<S, T> {
    Unlocking {
        epoch: u64,
        joiners: Vec<oneshot::Sender<T>>,
    },
    Open(Opened<S>),
}

/// What an `unlock` does now.
#[derive(Debug)]
pub enum Begin<T> {
    /// The window is open: answer it, no prompt.
    Open(WindowInfo),
    /// An unlock is under way: wait for its outcome.
    Join(oneshot::Receiver<T>),
    /// Nothing is under way: prompt, sign in, then [`Windows::opened`] or [`Windows::failed`] with this epoch.
    Lead(u64),
}

/// Why an SSH login cannot open a window now.
#[derive(Debug, Clone, PartialEq)]
pub enum SshRefused {
    /// An unlock of the provider is under way.
    Busy,
    /// The window is open until this time (epoch seconds).
    AlreadyOpen(f64),
}

/// What closing a slot took out of it.
#[derive(Debug)]
pub struct Closed<S, T> {
    /// The open window, its session still to sign out and its timer to stop.
    pub opened: Option<Opened<S>>,
    /// The callers waiting on an unlock that closed under them.
    pub joiners: Vec<oneshot::Sender<T>>,
}

/// The windows of one vault node, by provider.
#[derive(Debug)]
pub struct Windows<S, T> {
    slots: BTreeMap<Provider, Slot<S, T>>,
    next_epoch: u64,
}

impl<S, T> Default for Windows<S, T> {
    fn default() -> Self {
        Windows {
            slots: BTreeMap::new(),
            next_epoch: 1,
        }
    }
}

impl<S, T> Windows<S, T> {
    fn lead(&mut self, provider: Provider) -> u64 {
        let epoch = self.next_epoch;
        self.next_epoch += 1;
        self.slots.insert(
            provider,
            Slot::Unlocking {
                epoch,
                joiners: Vec::new(),
            },
        );
        epoch
    }

    /// An `unlock` of `provider`: answer the open window, join the unlock under way, or lead a new one.
    pub fn begin(&mut self, provider: Provider) -> Begin<T> {
        match self.slots.get_mut(&provider) {
            Some(Slot::Open(opened)) => Begin::Open(opened.info.clone()),
            Some(Slot::Unlocking { joiners, .. }) => {
                let (tx, rx) = oneshot::channel();
                joiners.push(tx);
                Begin::Join(rx)
            }
            None => Begin::Lead(self.lead(provider)),
        }
    }

    /// An SSH login for `provider`: it leads a new unlock only when the slot is closed.
    pub fn begin_ssh(&mut self, provider: Provider) -> Result<u64, SshRefused> {
        match self.slots.get(&provider) {
            Some(Slot::Open(opened)) => Err(SshRefused::AlreadyOpen(opened.info.until_ts)),
            Some(Slot::Unlocking { .. }) => Err(SshRefused::Busy),
            None => Ok(self.lead(provider)),
        }
    }

    fn take_unlocking(
        &mut self,
        provider: Provider,
        epoch: u64,
    ) -> Option<Vec<oneshot::Sender<T>>> {
        match self.slots.get(&provider) {
            Some(Slot::Unlocking { epoch: of, .. }) if *of == epoch => {}
            _ => return None,
        }
        match self.slots.remove(&provider) {
            Some(Slot::Unlocking { joiners, .. }) => Some(joiners),
            _ => None,
        }
    }

    /// The unlock `epoch` of the window's provider signed in: the window is open, and the joiners to answer are
    /// returned. Err gives `opened` back when the slot is no longer that unlock's (a `lock` closed it meanwhile).
    pub fn opened(&mut self, opened: Opened<S>) -> Result<Vec<oneshot::Sender<T>>, Opened<S>> {
        let provider = opened.info.provider;
        match self.take_unlocking(provider, opened.epoch) {
            Some(joiners) => {
                self.slots.insert(provider, Slot::Open(opened));
                Ok(joiners)
            }
            None => Err(opened),
        }
    }

    /// The unlock `epoch` of `provider` failed: the slot is closed again, and its joiners are returned (none when a
    /// `lock` closed it meanwhile).
    pub fn failed(&mut self, provider: Provider, epoch: u64) -> Vec<oneshot::Sender<T>> {
        self.take_unlocking(provider, epoch).unwrap_or_default()
    }

    /// Close `provider`'s slot, whatever it holds.
    pub fn close(&mut self, provider: Provider) -> Closed<S, T> {
        match self.slots.remove(&provider) {
            Some(Slot::Open(opened)) => Closed {
                opened: Some(opened),
                joiners: Vec::new(),
            },
            Some(Slot::Unlocking { joiners, .. }) => Closed {
                opened: None,
                joiners,
            },
            None => Closed {
                opened: None,
                joiners: Vec::new(),
            },
        }
    }

    /// Close `provider`'s window only when it is the one `epoch` opened: its timer closing it must not close a newer
    /// one.
    pub fn close_epoch(&mut self, provider: Provider, epoch: u64) -> Option<Opened<S>> {
        match self.slots.get(&provider) {
            Some(Slot::Open(opened)) if opened.epoch == epoch => {}
            _ => return None,
        }
        self.close(provider).opened
    }

    /// The open window of `provider`.
    pub fn open(&self, provider: Provider) -> Option<&Opened<S>> {
        match self.slots.get(&provider) {
            Some(Slot::Open(opened)) => Some(opened),
            _ => None,
        }
    }

    pub fn open_mut(&mut self, provider: Provider) -> Option<&mut Opened<S>> {
        match self.slots.get_mut(&provider) {
            Some(Slot::Open(opened)) => Some(opened),
            _ => None,
        }
    }

    /// Every open window's facts, in provider order.
    pub fn infos(&self) -> Vec<WindowInfo> {
        self.slots
            .values()
            .filter_map(|slot| match slot {
                Slot::Open(opened) => Some(opened.info.clone()),
                Slot::Unlocking { .. } => None,
            })
            .collect()
    }

    /// Take every slot out: the node stops.
    pub fn take_all(&mut self) -> Vec<Closed<S, T>> {
        let providers: Vec<Provider> = self.slots.keys().copied().collect();
        providers.into_iter().map(|p| self.close(p)).collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use overlord_node_proto::vault::{Provider, Via, WindowInfo};

    use super::{Begin, Opened, SshRefused, Windows};

    const P: Provider = Provider::OnePassword;

    fn opened(epoch: u64, until_ts: f64) -> Opened<&'static str> {
        Opened {
            info: WindowInfo {
                provider: P,
                via: Via::Biometric,
                opened_by: Some("Ann".to_owned()),
                reason: Some("deploy".to_owned()),
                opened_ts: 0.0,
                until_ts,
            },
            session: "token",
            epoch,
            watch: None,
        }
    }

    fn lead(windows: &mut Windows<&'static str, u32>) -> u64 {
        match windows.begin(P) {
            Begin::Lead(epoch) => epoch,
            other => panic!("not a lead: {other:?}"),
        }
    }

    #[test]
    fn concurrent_unlocks_share_one_prompt_and_its_outcome() {
        let mut windows = Windows::<&str, u32>::default();
        let epoch = lead(&mut windows);
        let Begin::Join(mut joined) = windows.begin(P) else {
            panic!("the second unlock did not join")
        };
        assert!(matches!(windows.begin_ssh(P), Err(SshRefused::Busy)));
        let joiners = windows.opened(opened(epoch, 100.0)).unwrap();
        assert_eq!(joiners.len(), 1);
        for joiner in joiners {
            joiner.send(7).unwrap();
        }
        assert_eq!(joined.try_recv().unwrap(), 7);
    }

    #[test]
    fn an_unlock_while_open_returns_the_window_without_a_prompt() {
        let mut windows = Windows::<&str, u32>::default();
        let epoch = lead(&mut windows);
        windows.opened(opened(epoch, 100.0)).unwrap();
        match windows.begin(P) {
            Begin::Open(info) => assert_eq!(info.until_ts, 100.0),
            other => panic!("not the open window: {other:?}"),
        }
        assert_eq!(windows.begin_ssh(P), Err(SshRefused::AlreadyOpen(100.0)));
        assert_eq!(windows.infos().len(), 1);
    }

    #[test]
    fn a_failed_unlock_closes_the_slot_and_hands_back_its_joiners() {
        let mut windows = Windows::<&str, u32>::default();
        let epoch = lead(&mut windows);
        let Begin::Join(_rx) = windows.begin(P) else {
            panic!("no join")
        };
        assert_eq!(windows.failed(P, epoch).len(), 1);
        assert_eq!(windows.infos(), Vec::new());
        assert!(matches!(windows.begin(P), Begin::Lead(_)));
    }

    #[test]
    fn a_lock_while_unlocking_wins_over_the_unlock_that_finishes_later() {
        let mut windows = Windows::<&str, u32>::default();
        let epoch = lead(&mut windows);
        let Begin::Join(_rx) = windows.begin(P) else {
            panic!("no join")
        };
        let closed = windows.close(P);
        assert!(closed.opened.is_none());
        assert_eq!(closed.joiners.len(), 1);
        let back = windows.opened(opened(epoch, 100.0)).unwrap_err();
        assert_eq!(
            back.session, "token",
            "the late session is handed back to sign out"
        );
        assert_eq!(windows.infos(), Vec::new());
        assert!(windows.failed(P, epoch).is_empty());
    }

    #[test]
    fn an_old_window_s_timer_never_closes_a_newer_one() {
        let mut windows = Windows::<&str, u32>::default();
        let first = lead(&mut windows);
        windows.opened(opened(first, 100.0)).unwrap();
        assert!(windows.close(P).opened.is_some());
        let second = lead(&mut windows);
        windows.opened(opened(second, 200.0)).unwrap();
        assert!(windows.close_epoch(P, first).is_none());
        assert_eq!(windows.close_epoch(P, second).unwrap().info.until_ts, 200.0);
        assert!(windows.take_all().iter().all(|c| c.opened.is_none()));
    }
}
