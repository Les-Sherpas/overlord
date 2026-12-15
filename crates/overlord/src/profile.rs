//! The profiles: what a session's prompt after the common one is. The main session runs `lead`; a ticket session
//! runs `worker` (it delivers code through pull requests) or `documentalist` (it produces reports, documents and
//! artifacts, and never opens the delivery cycle); the standing profiles (reviewer, orchestrator, sweeper) are the sessions overlord keeps by itself:
//! the reviewers (one per pool slot), the orchestrator (one per workspace, told of merge slots by notice) and the
//! sweeper (one per workspace, told of the Keep in mind notes to check by its `sweeper-pass` schedule). A bare
//! session has no profile.

use std::fmt;

use crate::vocab::TermId;

/// What a session's prompt after the common one is: none for a bare session.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    utoipa::ToSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    Lead,
    Worker,
    Documentalist,
    Reviewer,
    Orchestrator,
    Sweeper,
}

/// A session's role: what it may do, and the tools it sees. The main session is `Main` whatever its profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Main,
    Builder,
    Documentalist,
    Reviewer,
    Orchestrator,
    Sweeper,
}

impl Role {
    pub const ALL: [Role; 6] = [
        Role::Main,
        Role::Builder,
        Role::Documentalist,
        Role::Reviewer,
        Role::Orchestrator,
        Role::Sweeper,
    ];

    /// A session's profile as `caller::profile_in` reads it (and whether it is the main session); a session with no
    /// row is a builder.
    pub fn of(profile: Option<(Profile, bool)>) -> Role {
        match profile {
            Some((_, true)) => Role::Main,
            Some((Profile::Reviewer, _)) => Role::Reviewer,
            Some((Profile::Orchestrator, _)) => Role::Orchestrator,
            Some((Profile::Sweeper, _)) => Role::Sweeper,
            Some((Profile::Documentalist, _)) => Role::Documentalist,
            Some((Profile::Lead | Profile::Worker, false)) | None => Role::Builder,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Role::Main => "main",
            Role::Builder => "builder",
            Role::Documentalist => "documentalist",
            Role::Reviewer => "reviewer",
            Role::Orchestrator => "orchestrator",
            Role::Sweeper => "sweeper",
        }
    }
}

/// The prompt id of the Lead Personality: the voice the Lead reads after its System (`Profile::Lead.prompt_id()`).
pub const LEAD_PERSONALITY_PROMPT_ID: &str = "lead-personality";

impl Profile {
    pub const ALL: [Profile; 6] = [
        Profile::Lead,
        Profile::Worker,
        Profile::Documentalist,
        Profile::Reviewer,
        Profile::Orchestrator,
        Profile::Sweeper,
    ];

    /// The profiles overlord keeps one or more of by itself, in panel order: every place that lists the standing
    /// sessions reads them in it.
    pub const STANDING: [Profile; 3] = [Profile::Reviewer, Profile::Orchestrator, Profile::Sweeper];

    pub const fn name(self) -> &'static str {
        match self {
            Profile::Lead => "lead",
            Profile::Worker => "worker",
            Profile::Documentalist => "documentalist",
            Profile::Reviewer => "reviewer",
            Profile::Orchestrator => "orchestrator",
            Profile::Sweeper => "sweeper",
        }
    }

    pub fn parse(s: &str) -> Option<Profile> {
        Profile::ALL.into_iter().find(|p| p.name() == s)
    }

    /// The prompt id its template is overridden under: its `name()`, but the Lead's is its System (`lead-system`), the
    /// Lead Personality read after it (`swarm::stack::shipped_stack`).
    pub const fn prompt_id(self) -> &'static str {
        match self {
            Profile::Lead => "lead-system",
            Profile::Worker
            | Profile::Documentalist
            | Profile::Reviewer
            | Profile::Orchestrator
            | Profile::Sweeper => self.name(),
        }
    }

    /// The vocab term the panel titles it with.
    pub const fn term(self) -> TermId {
        match self {
            Profile::Lead => TermId::MainSession,
            Profile::Worker => TermId::Session,
            Profile::Documentalist => TermId::Documentalist,
            Profile::Reviewer => TermId::Reviewer,
            Profile::Orchestrator => TermId::Orchestrator,
            Profile::Sweeper => TermId::Sweeper,
        }
    }

    pub const fn icon(self) -> &'static str {
        match self {
            Profile::Lead => "🧭",
            Profile::Worker => "🛠️",
            Profile::Documentalist => "📝",
            Profile::Reviewer => "🔍",
            Profile::Orchestrator => "🚦",
            Profile::Sweeper => "🧹",
        }
    }

    /// Whether a session of it is keyed by an instance (reviewer: its slot).
    pub const fn instance(self) -> Option<&'static str> {
        match self {
            Profile::Reviewer => Some("slot"),
            Profile::Lead
            | Profile::Worker
            | Profile::Documentalist
            | Profile::Orchestrator
            | Profile::Sweeper => None,
        }
    }

    /// Whether a session of it holds tickets one at a time: a worker or a documentalist. The documentalist's tickets
    /// have no worktree, branch or pull request.
    pub const fn is_ticket_session(self) -> bool {
        matches!(self, Profile::Worker | Profile::Documentalist)
    }

    /// Whether its tickets run the delivery cycle (worktree and branch, commit, push, pull request, merge slot, review,
    /// merge): the worker's alone.
    pub const fn delivers(self) -> bool {
        matches!(self, Profile::Worker)
    }

    /// Whether overlord keeps sessions of it by itself (`STANDING`).
    pub const fn is_standing(self) -> bool {
        matches!(
            self,
            Profile::Reviewer | Profile::Orchestrator | Profile::Sweeper
        )
    }
}

impl fmt::Display for Profile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The home label its spawn gives it, the one a restore finds it by: `🔍 garden · reviewer:1` per instance.
pub fn profile_mark(profile: Profile, label: &str, instance: Option<&str>) -> String {
    let icon = profile.icon();
    match instance {
        None => format!("{icon} {label} · {profile}"),
        Some(instance) => format!("{icon} {label} · {profile}:{instance}"),
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use super::*;

    #[test]
    fn every_profile_parses_back_from_its_name_and_names_a_shipped_prompt() {
        for p in Profile::ALL {
            assert_eq!(Profile::parse(p.name()), Some(p));
            assert!(crate::prompts::def(p.prompt_id()).is_ok(), "{p}");
        }
        assert_eq!(serde_json::to_string(&Profile::Lead).unwrap(), "\"lead\"");
        assert_eq!(Profile::parse("main"), None);
    }

    #[test]
    fn standing_profiles_and_marks() {
        assert_eq!(
            profile_mark(Profile::Reviewer, "garden", Some("1")),
            "🔍 garden · reviewer:1"
        );
        assert!(Profile::STANDING.iter().all(|p| p.is_standing()));
        assert!(
            Profile::ALL
                .iter()
                .all(|p| p.is_standing() == Profile::STANDING.contains(p))
        );
    }

    #[test]
    fn only_the_worker_delivers_and_both_ticket_sessions_hold_tickets() {
        for p in Profile::ALL {
            assert_eq!(
                p.is_ticket_session(),
                matches!(p, Profile::Worker | Profile::Documentalist),
                "{p}"
            );
            assert_eq!(p.delivers(), p == Profile::Worker, "{p}");
        }
        assert!(!Profile::Documentalist.is_standing());
        assert_eq!(
            Profile::parse("documentalist"),
            Some(Profile::Documentalist)
        );
    }
}
