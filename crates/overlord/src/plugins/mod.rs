//! Overlord plugins (`docs/design/plugin-system/README.md`): an omp plugin whose `plugin.json` carries an Overlord block
//! under `extensions["com.les-sherpas.overlord"]`. omp installs, lists, upgrades and removes them; Overlord reads omp's
//! list ([`loader`]), checks each block against its schema ([`manifest`]), serves a screen's static files to a sandboxed
//! frame under a capability ([`frame`]) and speaks to that frame over a typed bridge ([`bridge`]).

pub mod api;
pub mod bridge;
pub mod check;
pub mod dev;
pub mod files;
pub mod frame;
pub mod github;
pub mod github_token;
pub mod grants;
pub mod kit_theme;
pub mod lint;
pub mod loader;
pub mod manage;
pub mod manifest;
pub mod marketplace;
pub mod marketplace_token;
pub mod permission;
pub mod personal;
pub mod screenshot;
pub mod settings;
pub mod shown;
pub mod storage;
pub mod suggest;
pub mod transcript;

use frame::PluginGrant;
use overlord_core::Env;

use crate::capability::Capabilities;

/// The plugin contract's major version this build serves.
pub const CONTRACT_MAJOR: u32 = 1;
/// The plugin contract's minor version this build serves: a plugin declaring a higher one needs a newer Overlord.
/// 1.10 added `net.fetch`, the egress proxy's HTTPS request.
/// 1.11 added a plugin's own GitHub token, `github.graphql`'s `token`, typed GitHub failures and `openSettings`.
pub const CONTRACT_MINOR: u32 = 11;

/// The key of Overlord's block in a plugin's `extensions`.
pub const NAMESPACE: &str = "com.les-sherpas.overlord";

/// What overlordd holds of plugins between requests: the capabilities its frames load their files under.
#[derive(Debug, Default)]
pub struct Plugins {
    pub capabilities: Capabilities<PluginGrant>,
    /// omp's plugin list as the last `/api/plugin/v1` call read it, so a burst of calls runs omp once.
    pub listed: api::ListCache,
    /// `github.graphql`'s per-plugin rate bucket and HTTP client.
    pub github: github::GithubReads,
}

impl Plugins {
    /// The capabilities of a daemon started with `env`: both the lavish and the plugin-frame links open for
    /// `lavish.capability-ttl-seconds` (`overlordd.json`), so the two agree.
    pub fn of_env(env: &Env) -> Plugins {
        Plugins {
            capabilities: Capabilities::of_env(env),
            ..Plugins::default()
        }
    }
}
