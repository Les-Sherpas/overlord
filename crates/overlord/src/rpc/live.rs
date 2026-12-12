//! The session every live rpc child runs, by agent: what the passes read before the row
//! `snapshot` recorded.

use std::collections::BTreeMap;

use overlord_core::Error;

use super::backend::Backend;
use super::supervisor::LogFn;

/// session → the session its running child reports. The session host not answering (or refusing) gives an empty map: the
/// caller then falls back to the session its own row recorded rather than failing its pass.
pub async fn live_sessions(
    rpc: &dyn Backend,
    log: &LogFn,
) -> Result<BTreeMap<String, String>, Error> {
    let mut live = BTreeMap::new();
    let read = async {
        for session in rpc.homes().await?.into_keys() {
            let reply = rpc.status(&session).await?;
            if let Some(status) = reply.status
                && status.running
                && let Some(session_file) = status.session.filter(|s| !s.is_empty())
            {
                live.insert(session, session_file);
            }
        }
        Ok::<(), Error>(())
    };
    match read.await {
        Ok(()) => Ok(live),
        Err(e @ (Error::Refused { .. } | Error::Unavailable(_))) => {
            log(&format!("session host sessions: {}", e.message()));
            Ok(live)
        }
        Err(e) => Err(e),
    }
}
