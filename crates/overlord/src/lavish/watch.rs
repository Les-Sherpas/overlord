//! Which artifacts a viewer holds a frame of now. The viewer frames an artifact when it opens it and again every minute
//! while it is visible (`packages/core/src/artifacts/useArtifactFrame.ts`); only an artifact framed in the last
//! [`WATCH_FOR`] seconds has its file watched by the change stream's `artifact:<id>` topic (`api::topics`), so a closed
//! panel costs nothing.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

/// Seconds one frame keeps its artifact watched: two of the viewer's one-minute keep-alives.
pub const WATCH_FOR: f64 = 120.0;

/// The last frame of each artifact, by workspace and id, in epoch seconds.
#[derive(Debug, Default)]
pub struct Watch {
    framed: Mutex<HashMap<(String, String), f64>>,
}

impl Watch {
    /// Records a frame of `workspace`'s artifact `id` at `now`.
    pub fn touch(&self, workspace: &str, id: &str, now: f64) {
        self.framed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((workspace.to_owned(), id.to_owned()), now);
    }

    /// `workspace`'s artifacts framed within [`WATCH_FOR`] of `now`, sorted; every older frame is forgotten.
    pub fn live(&self, workspace: &str, now: f64) -> Vec<String> {
        let mut framed = self.framed.lock().unwrap_or_else(PoisonError::into_inner);
        framed.retain(|_, at| now - *at <= WATCH_FOR);
        let mut ids: Vec<String> = framed
            .keys()
            .filter(|(owner, _)| owner == workspace)
            .map(|(_, id)| id.clone())
            .collect();
        ids.sort();
        ids
    }
}
