//! Facts of this build.

/// The release this binary is: the `overlord` package's version, so it is spelled once, in this crate (a constant of
/// another crate would carry that crate's version).
pub const RELEASE: &str = env!("CARGO_PKG_VERSION");
