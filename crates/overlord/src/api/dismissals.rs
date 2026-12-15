//! The panel's alert dismissals: one file per workspace under the panel dir, an alert key per line. They are the
//! panel's, not the alert pass's: `POST /alerts/{id}/dismiss` adds one, each `/snapshot` forgets the ones whose alert
//! cleared. Both read, change and rewrite the file, from concurrent requests: every write holds one process-wide lock,
//! so no request's change is lost to another's.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

use overlord_core::Error;
use overlord_core::state::StateDir;

use crate::locks::lock;

/// Held across each read-modify-write of a dismissals file.
static WRITING: Mutex<()> = Mutex::new(());

fn writing() -> MutexGuard<'static, ()> {
    lock(&WRITING)
}

/// The workspace's dismissals file: its key without the outer slashes, the inner ones dashes.
pub fn dismissed_file(dir: &StateDir, key: &str) -> PathBuf {
    let name = key.trim_matches('/').replace('/', "-");
    dir.panel_dir().join(format!("{name}.dismissed"))
}

/// The dismissed alert keys, in file order; none when the file is missing or unreadable.
pub fn read_dismissed(dir: &StateDir, key: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    std::fs::read_to_string(dismissed_file(dir, key))
        .unwrap_or_default()
        .split('\n')
        .filter(|line| !line.is_empty() && seen.insert((*line).to_owned()))
        .map(str::to_owned)
        .collect()
}

/// Replaced whole, through a temp file: a reader never sees half a set. Production writes through [`dismiss`]
/// and [`forget_cleared`]; tests seed the file with this.
#[cfg(test)]
pub fn write_dismissed(dir: &StateDir, key: &str, dismissed: &[String]) -> Result<(), Error> {
    let _writing = writing();
    replace(dir, key, dismissed)
}

fn replace(dir: &StateDir, key: &str, dismissed: &[String]) -> Result<(), Error> {
    std::fs::create_dir_all(dir.panel_dir())?;
    let file = dismissed_file(dir, key);
    let tmp = tmp_of(&file);
    std::fs::write(&tmp, dismissed.join("\n"))?;
    std::fs::rename(&tmp, &file)?;
    Ok(())
}

/// Add `id` to `key`'s dismissals, once.
pub fn dismiss(dir: &StateDir, key: &str, id: &str) -> Result<(), Error> {
    let _writing = writing();
    let mut dismissed = read_dismissed(dir, key);
    if !dismissed.iter().any(|d| d == id) {
        dismissed.push(id.to_owned());
    }
    replace(dir, key, &dismissed)
}

/// `<file>.<pid>-<n>.tmp`: a temp file no other write shares, this process's or another's.
fn tmp_of(file: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut name = file.as_os_str().to_owned();
    name.push(format!(
        ".{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    PathBuf::from(name)
}

/// Forget the dismissals of `key` whose alert is not among `live`; the file is rewritten only when something was
/// forgotten, a failed write logged. The kept keys, in file order.
pub fn forget_cleared(dir: &StateDir, key: &str, live: &BTreeSet<String>) -> Vec<String> {
    let _writing = writing();
    let dismissed = read_dismissed(dir, key);
    let kept: Vec<String> = dismissed
        .iter()
        .filter(|alert| live.contains(*alert))
        .cloned()
        .collect();
    if kept.len() != dismissed.len()
        && let Err(e) = replace(dir, key, &kept)
    {
        tracing::info!("alerts: {key}: forgetting cleared dismissals: {e}");
    }
    kept
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn concurrent_dismissals_all_land() {
        let state = tempfile::tempdir().unwrap();
        let dir = StateDir::at(state.path());
        let ids: Vec<String> = (0..16).map(|i| format!("a{i}")).collect();
        let results: Vec<Result<(), Error>> = std::thread::scope(|scope| {
            let handles: Vec<_> = ids
                .iter()
                .map(|id| scope.spawn(|| dismiss(&dir, "/w", id)))
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        assert!(results.iter().all(Result::is_ok), "{results:?}");
        let mut dismissed = read_dismissed(&dir, "/w");
        dismissed.sort();
        let mut want = ids.clone();
        want.sort();
        assert_eq!(dismissed, want);
    }
}
