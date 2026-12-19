//! Lenses: HTML a session sets with `lens set` ([`store`]), drawn by the dashboard or a chat, rendered from fields by
//! templates ([`templates`]) and refreshed by reviewed scripts ([`refresh`]).

pub mod actions;
pub mod refresh;
pub mod store;
pub mod templates;
