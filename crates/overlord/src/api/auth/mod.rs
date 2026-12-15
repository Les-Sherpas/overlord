//! `src/api/auth/*`: the web app's passkey ceremonies and what they keep: sessions, challenges, passkeys, the
//! enrollment flag and the token buckets.

pub mod challenges;
pub mod enrolled;
pub mod limits;
pub mod passkey;
pub mod passkeys;
pub mod sessions;
