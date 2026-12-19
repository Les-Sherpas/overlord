//! Lenses: HTML a session sets with `lens set` ([`store`]) to show the user something, drawn by the dashboard or a chat,
//! rendered from fields by templates ([`templates`]) and refreshed by reviewed scripts ([`refresh`]). A lens never
//! asks: a question is the templated `question` verb ([`questions`]), a chat lens in the back.

pub mod questions;
pub mod refresh;
pub mod rules;
pub mod store;
pub mod templates;
