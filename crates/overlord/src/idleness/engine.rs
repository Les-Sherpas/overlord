//! The engine: one pass, `blockers`, that keeps the Blockers cards and task links true (spec "Named 2c cases", "What
//! Overlord does per group"). Each round, per workspace:
//!
//! 1. a closed ticket's open cards end (`ticket-closed`) and its links resolve, and nobody is woken;
//! 2. Overlord opens the D3 cards its own `waiting_on` derives (`wait-pr-checks-done`, `wait-pool-review-done`,
//!    `wait-pr-merged`);
//! 3. every open built-in `wait` card is decided from facts ([`decide`]); one that ended is cleared and its holder woken;
//! 4. every due probe card runs its probe ([`super::probes`]);
//! 5. every link whose target ticket closed resolves, and its waiter is woken.
//!
//! Slice W of docs/plans/2026-12-17-agent-idleness.md owns this file.
