//! Every attribute key overlord puts on a span, a span event or a metric point, the
//! allowlist the privacy test holds every export to. Spec names where the OpenTelemetry semantic conventions (1.45.0)
//! cover the thing; `overlord.*` only for overlord's own concepts.
//!
//! Values are ids, names, counts, sizes and states. Never a notice body, a prompt, a completion, a job payload, a key or
//! a token.

pub const ATTR_KEYS: [&str; 26] = [
    // overlord's own concepts
    "overlord.workspace",
    "overlord.ticket.slug",
    "overlord.session",
    "overlord.session.profile",
    "overlord.job.id",
    "overlord.job.type",
    "overlord.job.deliveries",
    "overlord.job.wait_s",
    "overlord.job.outcome",
    "overlord.job.status",
    "overlord.merge.acted",
    "overlord.merge.repo",
    "overlord.merge.pr",
    "overlord.merge.slot",
    "overlord.merge.outcome",
    "overlord.subject.state",
    "overlord.subject.state.from",
    "overlord.subject.state.to",
    "overlord.subject.source",
    "overlord.subject.step",
    "overlord.subject.step.kind",
    "overlord.subject.step.version",
    // HTTP and GenAI, on a provider error read from a session file
    "http.response.status_code",
    "gen_ai.request.model",
    // errors, by class name only: never a message or a stack
    "error.type",
    "exception.type",
];
