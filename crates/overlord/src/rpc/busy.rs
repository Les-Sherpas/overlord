//! Whether a special role's session is working right now.
//!
//! The session host's status of its rpc child carries what `overlord status` reads, and only `working` counts: a role
//! mid-scan or mid-sweep must not be handed another trigger. A home the host does not know, a child before its first
//! state, and the host itself not answering all answer `Unknown`, and the caller then keeps the behaviour it had
//! before this gate existed.

use overlord_core::Error;

use super::backend::Backend;
use super::supervisor::LogFn;

/// What the gate reads of one session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    /// Mid-turn, holding no ask.
    Working,
    Free,
    /// The host cannot say.
    Unknown,
}

/// `Working` while the session's child is mid-turn and holds no ask; `Unknown` when the host cannot say.
pub async fn session_state(
    pane: Option<&str>,
    rpc: &dyn Backend,
    log: &LogFn,
) -> Result<SessionState, Error> {
    let Some(pane) = pane else {
        return Ok(SessionState::Unknown);
    };
    let reply = match rpc.status(pane).await {
        Ok(reply) => reply,
        Err(e @ (Error::Refused { .. } | Error::Unavailable(_))) => {
            log(&format!(
                "session host status {pane} failed: {}",
                e.message()
            ));
            return Ok(SessionState::Unknown);
        }
        Err(e) => return Err(e),
    };
    let Some(status) = reply.status.filter(|_| reply.known) else {
        return Ok(SessionState::Unknown);
    };
    Ok(match status.settled {
        None => SessionState::Unknown,
        Some(false) if !status.asking => SessionState::Working,
        Some(_) => SessionState::Free,
    })
}

/// New tests (the TS busy and live modules had no test of their own), over the fake session host.
#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::{SessionState, session_state};
    use crate::rpc::fake::{FakeHost, FakeRpc};
    use crate::rpc::live::live_sessions;
    use crate::rpc::supervisor::LogFn;

    fn logs() -> (LogFn, Arc<Mutex<Vec<String>>>) {
        let lines = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&lines);
        (
            Arc::new(move |line: &str| sink.lock().unwrap().push(line.to_owned())),
            lines,
        )
    }

    #[tokio::test]
    async fn working_free_and_unknown_and_the_live_sessions() {
        let rpc = Arc::new(Mutex::new(FakeRpc::new()));
        {
            let mut rpc = rpc.lock().unwrap();
            rpc.child("Busy").settled = Some(false);
            let asking = rpc.child("Asking");
            asking.settled = Some(false);
            asking.asking = true;
            rpc.child("Idle");
            rpc.child("New").settled = None;
            rpc.sessions.entry("Home".to_owned()).or_default().label = "a home".to_owned();
        }
        let client = FakeHost::of(Arc::clone(&rpc));
        let (log, lines) = logs();
        let state = |pane: Option<&'static str>| {
            let client = client.clone();
            let log = Arc::clone(&log);
            async move { session_state(pane, &client, &log).await.unwrap() }
        };
        assert_eq!(state(Some("Busy")).await, SessionState::Working);
        assert_eq!(state(Some("Asking")).await, SessionState::Free);
        assert_eq!(state(Some("Idle")).await, SessionState::Free);
        assert_eq!(state(Some("New")).await, SessionState::Unknown);
        assert_eq!(state(Some("Nobody")).await, SessionState::Unknown);
        assert_eq!(state(None).await, SessionState::Unknown);
        let live = live_sessions(&client, &log).await.unwrap();
        assert_eq!(
            live.keys().map(String::as_str).collect::<Vec<_>>(),
            vec!["Asking", "Busy", "Idle", "New"]
        );
        assert_eq!(live["Busy"], "/s/Busy.jsonl");
        assert!(lines.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_host_that_does_not_answer_is_unknown_and_no_session() {
        let client = FakeHost::down();
        let (log, lines) = logs();
        assert_eq!(
            session_state(Some("A"), &client, &log).await.unwrap(),
            SessionState::Unknown
        );
        assert!(live_sessions(&client, &log).await.unwrap().is_empty());
        let lines = lines.lock().unwrap();
        assert!(
            lines[0].starts_with("session host status A failed: no session host is running"),
            "{lines:?}"
        );
        assert!(
            lines[1].starts_with("session host sessions: no session host is running"),
            "{lines:?}"
        );
    }
}
