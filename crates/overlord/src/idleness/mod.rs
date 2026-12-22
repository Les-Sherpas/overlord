//! Agent idleness (docs/specs/2026-12-17-agent-idleness.md): every stop of an agent leaves a record Overlord can
//! check (a question card, a task link or a Blockers card), and a stop with none is a broken-agent stop.
//!
//! This module holds the contract the slices of docs/plans/2026-12-17-agent-idleness.md build on: the named cases
//! ([`cases`]), what covers a stop and who may clear a card ([`records`]) and the cards as the API shows them
//! ([`json`]). The engine files below are reserved, one owner each, and start empty.

pub mod autoclose;
pub mod cases;
pub mod engine;
pub mod eval;
pub mod gate;
pub mod json;
pub mod ladder;
pub mod local_jobs;
pub mod probes;
pub mod readers;
pub mod records;
pub(crate) mod wake;
