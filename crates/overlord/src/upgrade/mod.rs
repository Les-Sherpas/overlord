//! Overlord upgrading itself, from GitHub Releases only ([`release`]), on the update channel the host workspace picks
//! ([`channel`]). The advisor (`upgrade.advise`) learns of a newer release, arms a countdown when `upgrade.auto` is on,
//! and hands its version to the upgrade `LaunchAgent` ([`queue`]), which runs `overlord upgrade --apply <X.Y.Z>`
//! outside the core job ([`run`]): download and install `versions/<X.Y.Z>` ([`runtime`]), flip `current`, restart, and
//! keep it only once `/healthz` reports its commit. The `upgrades` rows ([`store`]) are folded from upgrade facts; the
//! web app reads and drives them through [`panel`].

pub mod advise;
pub mod behind;
pub mod channel;
mod core_job;
pub mod handlers;
pub mod panel;
pub mod pin;
pub mod queue;
pub mod release;
pub mod run;
pub mod runtime;
pub mod signature;
pub mod source;
pub mod store;

use std::pin::Pin;

/// A boxed future the upgrade's seams answer with (a hand-off, a health read, a sleep).
pub type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
