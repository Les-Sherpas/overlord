//! What an artifact's capability opens ([`Grant`]): the capabilities themselves are [`crate::capability`]'s, held by
//! the lavish runtime and read by the proxy (`proxy`).

/// What a capability opens: one artifact's lavish key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub workspace: String,
    pub id: String,
    pub key: String,
}
