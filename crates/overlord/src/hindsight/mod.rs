//! `src/hindsight/**`: Overlord's memory in the user's Hindsight server, one bank per workspace key. [`bank`] is
//! `bank.ts`: the REST calls, the retain items and what `overlord memory` prints. [`hooks`] is `hooks.ts` (the swarm's
//! `Hooks` seam and the close retain); [`handlers`] is `handlers.ts` (the `hindsight.retain` job).

pub mod bank;
pub mod handlers;
pub mod hooks;
