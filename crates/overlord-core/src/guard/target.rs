//! Where a git command lands, judged by its target and not its text. A scratch area holds the throwaway repositories a
//! session makes for a test, which nobody else works in: a temp directory, or a session's own directory under overlord's
//! state (`<state>/sessions/<name>`). A push there touches nothing shared.

use super::path::resolve;
use super::{Probe, ProbeError};

/// The temp directories of every host: `/var/folders` holds macOS's per-user `TMPDIR`, which a guard reading another
/// process's session cannot ask for.
const TEMP_DIRS: [&str; 5] = [
    "/tmp",
    "/private/tmp",
    "/var/tmp",
    "/var/folders",
    "/private/var/folders",
];

/// The directories throwaway repositories live in: the temp directories, the session's own `TMPDIR`/`TMP` (a
/// relative one against `cwd`), and the sessions' directories under overlord's state.
fn scratch_roots(probe: &dyn Probe, cwd: &str) -> Result<Vec<String>, ProbeError> {
    let mut roots: Vec<String> = TEMP_DIRS.map(str::to_owned).to_vec();
    for name in ["TMPDIR", "TMP"] {
        if let Some(value) = probe.env(name)?.filter(|v| !v.is_empty()) {
            roots.push(resolve(cwd, &value));
        }
    }
    roots.push(resolve(&probe.state_dir()?, "sessions"));
    Ok(roots)
}

/// Whether `path` really is in a scratch area: its links resolved, so a link there into a checkout is not.
pub fn in_scratch_area(path: &str, probe: &dyn Probe, cwd: &str) -> Result<bool, ProbeError> {
    let path = probe.physical_path(path)?;
    for root in scratch_roots(probe, cwd)? {
        let root = probe.physical_path(&root)?;
        if path == root || path.starts_with(&format!("{root}/")) {
            return Ok(true);
        }
    }
    Ok(false)
}
