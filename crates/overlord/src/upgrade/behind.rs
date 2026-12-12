//! The one-line note `overlord status` prints when a newer release is out, from the last release check.

use overlord_core::Env;
use overlord_core::state::StateDir;
use overlord_core::version::{read_pin, version_file};

use super::channel::Channel;
use super::release::{cached, is_newer};

/// `release available: <installed> -> <latest>`; `None` when current, `channel` never checked, or the install has no
/// version.
pub fn behind_note(env: &Env, channel: Channel) -> Option<String> {
    let installed = read_pin(&version_file(env)).version?;
    let latest = cached(StateDir::resolve(env).ok()?.path(), channel)?.release?;
    is_newer(&latest.version, Some(&installed))
        .then(|| format!("release available: {installed} -> {}", latest.version))
}
