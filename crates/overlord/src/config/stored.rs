//! `STORED`: the settings `config set` stores in the workspace's `settings` table, each
//! read where its code default used to be, as one typed table later layers read their setting from: a whole number at
//! or above its floor, one of its choices, or free text (empty clears it back to its default; `check` refuses a value
//! its reader could not use). `when` hides the row while another one is off; `options` describes each choice (a
//! submenu instead of a cycle).
//!
//! The reduced product has no role switches (`roles.{coordinator,researcher}.enabled`) and no step enforcement
//! (`roles.pipeline.enforce`): a TS row still stored under one of those ids is never read.
//! Nor has it AWS or GCP settings (`aws.*`, `gcp.*`): a row still stored under one of those ids is never read either.

use overlord_core::Error;
use overlord_core::json::{js_integer, js_trim, repr};
use overlord_db::Db;

use super::row::{
    Applies, Control, Enforce, PANEL_INTERVAL_DEFAULT, PanelFlag, Section, Setting, SettingOption,
    USAGE_RESET_DEFAULT, USAGE_RESETS, When, config_set, config_unset,
};
use crate::profile::Profile;
use crate::store::sessions::SCALE_IN_MINUTES;
use crate::store::stored::{
    forget_value, is_stored, store_value, stored_choice, stored_int, stored_text,
};
use crate::store::workspaces::assert_workspace;
use crate::vocab::{Say, TermId, Vocabulary, WordCase, a_word, word};

/// What a stored setting holds.
#[derive(Debug, Clone, Copy)]
pub enum StoredKind {
    /// A whole number from `min` to `max`.
    Int { fallback: i64, min: i64, max: i64 },
    /// One of `choices`.
    Choice {
        fallback: &'static str,
        choices: &'static [&'static str],
    },
    /// Free text; `check` refuses what its reader could not use; `empty` says what writing nothing means.
    Text {
        fallback: &'static str,
        check: Option<Check>,
        empty: Empty,
    },
}

/// What writing an empty text to a [`StoredKind::Text`] setting means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Empty {
    /// Its default back: the row is forgotten (a model left empty runs the default one).
    Default,
    /// A value of its own, stored as such (a role's access: no filter; a list: none of them). Only `unset` gives the
    /// default back: forgetting the row here would put back a default the person just emptied.
    Value,
}

/// A text setting's check: refuses a value its reader could not use.
pub type Check = fn(&str) -> Result<(), Error>;

/// One choice of a submenu row: its value, its label and what it does.
#[derive(Debug, Clone, Copy)]
pub struct StoredOption {
    pub value: &'static str,
    pub label: &'static str,
    pub description: &'static str,
}

/// One stored setting.
#[derive(Debug, Clone, Copy)]
pub struct StoredSpec {
    pub id: &'static str,
    pub section: Section,
    pub label: fn(&Vocabulary) -> String,
    pub note: fn(&Vocabulary) -> String,
    pub kind: StoredKind,
    /// Shown only while row `.0` reads `.1`.
    pub when: Option<(&'static str, &'static str)>,
    /// Each choice described: the row opens a submenu.
    pub options: &'static [StoredOption],
}

impl StoredSpec {
    /// Its code default, as the row's `default` shows it.
    pub fn fallback(&self) -> String {
        match self.kind {
            StoredKind::Int { fallback, .. } => fallback.to_string(),
            StoredKind::Choice { fallback, .. } | StoredKind::Text { fallback, .. } => {
                fallback.to_owned()
            }
        }
    }
}

// The ids later layers read.
pub const CAPACITY_SCALE_IN: &str = "capacity.scale-in";
pub const POOL_SIZE: &str = "reviewers.pool_size";
/// Minutes a review request may wait for a reviewer before the main session is told.
pub const QUEUE_SETTING: &str = "reviewers.queue-minutes";
pub const QUEUE_MINUTES: i64 = 5;
/// Minutes an idle reviewer may hold a review without a verdict before it is nudged, and again before the review is
/// taken back and handed to another reviewer.
pub const IDLE_HELD_SETTING: &str = "reviewers.idle-held-minutes";
pub const IDLE_HELD_MINUTES: i64 = 3;
/// Minutes a reviewer may keep working on one review before the pool nudges it to record its verdict (and the main
/// session is told), and again before the review is taken back and handed to another reviewer.
pub const WORKING_HELD_SETTING: &str = "reviewers.working-held-minutes";
pub const WORKING_HELD_MINUTES: i64 = 30;
pub const FOOTPRINT_MODEL: &str = "footprint.model";
/// The ticket watchers: one structured call every ~30 s per open ticket a session is on.
pub const WATCHERS_ENABLED: &str = "watchers.enabled";
pub const WATCHERS_INTERVAL: &str = "watchers.interval";
pub const WATCHERS_MODEL: &str = "watchers.model";
/// The interval a workspace stores nothing for: the ticket's ~30 s, plus the per-ticket jitter.
pub const WATCHERS_INTERVAL_DEFAULT: i64 = 30;
pub const WATCHERS_INTERVAL_MIN: i64 = 10;
/// Claude Sonnet 5.5 at low effort: strict tool use holds its answer to the schema, and the watcher calls it through Mimic.
pub const WATCHERS_MODEL_DEFAULT: &str = "mimic/claude-sonnet-5-5:low";
/// The chat navigator's titles (ticket chat-navigator): one short model call per batch of untitled messages, cached.
pub const TITLES_ENABLED: &str = "navigator.titles";
pub const TITLES_MODEL: &str = "navigator.model";
/// A cheap model for a few words per message.
pub const TITLES_MODEL_DEFAULT: &str = "mimic/claude-haiku-5-5";
/// User schedules: the model that reads a schedule written in words as a crontab expression (`cron::explain`).
pub const SCHEDULES_MODEL: &str = "schedules.model";
pub const SCHEDULES_MODEL_DEFAULT: &str = "mimic/claude-haiku-5-5";
/// The workspace's memory (`crate::memory`): `local` (the default) is the in-process hybrid index over the workspace's
/// own records, `hindsight` the remote Hindsight bank of `<agent dir>/mcp.json`, `off` nothing at all.
pub const MEMORY_BACKEND: &str = "memory.backend";
pub const MEMORY_BACKENDS: &[&str] = &["off", "local", "hindsight"];
pub const MEMORY_BACKEND_DEFAULT: &str = "local";
/// Whether the local memory also indexes the workspace's session transcripts (off by default: the curated records are
/// the signal).
pub const MEMORY_SESSIONS: &str = "memory.sessions";
/// Where the local memory's embeddings come from: `local` (fastembed, in-process), `api` (Mimic's `/v1/embeddings`)
/// or `off` (keyword search only).
pub const MEMORY_EMBEDDER: &str = "memory.embedder";
pub const MEMORY_EMBEDDERS: &[&str] = &["local", "api", "off"];
/// The model id the `api` embedder asks Mimic's `/v1/embeddings` for. The default is the model Mimic bundles.
pub const MEMORY_API_MODEL: &str = "memory.api-model";
pub const MEMORY_API_MODEL_DEFAULT: &str = "potion-base-8M";
/// Whether the local memory reranks its best hits with a local cross-encoder.
pub const MEMORY_RERANK: &str = "memory.rerank";
pub const STUCK_SETTING: &str = "supervisor.stuck-minutes";
/// Minutes a pull request's head may sit red with its session idle or waiting before the session is nudged, and the
/// same again before the main session hears.
pub const CI_RED_SETTING: &str = "supervisor.ci-red-minutes";
pub const CI_RED_MINUTES: i64 = 10;
/// Minutes a `run_process` run may sit with its process tree idle and its output silent before it reads hung.
pub const STALL_HUNG_SETTING: &str = "supervisor.stall.hung-minutes";
pub const STALL_HUNG_MINUTES: i64 = 10;
/// Minutes a working session may go without a commit, a note, a file change or watcher progress before it reads
/// stagnant.
pub const STALL_PROGRESS_SETTING: &str = "supervisor.stall.progress-minutes";
pub const STALL_PROGRESS_MINUTES: i64 = 15;
/// Minutes after a stagnation's notice before the main session is told once more that it still holds.
pub const STALL_ESCALATE_SETTING: &str = "supervisor.stall.escalate-minutes";
pub const STALL_ESCALATE_MINUTES: i64 = 15;
/// Placement of a ticket session on the central or a node (`overlord_core::placement`): minutes over which a task is
/// long and stays on the central, and the free disk under which a node takes no work by locality, capability or load.
pub const PLACEMENT_LONG_TASK_SETTING: &str = "nodes.placement.long-task-minutes";
pub const PLACEMENT_MIN_DISK_SETTING: &str = "nodes.placement.min-disk-free-gib";
/// How long overlord's land of a called slot may go without progress when the orchestrator names no time; each update
/// of the branch restarts it.
pub const TICKET_TTL_SETTING: &str = "merge.ticket-ttl-minutes";
/// Minutes a documentalist's ticket, which has no pull request, stays open while its session is idle, before overlord
/// closes it.
pub const DOCUMENTALIST_CLOSE_AFTER_IDLE_SETTING: &str = "tickets.documentalist_close_after_idle";
pub const DOCUMENTALIST_CLOSE_AFTER_IDLE_MINUTES: i64 = 60;
/// Whether overlord's land may merge a pull request GitHub's base branch policy blocks (skipping code-owner review), the
/// user's ladder (`crate::merge::admin_grants`): `on` never, `ask-every-time` after a yes on each pull request,
/// `ask-until-revoked` and `ask-once` after one on the repository (the first lapsing after [`ADMIN_MERGE_WINDOW`]
/// minutes), `off` always. Main only, so a session never loosens its own guard.
pub const ADMIN_MERGE: &str = "merge.admin";
/// The minutes an `ask-until-revoked` go lasts: 24 hours by default, the user's configuration.
pub const ADMIN_MERGE_WINDOW: &str = "merge.admin.window-minutes";
pub const ADMIN_MERGE_WINDOW_MINUTES: i64 = 24 * 60;
/// The levels of the user's ladders (`crate::merge::ladder`: `merge.admin`, `guard.push`), tightest first; each setting
/// is main-only (`crate::main_only`).
pub const LADDER_LEVELS: [&str; 5] = [
    "on",
    "ask-every-time",
    "ask-until-revoked",
    "ask-once",
    "off",
];
pub const LADDER_LEVEL_DEFAULT: &str = "on";
/// Who may `git push` to a protected branch (main, master, the remote's default), the user's ladder
/// (`crate::merge::push_grants`), on the same levels as [`ADMIN_MERGE`]: `on` refuses it always, `ask-every-time`
/// waits for a yes on each push, `ask-until-revoked` and `ask-once` for one on the branch (the first lapsing after
/// [`PROTECTED_PUSH_WINDOW`] minutes), `off` lets every plain push through. A force push and a branch deletion stay
/// refused at every level. Main only, so a session never loosens its own guard.
pub const PROTECTED_PUSH: &str = "guard.push";
/// The minutes an `ask-until-revoked` yes to push lasts: 24 hours by default.
pub const PROTECTED_PUSH_WINDOW: &str = "guard.push.window-minutes";
pub const PROTECTED_PUSH_WINDOW_MINUTES: i64 = 24 * 60;
/// Each `guard.push` level as the Merge section's submenu describes it.
const PROTECTED_PUSH_OPTIONS: &[StoredOption] = &[
    StoredOption {
        value: "on",
        label: "On",
        description: "Never: the guard refuses a push to a protected branch, and a pull request is the only way in.",
    },
    StoredOption {
        value: "ask-every-time",
        label: "Ask every time",
        description: "Refused until the user says yes to that branch for that session, and that yes is spent on its push.",
    },
    StoredOption {
        value: "ask-until-revoked",
        label: "Ask once until revoked",
        description: "A yes covers its branch for the window below, then lapses; the user may revoke it sooner.",
    },
    StoredOption {
        value: "ask-once",
        label: "Ask once",
        description: "A yes covers its branch until the user revokes it.",
    },
    StoredOption {
        value: "off",
        label: "Off",
        description: "Any plain push to a protected branch goes through, as the user's would; each is recorded.",
    },
];
/// Each level as the Merge section's submenu describes it.
const ADMIN_MERGE_OPTIONS: &[StoredOption] = &[
    StoredOption {
        value: "on",
        label: "On",
        description: "Never: a pull request the base branch policy blocks waits until the policy is met.",
    },
    StoredOption {
        value: "ask-every-time",
        label: "Ask every time",
        description: "Only after the user says yes to that pull request, and that yes is spent on its merge.",
    },
    StoredOption {
        value: "ask-until-revoked",
        label: "Ask once until revoked",
        description: "A yes covers its repository for the window below, then lapses; the user may revoke it sooner.",
    },
    StoredOption {
        value: "ask-once",
        label: "Ask once",
        description: "A yes covers its repository until the user revokes it.",
    },
    StoredOption {
        value: "off",
        label: "Off",
        description: "Overlord lands any blocked pull request past the policy, as the user would; the ticket records the skipped review.",
    },
];
/// Each `merge.auto-merge` option as the Merge section's submenu describes it.
const AUTO_MERGE_OPTIONS: &[StoredOption] = &[
    StoredOption {
        value: "yes",
        label: "Yes",
        description: "The orchestrator calls a ready merge slot, for any repository and base.",
    },
    StoredOption {
        value: "no",
        label: "No",
        description: "No slot is called: each waits for you.",
    },
    StoredOption {
        value: "ask",
        label: "Ask",
        description: "The orchestrator asks you before calling each slot, with its pull request, base and whether it deploys, and calls it only on your yes.",
    },
];
const AUTO_MERGE_CHOICES: [&str; 3] = ["yes", "no", "ask"];
pub const FALLBACK_SETTING: &str = "model.fallback";
pub const PANEL_INTERVAL: &str = "panel.interval";
pub const USAGE_RESET: &str = "panel.usage-reset";
pub const CHAT_NOTICES: &str = "chat.internal-notices";
/// The Chantiers card's files (`crate::chantiers`): the owner's chantiers markdown and the file a ticked step moves to.
pub const CHANTIERS_FILE: &str = "chantiers.file";
pub const CHANTIERS_DONE_FILE: &str = "chantiers.done-file";
pub const CHANTIERS_DEFAULT_SECTION: &str = "chantiers.default-section";
/// The day the weekly's weeks start on (`crate::chantiers::week_start`).
pub const CHANTIERS_WEEK_START: &str = "chantiers.week-start";
/// The workspace's kill switch for plugin screens (`crate::plugins::shown`).
pub const PLUGINS_ENABLED: &str = "plugins.enabled";

/// The reviewer pool's size when the workspace stores none.
pub const POOL_SIZE_DEFAULT: i64 = 3;
/// The footprint model when the workspace stores none.
pub const FOOTPRINT_DEFAULT: &str = "mimic/claude-haiku-5-5";
/// Minutes a change may wait to merge with no progress before the main session hears.
pub const STUCK_MINUTES: i64 = 15;
/// Minutes a land may go without progress when the workspace stores none, and the least and most a call may name.
pub const TICKET_TTL_MINUTES: i64 = 20;
pub const TICKET_TTL_MIN: i64 = 5;
pub const TICKET_TTL_MAX: i64 = 24 * 60;
/// The model a session falls back to on a provider refusal, and the value that turns the fallback off.
pub const FALLBACK_DEFAULT: &str = "mimic/auto-max";
pub const FALLBACK_OFF: &str = "off";

// ── The timeout policy ──────────────────────────────────────────────────────────────────────────────
//
// The timeouts page's 44 rows, each a real setting: the code default is what the page would set, the row's note is
// the reason it gives, and the constant below is what a reader falls back to. A reader holding the workspace's `Db`
// and key takes its own with `stored_int(&db, key, <ID>, <DEFAULT>)`; one holding neither (the node daemon, the bare
// CLI, `doctor`, the guard's runner, the secrets self-service, the Vigie inbox, the backup pruner, a lavish
// capability, the RPC compaction) reads the host-wide daemon row of the same name (`config/daemon.rs`).
/// A declared wait (`subject_wait`) may stay open this long before the ticket reads stalled again.
pub const WAIT_STALL_SETTING: &str = "supervisor.wait-stall-seconds";
pub const WAIT_STALL_SECONDS: i64 = 7200;
/// A held ticket with no activity (session write, commit, working session) this long is a stall.
pub const STALL_HELD_SETTING: &str = "supervisor.stall.held-ticket-seconds";
pub const STALL_HELD_SECONDS: i64 = 900;
/// A session idle this long on a held ticket is mailed its thread once, before any alert.
pub const TICKET_NUDGE_SETTING: &str = "supervisor.ticket-nudge-seconds";
pub const TICKET_NUDGE_SECONDS: i64 = 180;
/// A ticket opened this long with nothing from its session reads assigned-no-turn.
pub const NO_TURN_SETTING: &str = "supervisor.no-turn-seconds";
pub const NO_TURN_SECONDS: i64 = 600;
/// The same no-turn ticket turns red, and the main session is told, at this age.
pub const NO_TURN_RED_SETTING: &str = "supervisor.no-turn-red-seconds";
pub const NO_TURN_RED_SECONDS: i64 = 900;
/// An idle session on an open ticket is nudged once its last turn or claim is this old.
pub const IDLE_NUDGE_SETTING: &str = "supervisor.idle-nudge-minutes";
pub const IDLE_NUDGE_MINUTES: i64 = 10;
/// At most one idle nudge per session within this window, whatever the ticket.
pub const NUDGE_WINDOW_SETTING: &str = "supervisor.nudge-window-minutes";
pub const NUDGE_WINDOW_MINUTES: i64 = 15;
/// A ticket waiting on the main session's answer reminds the main session after this long, once per wait.
pub const MAIN_WAIT_REMIND_SETTING: &str = "supervisor.main-wait-remind-minutes";
pub const MAIN_WAIT_REMIND_MINUTES: i64 = 15;
/// A provider error older than this no longer counts as live for its session.
pub const INCIDENT_WINDOW_SETTING: &str = "supervisor.incident-window-seconds";
pub const INCIDENT_WINDOW_SECONDS: i64 = 900;
/// A session whose file has not grown this long, no tool call in flight, pane working, reads hung.
pub const STALL_HUNG_SESSION_SETTING: &str = "supervisor.stall.hung-session-seconds";
pub const STALL_HUNG_SESSION_SECONDS: i64 = 900;
/// Grace added on top of a tool call's own timeout before the call reads hung.
pub const TOOL_CALL_GRACE_SETTING: &str = "supervisor.tool-call-grace-seconds";
pub const TOOL_CALL_GRACE_SECONDS: i64 = 300;
/// The longest a main-session resume waits for its running turn to end before giving up.
pub const RESUME_SETTLE_SETTING: &str = "supervisor.resume-settle-seconds";
pub const RESUME_SETTLE_SECONDS: i64 = 600;
/// How often resuming the main session checks whether its turn has ended.
pub const RESUME_SETTLE_POLL_SETTING: &str = "supervisor.resume-settle-poll-ms";
pub const RESUME_SETTLE_POLL_MS: i64 = 250;
// Agent idleness (docs/specs/2026-12-17-agent-idleness.md): every stop leaves a record, or opens a broken-agent card.
/// A turn that ended with nothing declared opens its broken-agent card only after this long, so a wake in flight lands.
pub const GATE_GRACE_SETTING: &str = "idleness.gate-grace-seconds";
pub const GATE_GRACE_SECONDS: i64 = 20;
/// A reviewer holding a `wait-agent-review-done` or `wait-pool-review-done` review is checked for staleness this often.
pub const REVIEW_CHECK_SETTING: &str = "idleness.review-check-minutes";
pub const REVIEW_CHECK_MINUTES: i64 = 15;
/// Nudges a stale reviewer gets before its review becomes a broken-agent card.
pub const REVIEW_NUDGES_SETTING: &str = "idleness.review-nudges";
pub const REVIEW_NUDGES: i64 = 3;
/// A probe script's run is killed, and counts as broken, past this long.
pub const PROBE_TIMEOUT_SETTING: &str = "idleness.probe-timeout-seconds";
pub const PROBE_TIMEOUT_SECONDS: i64 = 60;
/// Consecutive broken runs after which a probe's card shows broken.
pub const PROBE_BROKEN_RUNS_SETTING: &str = "idleness.probe-broken-runs";
pub const PROBE_BROKEN_RUNS: i64 = 2;
/// The model patterns a broken-agent ladder's second rung moves a session to, first available first: the newest live
/// catalog model matching one. Empty skips the rung.
pub const RESCUE_MODELS_SETTING: &str = "idleness.rescue-models";
pub const RESCUE_MODELS: &str = "deepseek*flash, glm*flash";
/// A reviewer slot whose spawn failed waits this long before the next try.
pub const SPAWN_BACKOFF_SETTING: &str = "reviewers.spawn-backoff-seconds";
pub const SPAWN_BACKOFF_SECONDS: i64 = 600;
/// Retry spacing after a failed spawn while a review is already waiting past queue-minutes.
pub const STARVED_BACKOFF_SETTING: &str = "reviewers.starved-backoff-seconds";
pub const STARVED_BACKOFF_SECONDS: i64 = 60;
/// Watcher history older than this is pruned.
pub const WATCHER_HISTORY_SETTING: &str = "watchers.history-days";
pub const WATCHER_HISTORY_DAYS: i64 = 30;
/// A callable merge slot's orchestrator idle this long is nudged.
pub const CALLABLE_NUDGE_SETTING: &str = "merge.callable-nudge-seconds";
pub const CALLABLE_NUDGE_SECONDS: i64 = 600;
/// Same slot idle this long: the main session gets a Keep in mind pin.
pub const CALLABLE_PIN_SETTING: &str = "merge.callable-pin-seconds";
pub const CALLABLE_PIN_SECONDS: i64 = 900;
/// A pushed main commit with no check after this long counts as having no pipeline.
pub const CI_STALE_AFTER_SETTING: &str = "ci-main.stale-after-seconds";
pub const CI_STALE_AFTER_SECONDS: i64 = 900;
/// A Keep in mind note with no end condition lives this long.
pub const NOTE_TTL_SETTING: &str = "pins.note-ttl-days";
pub const NOTE_TTL_DAYS: i64 = 1;
/// A document pin lives this long unless --expires says otherwise.
pub const DOC_TTL_SETTING: &str = "pins.doc-ttl-days";
pub const DOC_TTL_DAYS: i64 = 7;
/// A note ending on a pull request lives this long unless --expires says otherwise.
pub const PR_TTL_SETTING: &str = "pins.pr-ttl-days";
pub const PR_TTL_DAYS: i64 = 30;
/// Lavish artifacts are kept this long.
pub const LAVISH_KEEP_SETTING: &str = "lavish.keep-seconds";
pub const LAVISH_KEEP_SECONDS: i64 = 2_592_000;

const ON_OFF: &[&str] = &["on", "off"];

const fn int(fallback: i64, min: i64) -> StoredKind {
    StoredKind::Int {
        fallback,
        min,
        max: i64::MAX,
    }
}

const fn choice(fallback: &'static str, choices: &'static [&'static str]) -> StoredKind {
    StoredKind::Choice { fallback, choices }
}

const fn text(fallback: &'static str) -> StoredKind {
    StoredKind::Text {
        fallback,
        check: None,
        empty: Empty::Default,
    }
}

/// A file path: absolute or `~/…`, empty when the feature is not used.
const fn path_text() -> StoredKind {
    StoredKind::Text {
        fallback: "",
        check: Some(crate::chantiers::check_path),
        empty: Empty::Value,
    }
}

const fn section_text() -> StoredKind {
    StoredKind::Text {
        fallback: crate::chantiers::DEFAULT_SECTION,
        check: Some(crate::chantiers::check_section),
        empty: Empty::Default,
    }
}

/// A comma list whose empty value means none of them, not its default.
const fn list_text(fallback: &'static str) -> StoredKind {
    StoredKind::Text {
        fallback,
        check: None,
        empty: Empty::Value,
    }
}

const fn plain(id: &'static str, section: Section, kind: StoredKind) -> StoredSpec {
    StoredSpec {
        id,
        section,
        label: |_| String::new(),
        note: |_| String::new(),
        kind,
        when: None,
        options: &[],
    }
}

const fn mcp_servers_spec(profile: Profile) -> StoredSpec {
    plain(
        crate::session_access::mcp_setting_id(profile),
        Section::Roles,
        StoredKind::Text {
            fallback: crate::session_access::mcp_default(profile),
            check: Some(crate::session_access::check),
            empty: Empty::Value,
        },
    )
}

const fn skills_spec(profile: Profile) -> StoredSpec {
    plain(
        crate::session_access::skills_setting_id(profile),
        Section::Roles,
        StoredKind::Text {
            fallback: crate::session_access::skills_default(profile),
            check: Some(crate::session_access::check),
            empty: Empty::Value,
        },
    )
}

const fn browser_spec(profile: Profile) -> StoredSpec {
    plain(
        crate::browser::setting_id(profile),
        Section::Roles,
        choice(crate::browser::default_for(profile), ON_OFF),
    )
}

fn role_word(v: &Vocabulary, profile: Profile) -> String {
    match profile {
        Profile::Lead => word(v, TermId::MainSession, Say::ONE),
        Profile::Orchestrator => word(v, TermId::Orchestrator, Say::ONE),
        Profile::Reviewer => word(v, TermId::Reviewer, Say::MANY),
        Profile::Worker => word(v, TermId::Session, Say::MANY),
        Profile::Documentalist => word(v, TermId::Documentalist, Say::MANY),
    }
}

fn many(v: &Vocabulary, id: TermId) -> String {
    word(v, id, Say::MANY)
}

/// What turning each panel section off does, beyond hiding it.
fn flag_note(flag: PanelFlag, v: &Vocabulary) -> String {
    match flag {
        PanelFlag::Roles => {
            "Off hides them on their page; the schedules and jobs keep running.".to_owned()
        }
        PanelFlag::Pins => format!(
            "Off hides the {} jobs' {} under the Inbox and the {}'s in the Brief.",
            word(v, TermId::Workspace, Say::ONE),
            many(v, TermId::Pin),
            word(v, TermId::MainSession, Say::ONE)
        ),
        PanelFlag::Todos => format!(
            "Off hides the Inbox's {} and pauses every {}: no {} starts, and one already running sends nothing. On resumes them where they left off. Only while Vigie is on (Settings → Integrations).",
            many(v, TermId::Todo),
            word(v, TermId::Scout, Say::ONE),
            word(v, TermId::Scan, Say::ONE)
        ),
        PanelFlag::Progress => format!(
            "Off (the default) hides the Progress column of the {} table and the Progress row of a {}'s panel. On shows the watcher's progress bar and its confidence.",
            many(v, TermId::Ticket),
            word(v, TermId::Ticket, Say::ONE)
        ),
    }
}

/// The heading each flagged section draws, in the workspace's words, sentence case as a row label reads it.
fn flag_heading(flag: PanelFlag, v: &Vocabulary) -> String {
    let sentence_many = Say::many_case(WordCase::Sentence);
    match flag {
        PanelFlag::Roles => word(v, TermId::SpecialRoles, sentence_many),
        PanelFlag::Pins => word(v, TermId::Pinned, sentence_many),
        PanelFlag::Todos => word(v, TermId::Todo, sentence_many),
        PanelFlag::Progress => "Progress".to_owned(),
    }
}

macro_rules! flag_spec {
    ($flag:expr) => {
        StoredSpec {
            label: |v| format!("Show {}", flag_heading($flag, v)),
            note: |v| flag_note($flag, v),
            ..plain($flag.id(), Section::Panel, choice($flag.fallback(), ON_OFF))
        }
    };
}

/// Every stored setting this layer and the later ones read, by id. The order is the table's; `config get`'s order is
/// its slots'.
pub const STORED: &[StoredSpec] = &[
    StoredSpec {
        label: |_| "Your name".to_owned(),
        note: |v| {
            format!(
                "What the prompts call you. Empty: the {} asks you for it in conversation. One name holds in every {}.",
                word(v, TermId::MainSession, Say::ONE),
                word(v, TermId::Workspace, Say::ONE)
            )
        },
        ..plain(
            crate::vocab::USER_NAME_SETTING,
            Section::Roles,
            StoredKind::Text {
                fallback: "",
                check: Some(crate::vocab::check_user_name),
                empty: Empty::Default,
            },
        )
    },
    StoredSpec {
        label: |v| {
            format!(
                "Suggest retiring {} {} for (minutes)",
                a_word(v, TermId::Session, false),
                word(v, TermId::Idle, Say::ONE)
            )
        },
        note: |v| {
            format!(
                "{} {} this long is marked as one to retire; nothing is retired by itself.",
                a_word(v, TermId::Session, true),
                word(v, TermId::Idle, Say::ONE)
            )
        },
        ..plain(
            CAPACITY_SCALE_IN,
            Section::Sessions,
            int(SCALE_IN_MINUTES, 1),
        )
    },
    StoredSpec {
        label: |_| "Stalled run: minutes idle and silent before it reads hung".to_owned(),
        note: |v| {
            format!(
                "A `run_process` run that uses almost no CPU and prints nothing this long is reported to the {} once, with its last output. A compile or test that works never reads hung.",
                word(v, TermId::MainSession, Say::ONE)
            )
        },
        ..plain(
            STALL_HUNG_SETTING,
            Section::Supervision,
            int(STALL_HUNG_MINUTES, 1),
        )
    },
    StoredSpec {
        label: |v| {
            format!(
                "Stalled {}: minutes working with nothing to show",
                word(v, TermId::Session, Say::ONE)
            )
        },
        note: |v| {
            format!(
                "{} working this long without a commit, a note, a worktree change or watcher progress is reported to the {} once.",
                a_word(v, TermId::Session, true),
                word(v, TermId::MainSession, Say::ONE)
            )
        },
        ..plain(
            STALL_PROGRESS_SETTING,
            Section::Supervision,
            int(STALL_PROGRESS_MINUTES, 1),
        )
    },
    StoredSpec {
        label: |_| "Stalled: minutes before the one reminder".to_owned(),
        note: |v| {
            format!(
                "A stall still there this long after its notice is reported to the {} once more.",
                word(v, TermId::MainSession, Say::ONE)
            )
        },
        ..plain(
            STALL_ESCALATE_SETTING,
            Section::Supervision,
            int(STALL_ESCALATE_MINUTES, 1),
        )
    },
    StoredSpec {
        label: |_| "Nodes: minutes over which a task runs on the server".to_owned(),
        note: |v| {
            format!(
                "{} expected to take longer, or marked durable, runs on this server rather than on a node, unless you name the node.",
                a_word(v, TermId::Ticket, true)
            )
        },
        ..plain(
            PLACEMENT_LONG_TASK_SETTING,
            Section::Nodes,
            int(overlord_core::placement::LONG_TASK_MINUTES_DEFAULT, 1),
        )
    },
    StoredSpec {
        label: |_| "Nodes: least free disk to take work (GiB)".to_owned(),
        note: |_| {
            "A node with less free disk is passed over when work is placed, unless you name it."
                .to_owned()
        },
        ..plain(
            PLACEMENT_MIN_DISK_SETTING,
            Section::Nodes,
            int(overlord_core::placement::MIN_DISK_FREE_GIB_DEFAULT, 0),
        )
    },
    StoredSpec {
        label: |_| "Nodes: generated content a replica leaves behind".to_owned(),
        note: |_| {
            "A path a node's replica never copies: git ignores it and it matches one of these globs. A JSON list of {\"glob\", \"kind\"}, kind build_output, dependencies or cache; every other file travels, secrets included. Empty: every file travels."
                .to_owned()
        },
        ..plain(
            crate::node::replica::GENERATED_SETTING,
            Section::Nodes,
            StoredKind::Text {
                fallback: crate::node::replica::GENERATED_DEFAULT,
                check: Some(crate::node::replica::check_generated),
                empty: Empty::Value,
            },
        )
    },
    StoredSpec {
        label: |_| "Nodes: where a vault grant goes first".to_owned(),
        note: |_| {
            "Node names, comma-separated: a credential grant goes to the first of them that is online and can grant the password manager asked for, then to any other such node by id. Empty: by node id alone."
                .to_owned()
        },
        ..plain(
            crate::vault::route::NODE_PREFERENCE_SETTING,
            Section::Nodes,
            StoredKind::Text {
                fallback: "",
                check: Some(crate::vault::route::check_preference),
                empty: Empty::Default,
            },
        )
    },
    StoredSpec {
        label: |v| {
            format!(
                "{} in the pool",
                word(v, TermId::Reviewer, Say::many_case(WordCase::Title))
            )
        },
        note: |v| {
            format!(
                "{} are started or retired to keep this many; a busy one finishes its review first. Each review goes to the least busy one.",
                word(v, TermId::Reviewer, Say::many_case(WordCase::Sentence))
            )
        },
        ..plain(POOL_SIZE, Section::Sessions, int(POOL_SIZE_DEFAULT, 1))
    },
    StoredSpec {
        label: |v| {
            format!(
                "{} queue: minutes before the report",
                word(v, TermId::Reviewer, Say::case(WordCase::Title))
            )
        },
        note: |v| {
            format!(
                "A review waiting this long for a {} is reported to the {} once. A review pinned to a {} goes to that one and never waits for an idle one.",
                word(v, TermId::Reviewer, Say::ONE),
                word(v, TermId::MainSession, Say::ONE),
                word(v, TermId::Reviewer, Say::ONE)
            )
        },
        ..plain(QUEUE_SETTING, Section::Sessions, int(QUEUE_MINUTES, 1))
    },
    StoredSpec {
        label: |v| {
            format!(
                "{} idle on a review: minutes before the nudge",
                word(v, TermId::Reviewer, Say::case(WordCase::Title))
            )
        },
        note: |v| {
            format!(
                "{} idle on a review with no verdict this long is told to record it. After the same time again, the review returns to the queue and the {} is told once.",
                a_word(v, TermId::Reviewer, true),
                word(v, TermId::MainSession, Say::ONE)
            )
        },
        ..plain(
            IDLE_HELD_SETTING,
            Section::Sessions,
            int(IDLE_HELD_MINUTES, 1),
        )
    },
    StoredSpec {
        label: |v| {
            format!(
                "{} working on one review: minutes before the nudge",
                word(v, TermId::Reviewer, Say::case(WordCase::Title))
            )
        },
        note: |v| {
            format!(
                "{} still on one review this long is told to record its verdict, and reported to the {} once, and again after the delay of \"Stalled: minutes before the one reminder\". After the same time again with still no verdict, the review returns to the queue and the {} is told once.",
                a_word(v, TermId::Reviewer, true),
                word(v, TermId::MainSession, Say::ONE),
                word(v, TermId::MainSession, Say::ONE)
            )
        },
        ..plain(
            WORKING_HELD_SETTING,
            Section::Sessions,
            int(WORKING_HELD_MINUTES, 1),
        )
    },
    StoredSpec {
        label: |_| "Model that orders build and test commands".to_owned(),
        note: |v| {
            format!(
                "Estimates the CPU and memory of each repository's build and test commands, so the {}' runs of them queue by that estimate.",
                many(v, TermId::Session)
            )
        },
        ..plain(FOOTPRINT_MODEL, Section::Models, text(FOOTPRINT_DEFAULT))
    },
    StoredSpec {
        label: |v| format!("MCP servers of the {}", role_word(v, Profile::Lead)),
        ..mcp_servers_spec(Profile::Lead)
    },
    StoredSpec {
        label: |v| format!("Skills of the {}", role_word(v, Profile::Lead)),
        ..skills_spec(Profile::Lead)
    },
    StoredSpec {
        label: |v| format!("MCP servers of the {}", role_word(v, Profile::Orchestrator)),
        ..mcp_servers_spec(Profile::Orchestrator)
    },
    StoredSpec {
        label: |v| format!("Skills of the {}", role_word(v, Profile::Orchestrator)),
        ..skills_spec(Profile::Orchestrator)
    },
    StoredSpec {
        label: |v| format!("MCP servers of the {}", role_word(v, Profile::Reviewer)),
        ..mcp_servers_spec(Profile::Reviewer)
    },
    StoredSpec {
        label: |v| format!("Skills of the {}", role_word(v, Profile::Reviewer)),
        ..skills_spec(Profile::Reviewer)
    },
    StoredSpec {
        label: |v| format!("MCP servers of the {}", role_word(v, Profile::Worker)),
        ..mcp_servers_spec(Profile::Worker)
    },
    StoredSpec {
        label: |v| format!("Skills of the {}", role_word(v, Profile::Worker)),
        ..skills_spec(Profile::Worker)
    },
    StoredSpec {
        label: |v| {
            format!(
                "MCP servers of the {}",
                role_word(v, Profile::Documentalist)
            )
        },
        ..mcp_servers_spec(Profile::Documentalist)
    },
    StoredSpec {
        label: |v| format!("Skills of the {}", role_word(v, Profile::Documentalist)),
        note: |_| {
            "Empty: every skill, `research` and `cite-or-refuse` included (the documentalist's truth-first work runs on them). The other profiles deny those two by default."
                .to_owned()
        },
        ..skills_spec(Profile::Documentalist)
    },
    StoredSpec {
        label: |v| format!("Server browser of the {}", role_word(v, Profile::Lead)),
        note: |_| {
            "On: its sessions drive the server's Chrome, which stays signed in between sessions, through omp's browser tool; you watch and take over its tabs in the Browser page. Off: they do not get it. Takes effect when a session starts."
                .to_owned()
        },
        ..browser_spec(Profile::Lead)
    },
    StoredSpec {
        label: |v| {
            format!(
                "Server browser of the {}",
                role_word(v, Profile::Orchestrator)
            )
        },
        note: |_| {
            "On: its sessions drive the server's Chrome, which stays signed in between sessions, through omp's browser tool; you watch and take over its tabs in the Browser page. Off: they do not get it. Takes effect when a session starts."
                .to_owned()
        },
        ..browser_spec(Profile::Orchestrator)
    },
    StoredSpec {
        label: |v| format!("Server browser of the {}", role_word(v, Profile::Reviewer)),
        note: |_| {
            "On: its sessions drive the server's Chrome, which stays signed in between sessions, through omp's browser tool; you watch and take over its tabs in the Browser page. Off: they do not get it. Takes effect when a session starts."
                .to_owned()
        },
        ..browser_spec(Profile::Reviewer)
    },
    StoredSpec {
        label: |v| format!("Server browser of the {}", role_word(v, Profile::Worker)),
        note: |_| {
            "On: its sessions drive the server's Chrome, which stays signed in between sessions, through omp's browser tool; you watch and take over its tabs in the Browser page. Off: they do not get it. Takes effect when a session starts."
                .to_owned()
        },
        ..browser_spec(Profile::Worker)
    },
    StoredSpec {
        label: |v| {
            format!(
                "Server browser of the {}",
                role_word(v, Profile::Documentalist)
            )
        },
        note: |_| {
            "On: its sessions drive the server's Chrome, which stays signed in between sessions, through omp's browser tool; you watch and take over its tabs in the Browser page. Off: they do not get it. Takes effect when a session starts."
                .to_owned()
        },
        ..browser_spec(Profile::Documentalist)
    },
    StoredSpec {
        label: |_| "Watch open tickets".to_owned(),
        note: |_| {
            "On (the default): each ticket a session is on gets a watcher that reads its conversation at the interval below and keeps its progress state. Off: watchers stop; the panel keeps the last state, stale.".to_owned()
        },
        ..plain(WATCHERS_ENABLED, Section::Sessions, choice("on", ON_OFF))
    },
    StoredSpec {
        label: |_| "Watchers: seconds between runs".to_owned(),
        note: |_| {
            "How long between a ticket's watcher runs. Shorter keeps progress fresher and calls the model more often.".to_owned()
        },
        ..plain(
            WATCHERS_INTERVAL,
            Section::Sessions,
            int(WATCHERS_INTERVAL_DEFAULT, WATCHERS_INTERVAL_MIN),
        )
    },
    StoredSpec {
        label: |_| "Watchers: model".to_owned(),
        note: |_| {
            "The model every ticket's watcher reads with, through Mimic; empty uses the default. It must support tool calls.".to_owned()
        },
        ..plain(
            WATCHERS_MODEL,
            Section::Models,
            StoredKind::Text {
                fallback: WATCHERS_MODEL_DEFAULT,
                check: Some(crate::watcher::call::check_model),
                empty: Empty::Default,
            },
        )
    },
    StoredSpec {
        label: |_| "Chat navigator: model-written titles".to_owned(),
        note: |_| {
            "On (the default): the chat's contents and minimap title each message with a few words a model writes once. Off: they show the message's first sentence, cut short.".to_owned()
        },
        ..plain(TITLES_ENABLED, Section::Panel, choice("on", ON_OFF))
    },
    StoredSpec {
        label: |_| "Chat navigator: model".to_owned(),
        note: |_| {
            "The model that writes the chat navigator's titles; empty uses the built-in cheap default. Changing it titles only new messages.".to_owned()
        },
        ..plain(TITLES_MODEL, Section::Models, text(TITLES_MODEL_DEFAULT))
    },
    StoredSpec {
        label: |_| "Schedules: model".to_owned(),
        note: |_| {
            "The model that reads a schedule written in words (\"every weekday at 9am\") as a crontab expression; empty uses the built-in cheap default. A text that is already cron skips it.".to_owned()
        },
        ..plain(
            SCHEDULES_MODEL,
            Section::Models,
            text(SCHEDULES_MODEL_DEFAULT),
        )
    },
    StoredSpec {
        label: |_| "Workspace memory".to_owned(),
        note: |v| {
            format!(
                "What a dispatch recalls and `overlord memory` reads and writes. Local (the default) indexes this workspace's tickets, notes and pins in overlord's database; Hindsight uses the `hindsight` MCP server's bank; Off turns memory off, and the {} memory tools refuse.",
                many(v, TermId::Session)
            )
        },
        options: &[
            StoredOption {
                value: "local",
                label: "Local",
                description: "In-process keyword and meaning search over this workspace's own records",
            },
            StoredOption {
                value: "hindsight",
                label: "Hindsight",
                description: "The remote Hindsight bank named by the hindsight MCP server",
            },
            StoredOption {
                value: "off",
                label: "Off",
                description: "No memory: nothing indexed, nothing recalled",
            },
        ],
        ..plain(
            MEMORY_BACKEND,
            Section::Memory,
            choice(MEMORY_BACKEND_DEFAULT, MEMORY_BACKENDS),
        )
    },
    StoredSpec {
        label: |v| {
            format!(
                "Memory: index the {} transcripts",
                word(v, TermId::Session, Say::ONE)
            )
        },
        note: |_| {
            "Off (the default): only tickets, their notes and Keep in mind pins are indexed. On: each message a session wrote or was sent is indexed too, at each ticket close and by `overlord memory init`.".to_owned()
        },
        when: Some((MEMORY_BACKEND, "local")),
        ..plain(MEMORY_SESSIONS, Section::Memory, choice("off", ON_OFF))
    },
    StoredSpec {
        label: |_| "Memory: embeddings".to_owned(),
        note: |_| {
            "How records are searched by meaning. Local (the default) runs a small model on the CPU, downloaded once; API sends every indexed text to Mimic's /v1/embeddings; Off uses keywords only. With no model or key, search falls back to keywords.".to_owned()
        },
        options: &[
            StoredOption {
                value: "local",
                label: "Local",
                description: "BGE small, in-process on the CPU",
            },
            StoredOption {
                value: "api",
                label: "API",
                description: "Mimic's /v1/embeddings",
            },
            StoredOption {
                value: "off",
                label: "Off",
                description: "Keyword search only",
            },
        ],
        when: Some((MEMORY_BACKEND, "local")),
        ..plain(
            MEMORY_EMBEDDER,
            Section::Memory,
            choice("local", MEMORY_EMBEDDERS),
        )
    },
    StoredSpec {
        label: |_| "Memory: API embedding model".to_owned(),
        note: |_| {
            "The model id asked of Mimic's /v1/embeddings; empty uses Mimic's bundled model. Changing it embeds the workspace's records again at the next index pass.".to_owned()
        },
        when: Some((MEMORY_EMBEDDER, "api")),
        ..plain(
            MEMORY_API_MODEL,
            Section::Memory,
            text(MEMORY_API_MODEL_DEFAULT),
        )
    },
    StoredSpec {
        label: |_| "Memory: rerank the best hits".to_owned(),
        note: |_| {
            "On (the default): a small local model reorders the best hits, downloaded once by `overlord memory init`. Without it, recall keeps the keyword and meaning order.".to_owned()
        },
        when: Some((MEMORY_BACKEND, "local")),
        ..plain(MEMORY_RERANK, Section::Memory, choice("on", ON_OFF))
    },
    StoredSpec {
        label: |v| {
            format!(
                "Stuck waiting to merge: minutes before the {} hears",
                word(v, TermId::MainSession, Say::ONE)
            )
        },
        note: |v| {
            format!(
                "A change waiting for its merge with no progress this long is reported to the {} once, with what holds it.",
                word(v, TermId::MainSession, Say::ONE)
            )
        },
        ..plain(STUCK_SETTING, Section::Merge, int(STUCK_MINUTES, 1))
    },
    StoredSpec {
        label: |v| {
            format!(
                "Red CI left alone: minutes before its {} is nudged",
                word(v, TermId::Session, Say::ONE)
            )
        },
        note: |v| {
            format!(
                "A pull request whose checks failed this long, with its {} idle or waiting and no check running, gets one nudge naming them; the same time later the {} is told once.",
                word(v, TermId::Session, Say::ONE),
                word(v, TermId::MainSession, Say::ONE)
            )
        },
        ..plain(CI_RED_SETTING, Section::Merge, int(CI_RED_MINUTES, 1))
    },
    StoredSpec {
        label: |_| "Auto-merge".to_owned(),
        note: |_| {
            "Whether the orchestrator calls a ready merge slot: yes, for any repository and base; no, never (each slot waits for you); ask, only after you approved that slot. Applies from the next call.".to_owned()
        },
        options: AUTO_MERGE_OPTIONS,
        ..plain(
            crate::merge::policy::AUTO_MERGE,
            Section::Merge,
            choice(
                crate::merge::policy::AUTO_MERGE_DEFAULT.as_str(),
                &AUTO_MERGE_CHOICES,
            ),
        )
    },
    StoredSpec {
        label: |_| "Land past the base branch policy (skips code-owner review)".to_owned(),
        note: |_| {
            "Whether overlord's land may merge a called pull request that GitHub's base branch policy blocks (a required \
             code-owner review). On: never; the slot waits until the policy is met. Ask every time: only after the user \
             says yes to that pull request, which its merge spends. Ask once until revoked: one yes covers the \
             repository until it lapses (the window below) or is revoked. Ask once: the same, never lapsing. Off: \
             always, and its ticket records that the review was skipped. No session ever merges itself: `gh pr merge` \
             is refused to all."
                .to_owned()
        },
        options: ADMIN_MERGE_OPTIONS,
        ..plain(
            ADMIN_MERGE,
            Section::Merge,
            choice(LADDER_LEVEL_DEFAULT, &LADDER_LEVELS),
        )
    },
    StoredSpec {
        label: |_| "Ask once until revoked: minutes a yes lasts".to_owned(),
        note: |_| {
            "An `ask until revoked` yes covers its repository this many minutes and then lapses, until the user revokes \
             it sooner; `ask once` never lapses."
                .to_owned()
        },
        when: Some((ADMIN_MERGE, "ask-until-revoked")),
        ..plain(
            ADMIN_MERGE_WINDOW,
            Section::Merge,
            int(ADMIN_MERGE_WINDOW_MINUTES, 1),
        )
    },
    StoredSpec {
        label: |_| "`git push` to a protected branch (main, master, the default)".to_owned(),
        note: |_| {
            "On: refused, always. Ask every time: refused until the user says yes to that branch for that session, \
             which its push spends. Ask once until revoked: one yes covers the branch until it lapses (the window below) \
             or is revoked. Ask once: the same, never lapsing. Off: any plain push goes through, and each is recorded. A \
             session asks with `merge push request`; the main session gives the yes on your word. A force push and a \
             branch deletion stay refused at every level."
                .to_owned()
        },
        options: PROTECTED_PUSH_OPTIONS,
        ..plain(
            PROTECTED_PUSH,
            Section::Merge,
            choice(LADDER_LEVEL_DEFAULT, &LADDER_LEVELS),
        )
    },
    StoredSpec {
        label: |_| "Push ask once until revoked: minutes a yes lasts".to_owned(),
        note: |_| {
            "An `ask until revoked` yes to push covers its branch this many minutes and then lapses, unless the user \
             revokes it sooner; `ask once` never lapses."
                .to_owned()
        },
        when: Some((PROTECTED_PUSH, "ask-until-revoked")),
        ..plain(
            PROTECTED_PUSH_WINDOW,
            Section::Merge,
            int(PROTECTED_PUSH_WINDOW_MINUTES, 1),
        )
    },
    StoredSpec {
        label: |_| "Minutes a land may go without progress".to_owned(),
        note: |_| {
            "How long overlord's land of a called slot may go without progress before the call expires, unless the orchestrator extends it. Each update of the branch restarts it."
                .to_owned()
        },
        ..plain(
            TICKET_TTL_SETTING,
            Section::Merge,
            StoredKind::Int {
                fallback: TICKET_TTL_MINUTES,
                min: TICKET_TTL_MIN,
                max: TICKET_TTL_MAX,
            },
        )
    },
    StoredSpec {
        label: |_| "Checks a call ignores".to_owned(),
        note: |_| {
            "Check names that never keep a slot from being called or landed, comma separated, case-insensitive; `*` stays inside a `/` segment. Empty by default: every check gates.".to_owned()
        },
        ..plain(
            crate::merge::gh::IGNORED_CHECKS,
            Section::Merge,
            list_text(crate::merge::gh::IGNORED_CHECKS_DEFAULT),
        )
    },
    StoredSpec {
        label: |v| {
            format!(
                "Minutes a {} stays open while its {} is idle",
                word(v, TermId::Documentalist, Say::ONE),
                word(v, TermId::Session, Say::ONE)
            )
        },
        note: |v| {
            format!(
                "A {} has no pull request to merge, so overlord closes its {} once its {} was idle this long, unless it closed it first. The {} is retired with it.",
                word(v, TermId::Documentalist, Say::ONE),
                word(v, TermId::Ticket, Say::ONE),
                word(v, TermId::Session, Say::ONE),
                word(v, TermId::Session, Say::ONE)
            )
        },
        ..plain(
            DOCUMENTALIST_CLOSE_AFTER_IDLE_SETTING,
            Section::Sessions,
            int(DOCUMENTALIST_CLOSE_AFTER_IDLE_MINUTES, 1),
        )
    },
    StoredSpec {
        label: |_| "GitHub accounts".to_owned(),
        note: |_| {
            "The `gh` account that reads and merges each owner's repositories, as `owner=account` pairs, comma separated (`acme=octocat,widgets=hubot`; owners in any case). An owner not listed uses the active `gh` account.".to_owned()
        },
        ..plain(
            crate::merge::policy::GITHUB_ACCOUNTS,
            Section::Merge,
            StoredKind::Text {
                fallback: "",
                check: Some(crate::merge::policy::check_accounts),
                empty: Empty::Default,
            },
        )
    },
    StoredSpec {
        label: |_| "Your GitHub login".to_owned(),
        note: |_| {
            "Your own GitHub login on this host (octocat): the only account overlord merges a pull request as past its base branch policy when Admin merges allows it, and it must be signed in to `gh` here. Never another person's account, never overlord's GitHub App. Empty: such a merge is refused. One login holds in every workspace.".to_owned()
        },
        ..plain(
            crate::merge::policy::GITHUB_USER,
            Section::Merge,
            StoredKind::Text {
                fallback: "",
                check: Some(crate::merge::policy::check_github_user),
                empty: Empty::Default,
            },
        )
    },
    StoredSpec {
        label: |_| "Conventional Commit owners".to_owned(),
        note: |_| {
            "The GitHub owners whose pull request titles must be Conventional Commit headers (`type(scope): description`), comma separated: a squash merge into their repositories is refused otherwise. Unset, squash merges are refused until it is set; set it empty for none.".to_owned()
        },
        ..plain(
            crate::merge::policy::CONVENTIONAL_OWNERS,
            Section::Merge,
            StoredKind::Text {
                fallback: "",
                check: Some(crate::merge::policy::check_owners),
                empty: Empty::Value,
            },
        )
    },
    StoredSpec {
        label: |_| "Repositories whose merge deploys".to_owned(),
        note: |_| {
            "The repositories (`owner/repo`, or `owner/*` for every repository of an owner), comma separated, whose merge deploys or applies to machines: such a merge never goes ahead of its review, and the question under `ask` says it deploys. Empty: none.".to_owned()
        },
        ..plain(
            crate::merge::policy::DEPLOYS,
            Section::Merge,
            StoredKind::Text {
                fallback: "",
                check: Some(crate::merge::policy::check_patterns),
                empty: Empty::Default,
            },
        )
    },
    StoredSpec {
        label: |_| "Main CI watch: repository".to_owned(),
        note: |_| {
            "The repository (`owner/name`) whose main branch overlordd watches on GitHub Actions: a red head has its run restarted once, then opens a fix ticket working in this repository's clone. A head red only in the release workflow, on a release commit whose GitHub Release already exists, is no failure. Empty: no watch.".to_owned()
        },
        ..plain(
            crate::ci_main::pass::REPO_SETTING,
            Section::Merge,
            StoredKind::Text {
                fallback: "",
                check: Some(crate::ci_main::pass::check_repo),
                empty: Empty::Default,
            },
        )
    },
    StoredSpec {
        label: |_| "Repos écluse lands".to_owned(),
        note: |_| {
            "Repos whose pull requests land through écluse, the merge queue (`owner/repo`, comma separated; empty for none). A callable slot of one is queued in écluse instead of called; `merge_call` refuses it and the land never merges it. Name a repo here only once écluse serves it and its ruleset lets only écluse update the base.".to_owned()
        },
        ..plain(crate::merge::ecluse::REPOS, Section::Merge, list_text(""))
    },
    StoredSpec {
        label: |_| "écluse's address".to_owned(),
        note: |_| {
            "Where écluse's API answers; its token is the state dir's `ecluse-token`.".to_owned()
        },
        ..plain(
            crate::merge::ecluse::URL,
            Section::Merge,
            text(crate::merge::ecluse::URL_DEFAULT),
        )
    },
    StoredSpec {
        label: |_| "Merge before the review: repos".to_owned(),
        note: |_| {
            "Repos whose low-risk pull requests may merge before their review verdict (`owner/repo`, comma separated; `*` for every repository that deploys nothing; empty for none). The review still runs, and a later `changes` verdict opens a follow-up task.".to_owned()
        },
        ..plain(
            crate::merge::facts::ASYNC_REPOS,
            Section::Merge,
            list_text(""),
        )
    },
    StoredSpec {
        label: |_| "Merge before the review: allowed paths".to_owned(),
        note: |_| {
            "Globs of paths with no risk by themselves (docs, tests, styling), comma separated: a pull request touching only these is low-risk at any size. `*` stays in a directory, `**` crosses them, and a pattern without `/` matches a file name anywhere.".to_owned()
        },
        ..plain(
            crate::merge::facts::ASYNC_ALLOW,
            Section::Merge,
            list_text(crate::merge::facts::ASYNC_ALLOW_DEFAULT),
        )
    },
    StoredSpec {
        label: |_| "Merge before the review: protected paths".to_owned(),
        note: |_| {
            "Globs of sensitive paths (auth, guards, merge, review, secrets, migrations, packaging…), comma separated, that keep a pull request waiting for its verdict whatever else it changes. A pattern without `/` matches a file name anywhere.".to_owned()
        },
        ..plain(
            crate::merge::facts::ASYNC_PROTECTED,
            Section::Merge,
            text(crate::merge::facts::ASYNC_PROTECTED_DEFAULT),
        )
    },
    StoredSpec {
        label: |_| "Merge before the review: changed lines".to_owned(),
        note: |_| {
            "A pull request outside the allowed paths is still low-risk when it changes at most this many lines and touches no protected path. 0 leaves only the allowed paths.".to_owned()
        },
        ..plain(
            crate::merge::facts::ASYNC_MAX_LINES,
            Section::Merge,
            int(crate::merge::facts::ASYNC_MAX_LINES_DEFAULT, 0),
        )
    },
    StoredSpec {
        label: |_| "Fallback model on a provider refusal".to_owned(),
        note: |v| {
            format!(
                "When {}'s turn fails on the provider's side (refusal, overload, no credit, error, stall, unreachable), it moves to this model for the rest of its ticket and the {} is told. Set to {FALLBACK_OFF}, it never falls back.",
                a_word(v, TermId::Session, false),
                word(v, TermId::MainSession, Say::ONE)
            )
        },
        ..plain(FALLBACK_SETTING, Section::Models, text(FALLBACK_DEFAULT))
    },
    StoredSpec {
        label: |_| "Watch Anthropic rate limits through Mimic".to_owned(),
        note: |v| {
            format!(
                "On: every five minutes, Mimic is asked about Anthropic rate limits, read-only. After three failed tries in a row, the rate-limit {} says Mimic is unavailable.",
                word(v, TermId::Ticket, Say::ONE)
            )
        },
        ..plain(
            crate::watch429::settings::MAC_SETTING,
            Section::Models,
            choice(
                crate::watch429::settings::MAC_DEFAULT,
                &crate::watch429::settings::MAC_CHOICES,
            ),
        )
    },
    StoredSpec {
        label: |_| "Anthropic rate limits: minutes between episodes per account".to_owned(),
        note: |v| {
            format!(
                "A rate limit on an account that had none for this long starts a new episode, which opens a debugger {} (one at a time).",
                word(v, TermId::Ticket, Say::ONE)
            )
        },
        ..plain(
            crate::watch429::settings::COOLDOWN_SETTING,
            Section::Models,
            int(
                crate::watch429::settings::COOLDOWN_DEFAULT,
                crate::watch429::settings::COOLDOWN_MIN,
            ),
        )
    },
    StoredSpec {
        label: |_| "Usage bar: next reset as".to_owned(),
        note: |_| "The panel shows it on its next read.".to_owned(),
        options: &[
            StoredOption {
                value: "absolute",
                label: "Absolute",
                description: "The share of the week left after the next reset",
            },
            StoredOption {
                value: "delta",
                label: "Delta",
                description: "What the next reset gives back",
            },
        ],
        ..plain(
            USAGE_RESET,
            Section::Panel,
            choice(USAGE_RESET_DEFAULT, USAGE_RESETS),
        )
    },
    StoredSpec {
        label: |_| "Refresh interval (milliseconds)".to_owned(),
        note: |_| {
            "How often a page open on the panel checks for changes, rounded up to whole seconds."
                .to_owned()
        },
        ..plain(
            PANEL_INTERVAL,
            Section::Panel,
            int(PANEL_INTERVAL_DEFAULT, 250),
        )
    },
    StoredSpec {
        label: |_| "Internal notices in the chat".to_owned(),
        note: |v| {
            format!(
                "On: {}'s chat also shows what its harness tells it (messages from other sessions, a background job's end). Off (the default): only the conversation and your /skill commands. An open chat applies a change on reload.",
                a_word(v, TermId::Session, false)
            )
        },
        ..plain(CHAT_NOTICES, Section::Panel, choice("off", ON_OFF))
    },
    StoredSpec {
        label: |_| "Show plugin tabs in the dock".to_owned(),
        note: |v| {
            format!(
                "Off: no plugin tab opens in this {}; the plugins stay installed for sessions.",
                word(v, TermId::Workspace, Say::ONE)
            )
        },
        ..plain(PLUGINS_ENABLED, Section::Integrations, choice("on", ON_OFF))
    },
    StoredSpec {
        label: |_| "Chantiers file".to_owned(),
        note: |_| {
            "A markdown file of chantiers: a `## Title` per chantier, one `- [ ]` (to do), `- [~]` (doing, optionally ending ` · 40%`) or `- [x]` (done) line per step. A step carrying `[ticket:<slug>]` is ticked by overlordd once that ticket is closed. The dashboard's Chantiers card lists the steps not done, and shows only once this and the done file are both set. Absolute, or ~/… for your home directory."
                .to_owned()
        },
        ..plain(CHANTIERS_FILE, Section::Panel, path_text())
    },
    StoredSpec {
        label: |_| "Chantiers done file".to_owned(),
        note: |_| {
            "Where a step ticked in the Chantiers card goes: its line is moved here, as `- [x]`, under the same `## Title` (added when missing), newest first. Created when it does not exist. Absolute, or ~/… for your home directory."
                .to_owned()
        },
        ..plain(CHANTIERS_DONE_FILE, Section::Panel, path_text())
    },
    StoredSpec {
        label: |_| "Chantiers: section for new steps".to_owned(),
        note: |_| {
            "The `## ` title a step added from the Chantiers card goes under when you pick no other chantier; the heading is added to the file when it is missing."
                .to_owned()
        },
        ..plain(CHANTIERS_DEFAULT_SECTION, Section::Panel, section_text())
    },
    StoredSpec {
        label: |_| "Chantiers weekly: week starts on".to_owned(),
        note: |_| {
            "The dashboard's Weekly card lists the chantiers in progress and the steps done in a week, by their ` · fait 17/12`. A week runs from this day to the same day a week later: a step done on that day counts in the week that ends on it, so the week shown on the day of your weekly is the one just finished."
                .to_owned()
        },
        ..plain(
            CHANTIERS_WEEK_START,
            Section::Panel,
            choice(
                crate::chantiers::DEFAULT_WEEK_START,
                crate::chantiers::WEEKDAYS,
            ),
        )
    },
    // The timeout policy's rows: their section draws each among the rows of its tab.
    StoredSpec {
        label: |_| "Stalled wait: seconds a declared wait may stay open".to_owned(),
        note: |_| {
            "A declared wait (subject_wait) may stay open this long before the ticket reads stalled again. 2 h: a declared wait can honestly take hours".to_owned()
        },
        ..plain(
            WAIT_STALL_SETTING,
            Section::Supervision,
            int(WAIT_STALL_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| "Stalled ticket: seconds with no activity before it is a stall".to_owned(),
        note: |_| {
            "A held ticket with no activity (session write, commit, working session) this long is a stall. 10 min: the shortest that does not fire on slow network reads".to_owned()
        },
        ..plain(
            STALL_HELD_SETTING,
            Section::Supervision,
            int(STALL_HELD_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| "Nudged ticket: seconds idle before its session is mailed once".to_owned(),
        note: |_| {
            "A session idle this long on a held ticket is mailed its thread once, before any alert. 3 min (keep): the cheap first rung".to_owned()
        },
        ..plain(
            TICKET_NUDGE_SETTING,
            Section::Supervision,
            int(TICKET_NUDGE_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| "No turn: seconds before a ticket reads assigned-no-turn".to_owned(),
        note: |_| {
            "A ticket opened this long with nothing from its session reads assigned-no-turn. 10 min. The timeouts review recommends 5 min: past any dispatch latency".to_owned()
        },
        ..plain(
            NO_TURN_SETTING,
            Section::Supervision,
            int(NO_TURN_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| "No turn red: seconds before the main session is told".to_owned(),
        note: |_| {
            "The same no-turn ticket turns red, and the main session is told, at this age. 10 min: red after twice the warning".to_owned()
        },
        ..plain(
            NO_TURN_RED_SETTING,
            Section::Supervision,
            int(NO_TURN_RED_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| "Idle nudge: minutes before an idle session is nudged".to_owned(),
        note: |_| {
            "An idle session on an open ticket is nudged once its last turn or claim is this old. 10 min. The timeouts review recommends 5 min: worth one nudge; 10 wastes it on a lunch break".to_owned()
        },
        ..plain(
            IDLE_NUDGE_SETTING,
            Section::Supervision,
            int(IDLE_NUDGE_MINUTES, 1),
        )
    },
    StoredSpec {
        label: |_| "Nudge window: minutes between two nudges of one session".to_owned(),
        note: |_| {
            "At most one idle nudge per session within this window, whatever the ticket. 10 min: at most one nudge per session per 10 min".to_owned()
        },
        ..plain(
            NUDGE_WINDOW_SETTING,
            Section::Supervision,
            int(NUDGE_WINDOW_MINUTES, 1),
        )
    },
    StoredSpec {
        label: |_| {
            "Wait reminder: minutes before the main session hears of a wait on its answer"
                .to_owned()
        },
        note: |_| {
            "A ticket waiting on the main session's answer reminds the main session after this long, once per wait. 1 h: one reminder per wait; an hour of main being busy is worth a nudge".to_owned()
        },
        ..plain(
            MAIN_WAIT_REMIND_SETTING,
            Section::Supervision,
            int(MAIN_WAIT_REMIND_MINUTES, 1),
        )
    },
    StoredSpec {
        label: |_| "Incident window: seconds a provider error counts as live".to_owned(),
        note: |_| {
            "A provider error older than this no longer counts as live for its session.".to_owned()
        },
        ..plain(
            INCIDENT_WINDOW_SETTING,
            Section::Supervision,
            int(INCIDENT_WINDOW_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| "Hung session: seconds without growth before a session reads hung".to_owned(),
        note: |_| {
            "A session whose file has not grown this long, no tool call in flight, pane working, reads hung. 10 min: covers a long thinking turn".to_owned()
        },
        ..plain(
            STALL_HUNG_SESSION_SETTING,
            Section::Supervision,
            int(STALL_HUNG_SESSION_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| {
            "Tool call grace: seconds after a call's own timeout before it reads hung".to_owned()
        },
        note: |_| {
            "Grace added on top of a tool call's own timeout before the call reads hung. 5 min. The timeouts review recommends 2 min: only the gap between a call's timeout and its result".to_owned()
        },
        ..plain(
            TOOL_CALL_GRACE_SETTING,
            Section::Supervision,
            int(TOOL_CALL_GRACE_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| "Resume settle: seconds a resume waits for the running turn to end".to_owned(),
        note: |_| {
            "The longest a main-session resume waits for its running turn to end before giving up. 10 min: past that the turn is the problem".to_owned()
        },
        ..plain(
            RESUME_SETTLE_SETTING,
            Section::Supervision,
            int(RESUME_SETTLE_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| "Resume settle poll: milliseconds between two looks at the turn".to_owned(),
        note: |_| {
            "How often resuming the main session checks whether its turn has ended. 250 ms (keep)"
                .to_owned()
        },
        ..plain(
            RESUME_SETTLE_POLL_SETTING,
            Section::Supervision,
            int(RESUME_SETTLE_POLL_MS, 1),
        )
    },
    StoredSpec {
        label: |_| "Spawn backoff: seconds a reviewer slot waits after a failed spawn".to_owned(),
        note: |_| {
            "A reviewer slot whose spawn failed waits this long before the next try. 10 min (keep)"
                .to_owned()
        },
        ..plain(
            SPAWN_BACKOFF_SETTING,
            Section::Sessions,
            int(SPAWN_BACKOFF_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| "Starved backoff: seconds between retries while a review waits".to_owned(),
        note: |_| {
            "Retry spacing after a failed spawn while a review is already waiting past queue-minutes. 60 s (keep)".to_owned()
        },
        ..plain(
            STARVED_BACKOFF_SETTING,
            Section::Sessions,
            int(STARVED_BACKOFF_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| "Watcher history: days of history kept".to_owned(),
        note: |_| "Watcher history older than this is pruned.".to_owned(),
        ..plain(
            WATCHER_HISTORY_SETTING,
            Section::Sessions,
            int(WATCHER_HISTORY_DAYS, 1),
        )
    },
    StoredSpec {
        label: |_| {
            "Callable nudge: seconds an uncalled slot waits before its orchestrator is nudged"
                .to_owned()
        },
        note: |_| {
            "A callable merge slot's orchestrator idle this long is nudged. 10 min. The timeouts review recommends 5 min: 10 wastes half the slot's life".to_owned()
        },
        ..plain(
            CALLABLE_NUDGE_SETTING,
            Section::Supervision,
            int(CALLABLE_NUDGE_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| "Callable pin: seconds before the main session gets a pin".to_owned(),
        note: |_| {
            "Same slot idle this long: the main session gets a Keep in mind pin. 15 min: past the nudge, the pin is your escalation".to_owned()
        },
        ..plain(
            CALLABLE_PIN_SETTING,
            Section::Supervision,
            int(CALLABLE_PIN_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| {
            "Stale main CI: seconds before a commit with no status counts as no pipeline".to_owned()
        },
        note: |_| {
            "A pushed main commit with no check after this long counts as having no pipeline. GitHub Actions lists a queued check within seconds of the push; the margin covers a slow runner queue".to_owned()
        },
        ..plain(
            CI_STALE_AFTER_SETTING,
            Section::Merge,
            int(CI_STALE_AFTER_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| "Note lifetime: days a Keep in mind note with no condition lives".to_owned(),
        note: |_| "A Keep in mind note with no end condition lives this long.".to_owned(),
        ..plain(NOTE_TTL_SETTING, Section::Panel, int(NOTE_TTL_DAYS, 1))
    },
    StoredSpec {
        label: |_| "Document pin lifetime: days a document pin lives".to_owned(),
        note: |_| "A document pin lives this long unless --expires says otherwise.".to_owned(),
        ..plain(DOC_TTL_SETTING, Section::Panel, int(DOC_TTL_DAYS, 1))
    },
    StoredSpec {
        label: |_| {
            "Pull request note lifetime: days a note ending on a pull request lives".to_owned()
        },
        note: |_| {
            "A note ending on a pull request lives this long unless --expires says otherwise."
                .to_owned()
        },
        ..plain(PR_TTL_SETTING, Section::Panel, int(PR_TTL_DAYS, 1))
    },
    StoredSpec {
        label: |_| "Artifact retention: seconds an ended artifact is kept".to_owned(),
        note: |_| "Lavish artifacts are kept this long.".to_owned(),
        ..plain(
            LAVISH_KEEP_SETTING,
            Section::Panel,
            int(LAVISH_KEEP_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| "Rescue models: what a session that keeps stopping silently moves to".to_owned(),
        note: |_| {
            "A session that stops twice without declaring what it waits on is moved, for its ticket only, to the newest model matching the first available pattern (`*` matches anything). Empty: never moved; the user is told instead.".to_owned()
        },
        ..plain(
            RESCUE_MODELS_SETTING,
            Section::Supervision,
            list_text(RESCUE_MODELS),
        )
    },
    StoredSpec {
        label: |_| "Undeclared stop: seconds of grace before its card".to_owned(),
        note: |_| {
            "A turn that ends with no question, link or card opens a broken-agent card after this long, so a wake already on its way lands first. 20 s.".to_owned()
        },
        ..plain(
            GATE_GRACE_SETTING,
            Section::Supervision,
            int(GATE_GRACE_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| "Held review: minutes between two staleness checks".to_owned(),
        note: |_| {
            "A reviewer holding a review is checked this often; one idle, or with no tool call since the last check, is nudged. 15 min.".to_owned()
        },
        ..plain(
            REVIEW_CHECK_SETTING,
            Section::Supervision,
            int(REVIEW_CHECK_MINUTES, 1),
        )
    },
    StoredSpec {
        label: |_| "Held review: nudges before a broken-agent card".to_owned(),
        note: |_| {
            "A stale reviewer is nudged this many times; then its review becomes a broken-agent card on its ticket, or a host alert when it holds none. 3.".to_owned()
        },
        ..plain(
            REVIEW_NUDGES_SETTING,
            Section::Supervision,
            int(REVIEW_NUDGES, 1),
        )
    },
    StoredSpec {
        label: |_| "Probe: seconds a run may take".to_owned(),
        note: |_| {
            "A probe script still running this long is killed, and the run counts as broken. 60 s."
                .to_owned()
        },
        ..plain(
            PROBE_TIMEOUT_SETTING,
            Section::Supervision,
            int(PROBE_TIMEOUT_SECONDS, 1),
        )
    },
    StoredSpec {
        label: |_| "Probe: broken runs in a row before its card shows broken".to_owned(),
        note: |_| {
            "A probe whose script fails to run (exit other than 0 or 1, or a timeout) this many times in a row shows broken on its card. 2.".to_owned()
        },
        ..plain(
            PROBE_BROKEN_RUNS_SETTING,
            Section::Supervision,
            int(PROBE_BROKEN_RUNS, 1),
        )
    },
    flag_spec!(PanelFlag::Roles),
    flag_spec!(PanelFlag::Pins),
    flag_spec!(PanelFlag::Todos),
    flag_spec!(PanelFlag::Progress),
];

/// The stored setting `id`.
pub fn stored_spec(id: &str) -> Option<&'static StoredSpec> {
    STORED.iter().find(|spec| spec.id == id)
}

fn spec_of(id: &str) -> Result<&'static StoredSpec, Error> {
    stored_spec(id).ok_or_else(|| Error::refused(format!("no stored setting {}", repr(id))))
}

/// The workspace's value of stored setting `id` as its row shows it: its default when nothing valid is stored.
pub fn stored_value(db: &Db, key: &str, id: &str) -> Result<String, Error> {
    let spec = spec_of(id)?;
    match spec.kind {
        StoredKind::Int { fallback, .. } => Ok(stored_int(db, key, id, fallback)?.to_string()),
        StoredKind::Choice { fallback, choices } => {
            Ok(stored_choice(db, key, id, choices, fallback)?.to_owned())
        }
        StoredKind::Text { fallback, .. } => stored_text(db, key, id, fallback),
    }
}

/// The control a stored setting edits with: on/off choices flip, described choices open, numbers and text type.
fn stored_control(spec: &StoredSpec) -> Control {
    match spec.id {
        FALLBACK_SETTING => {
            return Control::Model {
                off: Some(FALLBACK_OFF.to_owned()),
                enforce: None,
            };
        }
        FOOTPRINT_MODEL | TITLES_MODEL => {
            return Control::Model {
                off: None,
                enforce: None,
            };
        }
        WATCHERS_MODEL => {
            return Control::Model {
                off: None,
                enforce: Some(Enforce::Tool),
            };
        }
        _ => {}
    }
    match spec.kind {
        StoredKind::Choice { choices, .. } => {
            if choices.len() == 2 && ON_OFF.iter().all(|c| choices.contains(c)) {
                Control::Switch
            } else if spec.options.is_empty() {
                Control::Enum {
                    values: choices.iter().map(|c| (*c).to_owned()).collect(),
                }
            } else {
                Control::Submenu {
                    options: spec
                        .options
                        .iter()
                        .map(|o| SettingOption {
                            description: Some(o.description.to_owned()),
                            label: o.label.to_owned(),
                            value: o.value.to_owned(),
                        })
                        .collect(),
                }
            }
        }
        StoredKind::Int { min, .. } => Control::Number { min },
        StoredKind::Text { .. } => match crate::session_access::access_kind(spec.id) {
            Some(kind) => Control::Access { kind },
            None => Control::text_for(spec.id),
        },
    }
}

/// A stored setting's row, as `config get` shows it.
pub fn stored_row(db: &Db, key: &str, id: &str, v: &Vocabulary) -> Result<Setting, Error> {
    let spec = spec_of(id)?;
    let fallback = spec.fallback();
    // A role's servers and skills are read when a session starts.
    let applies = if crate::session_access::access_kind(id).is_some() {
        Applies::Restart
    } else {
        Applies::Live
    };
    let source = if is_stored(db, key, id)? {
        "settings table".to_owned()
    } else if fallback.is_empty() {
        "settings table (unset: none)".to_owned()
    } else {
        format!("settings table (unset: default {fallback})")
    };
    Ok(Setting {
        default: Some(fallback),
        note: (spec.note)(v),
        set: Some(config_set(key, id)),
        source,
        unset: Some(config_unset(key, id)),
        value: Some(stored_value(db, key, id)?),
        when: spec.when.map(|(other, is)| When::is(other, is)),
        ..Setting::new(
            id,
            spec.section,
            &(spec.label)(v),
            applies,
            stored_control(spec),
        )
    })
}

/// `config set` on a stored setting: text is checked and stored (empty forgets it, or is stored as itself where it is a
/// value of its own: [`Empty`]), a choice must be one, a number
/// whole and at or above its floor.
pub fn write_stored(
    db: &Db,
    key: &str,
    spec: &StoredSpec,
    value: &str,
    v: &Vocabulary,
    now: f64,
) -> Result<(), Error> {
    let trimmed = js_trim(value);
    let stored = match spec.kind {
        StoredKind::Text { check, empty, .. } => {
            assert_workspace(db, key)?;
            if trimmed.is_empty() {
                return match empty {
                    Empty::Default => forget_value(db, key, spec.id),
                    Empty::Value => store_value(db, key, spec.id, "", now),
                };
            }
            if let Some(check) = check {
                check(trimmed)?;
            }
            trimmed.to_owned()
        }
        StoredKind::Choice { choices, .. } => {
            if !choices.contains(&trimmed) {
                return Err(Error::refused(format!(
                    "{} takes {}, not {}",
                    repr(&(spec.label)(v)),
                    choices.join(" or "),
                    repr(value)
                )));
            }
            trimmed.to_owned()
        }
        StoredKind::Int { min, max, .. } => {
            let n = (!trimmed.is_empty())
                .then(|| js_integer(trimmed))
                .flatten()
                .filter(|n| (min..=max).contains(n));
            let Some(n) = n else {
                let range = if max == i64::MAX {
                    format!("of at least {min}")
                } else {
                    format!("from {min} to {max}")
                };
                return Err(Error::refused(format!(
                    "{} takes a whole number {range}, not {}",
                    repr(&(spec.label)(v)),
                    repr(value)
                )));
            };
            n.to_string()
        }
    };
    assert_workspace(db, key)?;
    store_value(db, key, spec.id, &stored, now)
}

/// Give stored setting `id` its default back.
pub fn forget_stored(db: &Db, key: &str, id: &str) -> Result<(), Error> {
    assert_workspace(db, key)?;
    forget_value(db, key, id)
}
