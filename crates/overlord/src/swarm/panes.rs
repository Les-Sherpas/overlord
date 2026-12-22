//! Homes, what spawning, retiring and stopping a session do on the session host, and the per-workspace directories.

use std::path::{Path, PathBuf};

use overlord_core::state::StateDir;
use overlord_core::{Env, Error};

use crate::rpc::Backend;
use crate::session_host::SessionHost;

/// `SapphireSwan` → `sapphire-swan`: a dash before every ASCII capital but a first one, then lower case.
pub fn kebab(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (i, c) in name.chars().enumerate() {
        if i > 0 && c.is_ascii_uppercase() {
            out.push('-');
        }
        out.push(c);
    }
    out.to_lowercase()
}

/// A workspace key as one path segment, the same for every per-workspace directory: `/perso/overlord` →
/// `perso-overlord`.
pub(crate) fn key_slug(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    for c in key.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let slug = out.trim_matches('-');
    if slug.is_empty() {
        "root".to_owned()
    } else {
        slug.to_owned()
    }
}

/// Per-key brief directory in the state dir `dir`, not created: one workspace's stop never deletes another
/// workspace's briefs.
pub fn brief_dir(key: &str, dir: &Path) -> PathBuf {
    dir.join("briefs").join(key_slug(key))
}

/// Where a workspace's archived artifacts live: `<dir>/artifacts/<key slug>`, not created; each artifact's archive is
/// `<id>/index.html` inside it. The key is a path, so it goes through the same slug as the briefs' directory: joined as it
/// is, it would replace `dir`.
pub fn artifacts_dir(key: &str, dir: &Path) -> PathBuf {
    dir.join("artifacts").join(key_slug(key))
}

/// A workspace's own directory, where its main session and special roles start when it names no repository: under the state
/// dir, outside every checkout. Not created.
pub fn workspace_dir(key: &str, dir: &Path) -> PathBuf {
    dir.join("workspaces").join(key_slug(key))
}

/// The directory a session starts in, created: its own, under the state dir and outside every git checkout.
/// `<dir>/sessions/<kebab>`; a session made before sessions keeps its `<dir>/agents/<kebab>`, where its session
/// resumes.
pub fn session_dir(name: &str, dir: &Path) -> Result<PathBuf, Error> {
    let old = dir.join("agents").join(kebab(name));
    if old.is_dir() {
        return Ok(old);
    }
    let path = dir.join("sessions").join(kebab(name));
    std::fs::create_dir_all(&path)?;
    Ok(path)
}

/// A session's own directory: its working directory as its host last recorded it (a ticket session moves into its
/// worktree), else the directory it starts in ([`session_dir`]).
pub async fn session_home(rpc: &dyn Backend, session: &str, env: &Env) -> Result<PathBuf, Error> {
    match rpc.status(session).await?.status.and_then(|s| s.cwd) {
        Some(cwd) => Ok(PathBuf::from(cwd)),
        None => session_dir(session, StateDir::resolve(env)?.path()),
    }
}

/// A home overlord may close whole: any but the workspace's main session home.
pub fn closable_home(home: Option<&str>, main_home: Option<&str>) -> bool {
    home.is_some_and(|h| !h.is_empty() && Some(h) != main_home)
}

/// Stop the session of `pane` and close its home. Success is `ok` after confirmed closure, or `already gone`
/// when no home is recorded or the host confirms it is absent. A protected main home, a refused stop, or an
/// unconfirmed close returns an error.
pub async fn close_home(
    host: &dyn SessionHost,
    pane: Option<&str>,
    main_home: Option<&str>,
) -> Result<String, Error> {
    let Some(pane) = pane.filter(|p| !p.is_empty()) else {
        return Ok("already gone".to_owned());
    };
    if !host.homes().await?.contains_key(pane) {
        return Ok("already gone".to_owned());
    }
    if !closable_home(Some(pane), main_home) {
        return Err(Error::refused("refused: main session home"));
    }
    if let Some(error) = host.stop(pane).await? {
        return Err(Error::refused(format!("{pane}: stop refused: {error}")));
    }
    if host.homes().await?.contains_key(pane) {
        return Err(Error::refused(format!(
            "{pane}: home still open after stop"
        )));
    }
    Ok("ok".to_owned())
}
