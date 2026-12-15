//! `src/api/auth/*`: the web app's passkey ceremonies and what they keep: sessions, challenges, passkeys, the
//! enrollment flag and the token buckets. The audit trail is [`crate::audit`], re-exported here for its web callers.

pub use crate::audit;
pub mod challenges;
pub mod enrolled;
pub mod limits;
pub mod passkey;
pub mod passkeys;
pub mod sessions;

pub use crate::digest::{base64url, same_bytes};
