//! The capabilities `overlord.service.d/50-session-isolation.conf` gives the unit: only the spawner keeps them.
//! Capability sets are per thread, so overlordd drops its own at the first line of `main`, before any thread exists
//! (`isolation::boot`).

use std::io;

use rustix::thread::{
    CapabilitySet, CapabilitySets, capabilities, capability_is_in_ambient_set,
    clear_ambient_capability_set, set_capabilities,
};

/// What the spawner needs: switch uid and gids (`setpriv` inherits them through the ambient set), signal its children.
pub const SPAWNER: CapabilitySet = CapabilitySet::SETUID
    .union(CapabilitySet::SETGID)
    .union(CapabilitySet::KILL);

/// Whether this thread holds any capability, in any set.
pub fn holds_any() -> bool {
    let ambient = SPAWNER
        .iter()
        .any(|cap| capability_is_in_ambient_set(cap).unwrap_or(false));
    capabilities(None).is_ok_and(|sets| {
        !(sets.effective.is_empty() && sets.permitted.is_empty() && sets.inheritable.is_empty())
    }) || ambient
}

/// Clear the ambient set, then every other set: nothing this process runs can switch users or signal another's.
pub fn drop_all() -> io::Result<()> {
    clear_ambient_capability_set()?;
    set_capabilities(
        None,
        CapabilitySets {
            effective: CapabilitySet::empty(),
            permitted: CapabilitySet::empty(),
            inheritable: CapabilitySet::empty(),
        },
    )?;
    Ok(())
}

/// Refused unless every [`SPAWNER`] capability is in the ambient set, which is how `setpriv` gets them.
pub fn require_spawner_caps() -> io::Result<()> {
    for cap in SPAWNER.iter() {
        if !capability_is_in_ambient_set(cap)? {
            return Err(io::Error::other(format!(
                "the spawner lacks {cap:?} in its ambient set: overlord.service needs AmbientCapabilities=CAP_SETUID CAP_SETGID CAP_KILL (overlord.service.d/50-session-isolation.conf)"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn an_unprivileged_test_process_holds_no_spawner_capability_and_is_refused_as_a_spawner() {
        if holds_any() {
            return;
        }
        let refused = require_spawner_caps().unwrap_err().to_string();
        assert!(refused.contains("AmbientCapabilities"), "{refused}");
        // Dropping what one does not hold is a no-op that succeeds.
        drop_all().expect("drop with nothing held");
    }
}
