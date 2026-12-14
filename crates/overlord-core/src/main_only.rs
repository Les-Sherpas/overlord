//! The settings only the main session changes from the CLI, by prefix, and what its gate says:
//! whether merge slots are called (`merge.auto-merge`) and how long overlord's land may go without progress, whether
//! overlord upgrades itself, which panel sections show (`panel.section.todos` off pauses every scout), where and to whom backups
//! and the secrets store are sealed, the reviewer pool, the footprint model, where telemetry goes, and which Mimic every
//! model call goes to (`mimic.`) and which Vigie holds the to-dos (`vigie.`). The panel writes them in its own process (`direct`): the settings page
//! is the user's keypress. One list, read by the `config` verbs' gate and by the guard (layer 08), so a write the verb
//! refuses another session is refused by the guard too.
//!
//! The reduced product has no role switches: TS's `roles.` prefix is gone.

/// `(prefix, what a change under it does)`.
pub const MAIN_ONLY: [(&str, &str); 14] = [
    (
        "merge.",
        "changes whether merge slots are called, how long a land may go without progress, and whether overlord's land may merge past a blocking base branch policy",
    ),
    (
        "guard.",
        "changes whether a session may push to a protected branch",
    ),
    (
        "github.",
        "changes which GitHub account reads and merges each owner's repositories",
    ),
    (
        "ci-main.",
        "changes which repository's main CI overlordd watches and opens fix tickets for",
    ),
    ("upgrade.", "changes how overlord upgrades itself"),
    ("user.", "changes the name every prompt gives the user"),
    (
        "panel.section.",
        "changes which panel sections show, and whether the scouts run",
    ),
    ("backup.", "changes where backups go and what seals them"),
    ("reviewers.", "changes the reviewer pool"),
    ("footprint.", "changes the model that ranks commands"),
    ("otel.", "changes where overlordd sends its telemetry"),
    (
        "worktree.",
        "changes the command overlordd runs to make every ticket's worktree",
    ),
    (
        "mimic.",
        "changes where overlordd sends every model call, and with what key",
    ),
    (
        "vigie.",
        "changes whether the to-dos are on, where overlordd sends every to-do write, and with what token and key",
    ),
];

/// The `MAIN_ONLY` entry an id falls under.
pub fn main_only(id: &str) -> Option<(&'static str, &'static str)> {
    MAIN_ONLY
        .into_iter()
        .find(|(prefix, _)| id.starts_with(prefix))
}
