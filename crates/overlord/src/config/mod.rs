//! `src/config/*`: the settings library. `config get`'s rows (`settings`), their shape (`row`), the stored settings
//! later layers read theirs from (`stored`), the host-wide `overlordd.json` (`daemon`), the Secrets and Vocabulary
//! sections, the panel's flags, `MAIN_ONLY` and the own-verb child.

pub mod daemon;
pub mod guard_rule_rows;
pub mod layout;
pub mod own_verb;
pub mod panel;
pub mod prompt_rows;
pub mod row;
pub mod secret_rows;
pub mod settings;
pub mod stored;
pub mod vocab_rows;

pub use daemon::{DaemonFile, api_host, daemon_setting};
pub use own_verb::OwnVerb;
pub use panel::{internal_notices, scouts_paused, section_flags};
pub use row::{Section, Setting};
pub use settings::{
    Planned, Writer, control_kind, overlord_writes, plan_set, plan_unset, reread, set_setting,
    setting, settings, unset_setting, written_detail,
};

/// The setting prefixes whose rows only the user's own hand changes: what decides the guard and the merge ladder
/// (`guard.`, `merge.`), what every session runs with (`sessions.` MCP servers and skills, `prompt.` texts, `models.`,
/// `plugins.`), where data or code comes from or goes (`backup.`, `upgrade.`, `otel.`, `vigie.`, `vault.`, `github.`), who
/// may sign in (`auth.`) and the secrets (`secret.`). The bearer and every client token sit in files a session can read, so a write to one of these
/// through the API is the web session's (`Call::user_only`), and through a verb waits for the user's approval in
/// the panel (`crate::approvals`).
pub const USER_DECIDES_PREFIXES: [&str; 15] = [
    "guard.",
    "merge.",
    "sessions.",
    "prompt.",
    "models.",
    "plugins.",
    "backup.",
    "upgrade.",
    "otel.",
    "vigie.",
    "vault.",
    "secret.",
    "github.",
    "auth.",
    // What a node runs without asking its user: the node still asks them before it lets more run.
    "nodes.exec.",
];

/// Whether the setting `id` is one only the user's own hand changes ([`USER_DECIDES_PREFIXES`]).
pub fn user_decides(id: &str) -> bool {
    USER_DECIDES_PREFIXES
        .iter()
        .any(|prefix| id.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::user_decides;

    #[test]
    fn the_guard_merge_and_session_rows_are_the_users_and_timings_are_not() {
        for id in [
            "guard.push",
            "merge.admin",
            "sessions.mcp.worker",
            "prompt.x",
            "secret.host.k",
            "otel.endpoint",
            "github.token-source",
            "auth.google-client-id",
        ] {
            assert!(user_decides(id), "{id}");
        }
        for id in [
            "user.name",
            "supervisor.stuck-minutes",
            "panel.interval",
            "guardian",
            "merger.x",
        ] {
            assert!(!user_decides(id), "{id}");
        }
    }
}
