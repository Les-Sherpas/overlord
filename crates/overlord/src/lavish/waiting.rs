//! Which open artifacts wait on the user's decision: the join of the artifact store with Overlord's own lavish state
//! (`<state>/lavish/state.json`). A page waits on the user while its lavish session is not ended or in feedback, holds no
//! reply of theirs the agent has yet to take (`pending_prompts` 0), and its last chat message is not theirs: once they
//! answered, the ball is with the agent. An open artifact lavish holds no session for waits too. Read-only.
//!
//! Ported from a contributor's `lavish/backlog.rs` (#1211). The user's own lavish-axi (`~/.lavish-axi`) is not joined here: a
//! plugin reads its state file through `files.read`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use overlord_core::state::{StateDir, parse_ts};
use overlord_core::{Env, Error};
use serde::Deserialize;

use super::store::{Artifact, ArtifactState};

#[derive(Debug, Deserialize)]
struct ChatMessage {
    #[serde(default)]
    role: String,
}

#[derive(Debug, Deserialize)]
struct LavishSession {
    #[serde(default)]
    status: String,
    #[serde(default)]
    pending_prompts: u64,
    #[serde(default)]
    updated_at: String,
    #[serde(default)]
    chat: Vec<ChatMessage>,
}

impl LavishSession {
    fn waits_on_user(&self) -> bool {
        self.status != "ended"
            && self.status != "feedback"
            && self.pending_prompts == 0
            && self.chat.last().is_none_or(|m| m.role != "user")
    }
}

#[derive(Debug, Default, Deserialize)]
struct LavishState {
    #[serde(default)]
    sessions: HashMap<String, LavishSession>,
}

/// `\uD83D` with no low half, which lavish writes and serde refuses, as U+FFFD.
fn without_lone_surrogates(text: &str) -> String {
    let hex = |at: usize| {
        text.get(at + 2..at + 6)
            .and_then(|h| u16::from_str_radix(h, 16).ok())
    };
    let (mut out, mut at) = (String::with_capacity(text.len()), 0);
    while let Some(rest) = text.get(at..).filter(|r| !r.is_empty()) {
        if rest.starts_with("\\\\") {
            out.push_str("\\\\");
            at += 2;
        } else if let (true, Some(unit)) = (rest.starts_with("\\u"), hex(at)) {
            let low_follows = text.get(at + 6..at + 8) == Some("\\u")
                && hex(at + 6).is_some_and(|low| (0xDC00..0xE000).contains(&low));
            let width = if (0xD800..0xDC00).contains(&unit) && low_follows {
                12
            } else {
                6
            };
            if (0xD800..0xE000).contains(&unit) && width == 6 {
                out.push_str("\\uFFFD");
            } else {
                out.push_str(text.get(at..at + width).unwrap_or_default());
            }
            at += width;
        } else {
            let c = rest.chars().next().unwrap_or_default();
            out.push(c);
            at += c.len_utf8();
        }
    }
    out
}

/// Overlord's own lavish state file.
pub fn state_file(env: &Env) -> Result<PathBuf, Error> {
    Ok(StateDir::resolve(env)?.path().join("lavish/state.json"))
}

/// Overlord's lavish sessions by key, as one read of its state file found them.
#[derive(Debug, Default)]
pub struct LavishSessions(HashMap<String, LavishSession>);

impl LavishSessions {
    /// The sessions of the state file at `path`; none when it is missing or unreadable, so every open artifact waits.
    pub fn read(path: &Path) -> LavishSessions {
        let Ok(bytes) = std::fs::read(path) else {
            return LavishSessions::default();
        };
        let text = without_lone_surrogates(&String::from_utf8_lossy(&bytes));
        LavishSessions(
            serde_json::from_str::<LavishState>(&text)
                .unwrap_or_default()
                .sessions,
        )
    }

    /// Since when `artifact` waits on the user (its lavish session's last update, else the artifact's), or none when it
    /// does not: it is not open, or its session is ended, in feedback, or holds the user's answer.
    pub fn waiting_since(&self, artifact: &Artifact) -> Option<f64> {
        if artifact.state != ArtifactState::Open {
            return None;
        }
        match self.0.get(&artifact.lavish_key) {
            None => Some(artifact.updated_ts),
            Some(session) if session.waits_on_user() => {
                Some(parse_ts(&session.updated_at).unwrap_or(artifact.updated_ts))
            }
            Some(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::indexing_slicing)]

    use super::*;

    fn artifact(key: &str, state: ArtifactState) -> Artifact {
        Artifact {
            workspace: "/w".to_owned(),
            id: format!("art-{key}"),
            session: "Ann".to_owned(),
            slug: Some("t".to_owned()),
            file: PathBuf::from("/x/page.html"),
            title: key.to_owned(),
            lavish_key: key.to_owned(),
            state,
            created_ts: 900.0,
            updated_ts: 1000.0,
            ended_ts: None,
        }
    }

    #[test]
    fn lone_surrogates_become_replacement_characters_and_pairs_stay() {
        let fixed =
            without_lone_surrogates(r#"{"a":"x\uD83D y","b":"\uD83D\uDE00","c":"\\uD83D"}"#);
        let value: serde_json::Value = serde_json::from_str(&fixed).expect("parses");
        assert_eq!(value["a"], "x\u{FFFD} y");
        assert_eq!(value["b"], "\u{1F600}");
        assert_eq!(value["c"], "\\uD83D");
    }

    #[test]
    fn an_open_page_waits_until_the_user_answered_and_never_once_ended() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let file = dir.path().join("state.json");
        std::fs::write(
            &file,
            r#"{"sessions":{
              "waits":{"status":"open","pending_prompts":0,"updated_at":"2027-01-15T08:00:00Z","chat":[{"role":"assistant"}]},
              "answered":{"status":"open","pending_prompts":0,"updated_at":"2027-01-15T07:00:00Z","chat":[{"role":"user"}]},
              "queued":{"status":"open","pending_prompts":1,"updated_at":"2027-01-15T07:00:00Z","chat":[]},
              "feedback":{"status":"feedback","pending_prompts":0,"updated_at":"2027-01-15T07:00:00Z","chat":[]},
              "ended":{"status":"ended","pending_prompts":0,"updated_at":"2027-01-15T07:00:00Z","chat":[]},
              "bad-date":{"status":"open","updated_at":"soon","note":"\uD83D lone"}}}"#,
        )
        .expect("written");
        let sessions = LavishSessions::read(&file);
        let since = |key: &str, state| sessions.waiting_since(&artifact(key, state));
        assert_eq!(
            since("waits", ArtifactState::Open),
            Some(parse_ts("2027-01-15T08:00:00Z").expect("a date"))
        );
        for key in ["answered", "queued", "feedback", "ended"] {
            assert_eq!(since(key, ArtifactState::Open), None, "{key}");
        }
        assert_eq!(
            since("bad-date", ArtifactState::Open),
            Some(1000.0),
            "a date lavish wrote wrong falls back to the artifact's"
        );
        assert_eq!(
            since("unknown", ArtifactState::Open),
            Some(1000.0),
            "lavish holds no session yet"
        );
        assert_eq!(since("waits", ArtifactState::Ended), None);
        assert_eq!(since("waits", ArtifactState::Archived), None);
    }

    #[test]
    fn a_missing_or_unreadable_state_file_leaves_every_open_page_waiting() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let broken = dir.path().join("broken.json");
        std::fs::write(&broken, "{").expect("written");
        for path in [dir.path().join("missing.json"), broken] {
            let sessions = LavishSessions::read(&path);
            assert_eq!(
                sessions.waiting_since(&artifact("k", ArtifactState::Open)),
                Some(1000.0)
            );
        }
    }
}
