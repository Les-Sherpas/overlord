//! Lenses: the one generic visual surface. A session sets one with `lens set` ([`store`]) to show the user what words
//! cannot say (a table, a chart, a schema) and, with controls ([`actions`]), to let them act on it (a slider, a toggle,
//! a button); the dashboard or a chat draws it, a pinned message brings it back. Templates ([`templates`]) render fields
//! into it and reviewed scripts ([`refresh`]) keep it live. A question the user must decide is not a lens: it is the
//! templated `question` verb ([`questions`]), drawn in the Questions panel only.

pub mod actions;
pub mod questions;
pub mod refresh;
pub mod rules;
pub mod store;
pub mod templates;

/// How to choose a visual and build its controls, shipped in `lens_set`'s own description so every session that can set
/// a lens has it.
pub const GUIDE: &str = include_str!("../../templates/lens-guide.md");
