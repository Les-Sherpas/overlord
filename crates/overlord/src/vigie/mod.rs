//! Vigie, the to-do service, as overlordd reaches it: Vigie is the only store of to-dos, and everything here is inert
//! while `vigie.enabled` is off. The settings ([`config`]), the HTTP client ([`client`]) and the helper every forwarded
//! route goes through ([`forward`]), the settings page's rows merged with Vigie's ([`merge`]), the signature both
//! directions of webhooks and events carry ([`sign`]), the receiver of Vigie's webhooks ([`events`]), the outbox of the
//! events overlordd sends ([`outbox`]), the ticket links kept current by a close hook and a reconcile pass
//! ([`reconcile`]), the hand-off to the main session ([`handoff`]) and the verbs, schedules, prompts and ids that run
//! on Vigie ([`verbs`], [`ids`]).

pub mod client;
pub mod config;
pub mod events;
pub mod forward;
pub mod handoff;
pub mod ids;
pub(crate) mod inference;
pub mod merge;
pub mod outbox;
pub mod reconcile;
pub mod sign;
pub mod verbs;
