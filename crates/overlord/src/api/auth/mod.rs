//! `src/api/auth/*`: the web app's Google sign-in and what it keeps: sessions, the sign-ins begun (challenges), the
//! email allowlist and the token buckets.

pub mod challenges;
pub mod google;
pub mod limits;
pub mod sessions;
