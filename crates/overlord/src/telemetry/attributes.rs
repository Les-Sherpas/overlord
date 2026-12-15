//! Every attribute key overlord puts on a span, a span event or a metric point, the
//! allowlist the privacy test holds every export to. Spec names where the OpenTelemetry semantic conventions (1.45.0)
//! cover the thing; `overlord.*` only for overlord's own concepts. An emitter names its key by the constant here, so
//! the key it sends is the one the allowlist holds.
//!
//! Values are ids, names, counts, sizes and states. Never a notice body, a prompt, a completion, a job payload, a key or
//! a token.

// overlord's own concepts
pub const WORKSPACE: &str = "overlord.workspace";
pub const TICKET_SLUG: &str = "overlord.ticket.slug";
pub const SESSION: &str = "overlord.session";
pub const SESSION_PROFILE: &str = "overlord.session.profile";
pub const JOB_ID: &str = "overlord.job.id";
pub const JOB_TYPE: &str = "overlord.job.type";
pub const JOB_DELIVERIES: &str = "overlord.job.deliveries";
pub const JOB_WAIT_S: &str = "overlord.job.wait_s";
pub const JOB_OUTCOME: &str = "overlord.job.outcome";
pub const JOB_STATUS: &str = "overlord.job.status";
pub const MERGE_ACTED: &str = "overlord.merge.acted";
pub const MERGE_REPO: &str = "overlord.merge.repo";
pub const MERGE_PR: &str = "overlord.merge.pr";
pub const MERGE_SLOT: &str = "overlord.merge.slot";
pub const MERGE_OUTCOME: &str = "overlord.merge.outcome";
pub const SUBJECT_STATE: &str = "overlord.subject.state";
pub const SUBJECT_STATE_FROM: &str = "overlord.subject.state.from";
pub const SUBJECT_STATE_TO: &str = "overlord.subject.state.to";
pub const SUBJECT_SOURCE: &str = "overlord.subject.source";
pub const SUBJECT_STEP: &str = "overlord.subject.step";
pub const SUBJECT_STEP_KIND: &str = "overlord.subject.step.kind";
pub const SUBJECT_STEP_VERSION: &str = "overlord.subject.step.version";
// HTTP and GenAI, on a provider error read from a session file
pub const HTTP_RESPONSE_STATUS_CODE: &str = "http.response.status_code";
pub const GEN_AI_REQUEST_MODEL: &str = "gen_ai.request.model";
// errors, by class name only: never a message or a stack
pub const ERROR_TYPE: &str = "error.type";
pub const EXCEPTION_TYPE: &str = "exception.type";

pub const ATTR_KEYS: [&str; 26] = [
    WORKSPACE,
    TICKET_SLUG,
    SESSION,
    SESSION_PROFILE,
    JOB_ID,
    JOB_TYPE,
    JOB_DELIVERIES,
    JOB_WAIT_S,
    JOB_OUTCOME,
    JOB_STATUS,
    MERGE_ACTED,
    MERGE_REPO,
    MERGE_PR,
    MERGE_SLOT,
    MERGE_OUTCOME,
    SUBJECT_STATE,
    SUBJECT_STATE_FROM,
    SUBJECT_STATE_TO,
    SUBJECT_SOURCE,
    SUBJECT_STEP,
    SUBJECT_STEP_KIND,
    SUBJECT_STEP_VERSION,
    HTTP_RESPONSE_STATUS_CODE,
    GEN_AI_REQUEST_MODEL,
    ERROR_TYPE,
    EXCEPTION_TYPE,
];
