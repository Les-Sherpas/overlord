//! `src/rpc/*`: overlordd's sessions' children. One contained `omp --mode rpc-ui` child per session ([`supervisor`])
//! that overlordd hosts ([`hosting`]), reached through [`Backend`] ([`on_runtime`] pins it to overlordd's runtime;
//! `fake`, compiled for tests only, is the in-memory one they use); a session placed on a node is reached over its
//! uplink ([`remote`]).

pub use backend::{AskSink, Backend, BoxFuture, WatchStream};
pub use protocol::{Foreground, StatusReply};
pub use supervisor::{LogFn, Supervisor, SupervisorOptions};
pub use watch::{WatchCursor, WatchFrame};

pub mod agent_commands;
pub mod backend;
pub mod busy;
#[cfg(test)]
pub(crate) mod fake;
pub mod frames;
pub mod hosting;
pub mod live;
pub mod on_runtime;
pub(crate) mod owner_review;
pub mod protocol;
pub mod remote;
pub mod supervisor;
pub mod watch;
