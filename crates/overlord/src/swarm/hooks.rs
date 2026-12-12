//! The hindsight hooks' seam on the swarm (`HindsightHooks`) and `hooksEnabled`: what a spawn recalls into a brief,
//! what a new workspace sets up, and whether a workspace's hooks run at all. The implementation is
//! `crate::hindsight::hooks::HindsightHooks`; [`NoHooks`] answers nothing, and hooks are off.

use std::fmt::Debug;

use crate::rpc::backend::BoxFuture;

/// The Hindsight hooks a swarm verb and the job queue call.
pub trait Hooks: Send + Sync + Debug {
    /// The recalled context block for a brief about `query` in workspace `key`; empty when nothing is recalled.
    fn context_block<'a>(&'a self, _key: &'a str, _query: &'a str) -> BoxFuture<'a, String> {
        Box::pin(async { Ok(String::new()) })
    }

    /// Set up workspace `key`'s memory when it is created.
    fn on_create<'a>(&'a self, _key: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    /// Whether workspace `key`'s hooks run (`hooksEnabled`).
    fn hooks_enabled(&self, _key: &str) -> bool {
        false
    }
}

/// No hooks: nothing recalled, nothing set up, hooks off everywhere.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoHooks;

impl Hooks for NoHooks {}
