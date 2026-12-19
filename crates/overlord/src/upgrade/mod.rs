//! Overlord upgrading itself, from GitHub Releases only ([`release`]). The advisor (`upgrade.advise`) learns of a newer
//! release and announces it, and settles the hand-off of Upgrade now: the user's request ([`run`], [`panel`]) reaches
//! the host's upgrade job through [`queue`] (apt's unit, a server stack's follow unit), which installs the release
//! outside overlordd, and the row it opened lands once the installed version holds the target. The `upgrades` rows
//! ([`store`]) are folded from upgrade facts; the web app reads and drives them through [`panel`]. [`source`] says
//! which of those jobs, if any, a host has.

pub mod advise;
pub mod alert;
pub mod behind;
pub mod handlers;
pub mod panel;
pub mod queue;
pub mod release;
pub mod run;
pub mod source;
pub mod store;

use std::pin::Pin;

/// A boxed future the upgrade's seams answer with (a hand-off, a health read, a sleep).
pub type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
