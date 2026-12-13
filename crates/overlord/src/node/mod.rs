//! Distributed Overlord's nodes (docs/design/distributed-overlord).
//!
//! Central side: enrollment ([`enroll`]), the registry of enrolled nodes and their keys ([`registry`]), the routes a
//! node reaches ([`http`]), the nodes' live uplinks ([`link`]), the sessions placed on them ([`placed`]), which
//! `rpc::remote` drives, what becomes of them when their node goes silent or is revoked ([`offline`]), and each
//! replica's single writer ([`lease`]).
//!
//! Node side (`overlord daemon --node <central-url>`, [`run`]): the node's identity and its enrollment ([`identity`],
//! `overlord node join`), its uplink with its outbox ([`uplink`]), what it says of its machine ([`host`]) and the
//! sessions it runs for the central ([`session`]).
//!
//! Both: a connection's messages as a channel pair ([`wire`]); what of a replica travels and how its branch comes
//! back ([`replica`]); the approvals a machine change waits for ([`approval`]): the central's cards and the user's
//! decision, the node's hash check and run.

pub mod approval;
pub mod enroll;
pub mod host;
pub mod http;
pub mod identity;
pub mod lease;
pub mod link;
pub mod offline;
pub mod placed;
pub mod registry;
pub mod replica;
pub mod run;
pub mod session;
pub mod uplink;
pub mod wire;

#[cfg(test)]
mod tests;
