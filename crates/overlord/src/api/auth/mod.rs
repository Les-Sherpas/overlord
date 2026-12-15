//! `src/api/auth/*`: the web app's Google sign-in and what it keeps: sessions, the sign-ins begun (challenges), the
//! email allowlist and the token buckets. The audit trail is [`crate::audit`], re-exported here for its web callers.

pub use crate::audit;
pub mod challenges;
pub mod google;
pub mod limits;
pub mod sessions;

pub use crate::digest::{base64url, same_bytes};
