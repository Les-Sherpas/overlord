//! Where each setting sits on the page, the CLI's `config get` and the API: the group (its [`Section`]) and its place
//! inside it, from the settings inventory's Proposal A (lavish artifact art-bdeauktf). Inside a group:
//! the decisions first (switches, choices, models, lists), then free text, then the timers and limits marked
//! [`Slot::advanced`], which the page folds under Advanced.
//!
//! A row's own declaration (its spec's `section`) must name the group its slot sits in; `config_layout` tests hold every
//! row to exactly one slot and every slot to at least one row.

use super::row::{Section, Setting};

/// What a slot matches: one id, or every id under a prefix that no [`Key::Id`] slot names (the dynamic rows: a secret
/// per scope and name, a schedule per job, a node's exec rule, a term, a prompt).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Id(&'static str),
    Prefix(&'static str),
}

/// One place in a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Slot {
    pub key: Key,
    /// A timer or limit nobody needs to change to use the feature: the page folds it under Advanced.
    pub advanced: bool,
}

const fn id(id: &'static str) -> Slot {
    Slot {
        key: Key::Id(id),
        advanced: false,
    }
}

const fn adv(id: &'static str) -> Slot {
    Slot {
        key: Key::Id(id),
        advanced: true,
    }
}

const fn prefix(prefix: &'static str) -> Slot {
    Slot {
        key: Key::Prefix(prefix),
        advanced: false,
    }
}

/// Every group in page order ([`Section::ALL`]), each with its slots in order.
pub const LAYOUT: [(Section, &[Slot]); Section::ALL.len()] = [
    (
        Section::Models,
        &[
            id("anthropic429.mimic"),
            id("model.fallback"),
            id("footprint.model"),
            id("watchers.model"),
            id("navigator.model"),
            id("schedules.model"),
            id("mimic.url"),
            id("mimic.node_url"),
            id("mimic.key"),
            adv("anthropic429.cooldown_minutes"),
        ],
    ),
    (
        Section::Roles,
        &[
            id("sessions.browser.lead"),
            id("sessions.browser.orchestrator"),
            id("sessions.browser.reviewer"),
            id("sessions.browser.worker"),
            id("sessions.browser.documentalist"),
            id("sessions.mcp.lead"),
            id("sessions.skills.lead"),
            id("sessions.mcp.orchestrator"),
            id("sessions.skills.orchestrator"),
            id("sessions.mcp.reviewer"),
            id("sessions.skills.reviewer"),
            id("sessions.mcp.worker"),
            id("sessions.skills.worker"),
            id("sessions.mcp.documentalist"),
            id("sessions.skills.documentalist"),
            id("prompt.voice"),
            prefix("prompt."),
            id("workspace.name"),
            id("user.name"),
        ],
    ),
    (
        Section::Sessions,
        &[
            id("watchers.enabled"),
            id("reviewers.pool_size"),
            id("capacity.scale-in"),
            id("tickets.documentalist_close_after_idle"),
            adv("reviewers.queue-minutes"),
            adv("reviewers.idle-held-minutes"),
            adv("reviewers.working-held-minutes"),
            adv("watchers.interval"),
            adv("reviewers.spawn-backoff-seconds"),
            adv("reviewers.starved-backoff-seconds"),
            adv("watchers.history-days"),
            adv("rpc.compact-timeout-seconds"),
            adv("rpc.hibernate-after-minutes"),
            id("worktree.command"),
            id("worktree.root"),
        ],
    ),
    (
        Section::Supervision,
        &[
            id("idleness.rescue-models"),
            adv("idleness.gate-grace-seconds"),
            adv("idleness.review-check-minutes"),
            adv("idleness.review-nudges"),
            adv("idleness.probe-timeout-seconds"),
            adv("idleness.probe-broken-runs"),
            adv("supervisor.stall.hung-minutes"),
            adv("supervisor.stall.progress-minutes"),
            adv("supervisor.stall.escalate-minutes"),
            adv("supervisor.wait-stall-seconds"),
            adv("supervisor.stall.held-ticket-seconds"),
            adv("supervisor.ticket-nudge-seconds"),
            adv("supervisor.no-turn-seconds"),
            adv("supervisor.no-turn-red-seconds"),
            adv("supervisor.idle-nudge-minutes"),
            adv("supervisor.nudge-window-minutes"),
            adv("supervisor.main-wait-remind-minutes"),
            adv("supervisor.incident-window-seconds"),
            adv("supervisor.stall.hung-session-seconds"),
            adv("supervisor.tool-call-grace-seconds"),
            adv("supervisor.resume-settle-seconds"),
            adv("supervisor.resume-settle-poll-ms"),
            adv("merge.callable-nudge-seconds"),
            adv("merge.callable-pin-seconds"),
        ],
    ),
    (
        Section::Merge,
        &[
            id("merge.auto-merge"),
            id("merge.admin"),
            id("guard.push"),
            id("github.token-source"),
            id("merge.ignored-checks"),
            id("github.accounts"),
            id("github.user"),
            id("merge.conventional-owners"),
            id("merge.deploys"),
            id("ci-main.repo"),
            id("merge.ecluse-repos"),
            id("merge.ecluse-url"),
            id("merge.async_review.repos"),
            id("merge.async_review.allow"),
            id("merge.async_review.protected"),
            id("merge.async_review.max_lines"),
            adv("merge.admin.window-minutes"),
            adv("guard.push.window-minutes"),
            adv("supervisor.stuck-minutes"),
            adv("supervisor.ci-red-minutes"),
            adv("merge.ticket-ttl-minutes"),
            adv("ci-main.stale-after-seconds"),
        ],
    ),
    (
        Section::Security,
        &[
            prefix("nodes.exec."),
            id("auth.google-client-id"),
            id("secret.key"),
            prefix("secret."),
            adv("secrets.cooldown-seconds"),
            adv("secrets.authorization-ttl-seconds"),
            id("OVERLORD_GOOGLE_CLIENT_TYPE"),
            id("OVERLORD_WEB_ORIGINS"),
            id("OVERLORD_AUTH_ALLOW"),
            id("OVERLORD_GOOGLE_CLIENT_SECRET"),
        ],
    ),
    (
        Section::Nodes,
        &[
            id("nodes.replica.generated"),
            id("vault.node-preference"),
            id("nodes.placement.min-disk-free-gib"),
            adv("nodes.approval-request-ttl-seconds"),
            adv("nodes.approval-run-seconds"),
            adv("nodes.placement.long-task-minutes"),
        ],
    ),
    (
        Section::Memory,
        &[
            id("memory.sessions"),
            id("memory.rerank"),
            id("memory.backend"),
            id("memory.embedder"),
            id("memory.api-model"),
        ],
    ),
    (
        Section::Automation,
        &[
            id("otel.enabled"),
            id("otel.logs"),
            // A schedule is drawn as one line, its switch folded in: its two rows sit where the switches do.
            prefix("cron."),
            id("otel.protocol"),
            id("backup.target"),
            id("backup.workspace"),
            id("backup.recipient"),
            id("backup.identity"),
            id("otel.endpoint"),
            id("otel.service.name"),
            id("otel.sample_ratio"),
            id("backup.keep"),
            adv("upgrade.release-poll-seconds"),
            adv("upgrade.no-result-seconds"),
        ],
    ),
    (
        Section::Integrations,
        &[
            id("vigie.enabled"),
            id("plugins.enabled"),
            id("vigie.url"),
            id("vigie.home"),
            id("plugins.dev_dirs"),
            id("vigie.token"),
            id("vigie.webhook-key"),
            adv("mcp-auth.check-every-seconds"),
            adv("mcp-auth.reload-limit-seconds"),
            adv("vigie.inbox-keep-days"),
            id("browser.socket"),
            id("plugins.chrome"),
            id("plugins.marketplace"),
            id("browser.port"),
            id("OVERLORD_ADMIN_CONTACT"),
        ],
    ),
    (
        Section::Panel,
        &[
            id("navigator.titles"),
            id("panel.section.roles"),
            id("panel.section.pins"),
            id("panel.section.todos"),
            id("chat.internal-notices"),
            id("panel.section.progress"),
            id("panel.usage-reset"),
            id("chantiers.file"),
            id("chantiers.done-file"),
            id("chantiers.default-section"),
            id("chantiers.week-start"),
            adv("panel.interval"),
            adv("pins.note-ttl-days"),
            adv("pins.doc-ttl-days"),
            adv("pins.pr-ttl-days"),
            adv("lavish.keep-seconds"),
            adv("lavish.capability-ttl-seconds"),
        ],
    ),
    (Section::Vocabulary, &[prefix("vocab.")]),
    (
        Section::Host,
        &[
            id("processes.enabled"),
            id("capacity.job-consumers"),
            adv("client.verb-timeout-seconds"),
            adv("processes.queue-wait-seconds"),
            adv("processes.run-seconds"),
            adv("processes.run-max-seconds"),
            id("OVERLORD_API_HOST"),
            id("OVERLORD_PROCESSES_CAPACITY"),
            id("OVERLORD_WEB_DIST"),
        ],
    ),
];

/// Where `id` sits: its group, its slot's index in the whole layout, and the slot. An exact id beats a prefix; among
/// prefixes the longest wins.
pub fn slot_of(id: &str) -> Option<(Section, usize, Slot)> {
    let slots = || {
        LAYOUT
            .iter()
            .flat_map(|(section, slots)| slots.iter().map(move |slot| (*section, *slot)))
            .enumerate()
    };
    slots()
        .find(|(_, (_, slot))| matches!(slot.key, Key::Id(exact) if exact == id))
        .or_else(|| {
            slots()
                .filter(|(_, (_, slot))| matches!(slot.key, Key::Prefix(p) if id.starts_with(p)))
                .max_by_key(|(_, (_, slot))| match slot.key {
                    Key::Prefix(p) => p.len(),
                    Key::Id(_) => 0,
                })
        })
        .map(|(at, (section, slot))| (section, at, slot))
}

/// `rows` in layout order, each marked advanced as its slot says. A row no slot names keeps its section and goes after
/// every placed row of it; the layout tests make that a failure, so it only ever shows a row a test missed.
pub fn arrange(rows: &mut [Setting]) {
    for row in rows.iter_mut() {
        row.advanced = slot_of(&row.id).is_some_and(|(_, _, slot)| slot.advanced);
    }
    rows.sort_by_cached_key(|row| {
        (
            row.section,
            slot_of(&row.id)
                .filter(|(section, _, _)| *section == row.section)
                .map_or(usize::MAX, |(_, at, _)| at),
        )
    });
}
