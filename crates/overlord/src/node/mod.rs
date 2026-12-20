//! Distributed Overlord's nodes (docs/design/distributed-overlord).
//!
//! Central side: enrollment ([`enroll`]), the registry of enrolled nodes and their keys ([`registry`]), the routes a
//! node reaches ([`http`]), the nodes' live uplinks ([`link`]), the sessions placed on them ([`placed`]), which
//! `rpc::remote` drives, what becomes of them when their node goes silent or is revoked ([`offline`]), each
//! replica's single writer ([`lease`]), and a session's move from one holder to another ([`r#move`]).
//!
//! Node side (`overlord daemon --node <central-url>`, [`run`]): the node's identity and its enrollment ([`identity`],
//! `overlord node join`), its uplink with its outbox ([`uplink`]), what it says of its machine ([`host`]) and the
//! sessions it runs for the central ([`session`]).
//!
//! Both: a connection's messages as a channel pair ([`wire`]), sealed after the handshake that binds it to the
//! central's key and the node's ([`channel`]); what of a replica travels and how its branch comes
//! back ([`replica`]); the approvals a machine change waits for ([`approval`]): the central's cards and the user's
//! decision, the node's hash check and run; a session's transcript as it travels ([`transcript`]) and a holder's end of
//! its transfer ([`transfer`]); one command the central runs on a node directly, with no session ([`node_exec`]); the
//! node's own confirm, on its own screen, of what the central asks it to run ([`local_approval`]); a vault node's windows on the user's
//! password managers for the central's agents ([`node_vault`]); a
//! node session's session file as the central keeps a copy of it for its panel: the central's copy ([`mirror`]) and the
//! node's end that feeds it ([`tail`]).

pub mod approval;
pub mod channel;
pub mod enroll;
pub mod exec_setting;
pub mod follow;
pub mod host;
pub mod http;
pub mod identity;
pub mod lease;
pub mod link;
pub mod local_approval;
pub mod mesh_relay;
pub mod mirror;
pub mod r#move;
pub mod node_exec;
pub mod node_vault;
pub mod offline;
pub mod placed;
pub mod registry;
pub mod replica;
pub mod run;
pub mod session;
pub mod tail;
pub mod transcript;
pub mod transfer;
pub mod upgrade_failures;
pub mod uplink;
pub mod vault_only;
pub mod wire;

#[cfg(test)]
mod tests;
