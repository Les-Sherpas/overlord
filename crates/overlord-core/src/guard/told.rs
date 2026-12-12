//! What a refusal of a main-session-only overlord verb (rule `overlord-main-verb`) tells the session: whose the verb
//! is, and what to do instead.
//!
//! Left out: the subject verbs the light ticket model drops (`set-state`, `waive`, `rewind`, `set-coordinator`), and
//! `COORDINATOR_TOLD` with the coordinator clause of the `dispatch`, `restart` and `set-model` rules (no coordinator
//! in the product).

use crate::json::is_js_space;

/// Each main-session-only verb (`rules/overlord` `MAIN_SWARM_VERBS`, `MAIN_SUBJECT_VERBS`, `RELAUNCH_VERBS`): whose it
/// is and what to do instead.
const MAIN_VERBS: [(&str, &str); 10] = [
    (
        "dispatch",
        "The main session dispatches tickets: message it what you found, and it dispatches the ticket.",
    ),
    (
        "spawn",
        "The main session spawns sessions: message it for the one you need.",
    ),
    ("retire", "The main session retires sessions."),
    (
        "admin-merge",
        "The merge guard records a `--admin` merge it let through by itself: never run it, it would forge the record.",
    ),
    (
        "push-record",
        "The merge guard records a push to a protected branch it let through by itself: never run it, it would forge the record.",
    ),
    ("create", "The user creates workspaces."),
    (
        "stop",
        "The main session stops the workspace, and restarts it: message it.",
    ),
    (
        "reassign",
        "The main session reassigns tickets: message it about a ticket you cannot finish.",
    ),
    ("restart", "The main session restarts sessions: message it."),
    (
        "set-model",
        "The main session switches a session's model: message it.",
    ),
];

/// What refusing `command`, an `overlord-main-verb` hit, tells: the rule of the first main-session-only verb it names;
/// `None` for none.
pub fn main_verb_told(command: &str) -> Option<&'static str> {
    command.split(is_js_space).find_map(|word| {
        MAIN_VERBS
            .iter()
            .find(|(verb, _)| *verb == word)
            .map(|(_, rule)| *rule)
    })
}

#[cfg(test)]
mod tests {
    use super::main_verb_told;

    #[test]
    fn names_the_first_main_only_verb() {
        assert_eq!(
            main_verb_told("overlord session restart --name Bob"),
            Some("The main session restarts sessions: message it.")
        );
        assert_eq!(main_verb_told("overlord subject set-state --slug s"), None);
        assert_eq!(main_verb_told("overlord status"), None);
    }
}
