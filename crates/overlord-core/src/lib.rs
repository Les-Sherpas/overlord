//! What the `overlord` crates share that needs neither the db nor an async runtime.
//! The async parts (`Clock::sleep`, `Exec::run_async`, `poll`, the HTTP client) are behind the `rt` feature.

pub mod call_markup;
pub mod citation;
pub mod clean;
pub mod cli;
pub mod clock;
pub mod compare;
pub mod conventional;
pub mod env;
pub mod errors;
pub mod exec;
pub mod github;
pub mod guard;
pub mod http;
pub mod ids;
pub mod jobs;
pub mod json;
pub mod levels;
#[cfg(feature = "rt")]
pub mod lines;
pub mod main_only;
pub mod physical_path;
pub mod placement;
#[cfg(feature = "rt")]
pub mod poll;
pub mod processes;
pub mod prompt_doc;
pub mod prompt_layer;
pub mod pyfloat;
pub mod redact;
pub mod state;
pub mod template;
pub mod ticket_card;
pub mod ticket_history;
pub mod version;

#[cfg(any(test, feature = "fakes"))]
pub use clock::FakeClock;
pub use clock::{Clock, FixedClock, SystemClock, clock_from_env};
pub use env::Env;
pub use errors::Error;
pub use exec::{Exec, FakeExec, RealExec};
pub use state::StateDir;

#[cfg(test)]
mod tests;
