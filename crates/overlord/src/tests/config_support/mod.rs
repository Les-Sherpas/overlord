//! Shared helpers of the config tests (`config_*.rs`).

use crate::config::vocab_rows::vocab_term;
use crate::vocab::VOCAB_PREFIX;

/// Whether `id` named a setting of a subsystem the reduced product dropped: TS's role switches and step enforcement
/// (`roles.*`), the janitor (`janitor.*`), the AWS and GCP exec verbs (`aws.*`, `gcp.*`), `capacity.running` (an
/// session always runs exactly one ticket), `lead.digest-minutes` (the main session digest is gone), and a `vocab.<id>` whose
/// term is gone. No settings row may carry one.
pub fn is_dropped_setting(id: &str) -> bool {
    ["roles.", "janitor.", "aws.", "gcp."]
        .iter()
        .any(|prefix| id.starts_with(prefix))
        || id == "capacity.running"
        || id == "lead.digest-minutes"
        || (id.starts_with(VOCAB_PREFIX) && vocab_term(id).is_none())
}
