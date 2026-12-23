//! The Atlas wire contract. Nodes and causal relationships are separate from reader destinations and annotations.

use serde::Serialize;
use utoipa::ToSchema;

use crate::vocab::Term;

/// JS consumers cannot address a numeric reader ID they cannot represent exactly.
pub(super) fn readable_number(id: i64) -> bool {
    (1..=9_007_199_254_740_991).contains(&id)
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[expect(
    clippy::large_enum_variant,
    reason = "one response on the stack, immediately serialized; no extra box"
)]
pub(super) enum AtlasResponse {
    /// A fresh authorized sample. The server never returns a cached or stale graph.
    Snapshot {
        workspace: String,
        /// Server sample time (RFC 3339), not the client's receipt time.
        #[schema(format = DateTime)]
        as_of: String,
        /// Equality token for authorized structural node keys, oriented pairs and project membership only.
        topology_revision: String,
        tasks: Vec<AtlasTask>,
        blockages: Vec<AtlasBlockage>,
        relationships: Vec<AtlasRelationship>,
        lanes: Vec<AtlasLane>,
        annotations: Vec<AtlasAnnotation>,
        cycles: Vec<AtlasCycle>,
        coverage: AtlasCoverage,
        vocab: AtlasVocabulary,
    },
    /// An authorized limit was exceeded (including a stored routing key over 1,024 UTF-8 bytes).
    /// No partial data or counts are returned.
    OverLimit {
        workspace: String,
        #[schema(format = DateTime)]
        as_of: String,
    },
}

#[derive(Debug, Serialize, ToSchema)]
pub(super) struct AtlasTask {
    /// Opaque ticket incarnation, stable over reassignment, not a slug or public display ID.
    pub task_key: String,
    pub slug: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_id: Option<String>,
    /// Plain text for display; not markup and not source evidence.
    pub safe_title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_key: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub(super) struct AtlasBlockage {
    /// Opaque scoped condition or record identity. Never interpret it as a reader ID.
    pub blockage_key: String,
    pub case: AtlasCase,
    pub label: String,
    /// Mixed evidence means the visible bindings do not all record the same phase/outcome.
    pub phase: AtlasBlockagePhase,
}

#[derive(Debug, Serialize, ToSchema)]
pub(super) struct AtlasRelationship {
    /// An existing task or blockage key in this snapshot.
    pub prerequisite: String,
    /// An existing task key in this snapshot.
    pub waiter: String,
    /// All current authorized evidence for the oriented pair. One pair draws at most one arrow.
    pub bindings: Vec<AtlasBinding>,
    /// Incident to a cycle; inspectable but never usable for normal ranking, traversal or reach.
    pub quarantined: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub(super) struct AtlasBinding {
    /// Opaque individual wait identity. Sharing a blockage does not share this identity.
    pub binding_key: String,
    pub kind: AtlasBindingKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_ref: Option<AtlasReadRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub condition: Option<AtlasCondition>,
    pub phase: AtlasPhase,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<AtlasOutcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(format = DateTime)]
    pub raised_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provenance: Option<AtlasProvenance>,
    /// Join only the same-workspace, open owner task (ID and slug), exact link and exact phase/SHA in its current
    /// owner snapshot. The existing `LinkChecks` formatter reads segments and estimate there; no match means no preview.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schema(required = false)]
    pub ci_refs: Vec<AtlasCiRef>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum AtlasBindingKind {
    TaskDependency,
    TicketClosedWatch,
    PendingStart,
    Blockage,
}

#[derive(Debug, Serialize, ToSchema)]
pub(super) struct AtlasCondition {
    pub case: AtlasCase,
    pub label: String,
    /// A permitted description or validated destination, never the stored argument map or provider output.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// A recorded and still-current head when its exact fence is authorized.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    /// A permitted timing boundary, not a predicted settlement.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub horizon: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum AtlasCase {
    TaskDependency,
    TicketClosed,
    PrChecksDone,
    TrunkChecksDone,
    RunDone,
    PrMerged,
    CatalogPrMerged,
    OutsidePrMerged,
    ReleaseTag,
    NodeOnline,
    OverlordLive,
    DatetimeReached,
    WindowOpened,
    Timeout,
    LocalJobsDone,
    SlackReply,
    Probe,
    Parked,
    Question,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum AtlasPhase {
    Waiting,
    Watching,
    PendingReview,
    Unarmed,
    Broken,
    PendingAnswer,
    Dispatching,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(untagged)]
pub(super) enum AtlasBlockagePhase {
    Recorded(AtlasPhase),
    Mixed(AtlasMixedEvidence),
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum AtlasMixedEvidence {
    MixedEvidence,
}

/// Name only an existing exact reader destination. Consumers must match workspace and ID against the current reader sample.
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum AtlasReadRef {
    Blocker {
        workspace: String,
        id: String,
    },
    Question {
        workspace: String,
        #[schema(minimum = 1, maximum = 9_007_199_254_740_991_i64)]
        id: i64,
    },
    Task {
        workspace: String,
        id: String,
        display_id: String,
    },
}

/// Authorized PR ownership. Opens the owning task; never contributes a relationship or reach.
#[derive(Debug, Serialize, ToSchema)]
pub(super) struct AtlasProvenance {
    pub owner: AtlasReadRef,
    pub url: String,
}

/// One exact stored check observation, separate from settlement. Never combine observations across phases or SHAs.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub(super) struct AtlasCiRef {
    pub owner_display_id: String,
    #[schema(minimum = 1, maximum = 9_007_199_254_740_991_i64)]
    pub link_id: i64,
    pub phase: AtlasCiPhase,
    pub sha: String,
    /// For Main, compare to the owner reader's sample key before using its checks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_key: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum AtlasCiPhase {
    Branch,
    Main,
}

/// The exact authorized direct gates of a pending task are the earlier pending keys and all the nonpending keys.
/// The snapshot's FIFO relationships draw the compact subset, not every literal pair.
#[derive(Debug, Serialize, ToSchema)]
pub(super) struct AtlasLane {
    pub pending: Vec<String>,
    pub nonpending: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub(super) struct AtlasAnnotation {
    pub task_key: String,
    #[serde(flatten)]
    pub evidence: AtlasAnnotationEvidence,
}

#[derive(Debug, Serialize, ToSchema)]
pub(super) struct AtlasAnnotationEvidence {
    pub reason: AtlasAnnotationReason,
    pub direction: AtlasDirection,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_ref: Option<AtlasReadRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<AtlasOutcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(format = DateTime)]
    pub settled_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<AtlasDelivery>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum AtlasAnnotationReason {
    UnavailableHold,
    TargetClosedUnsettled,
    Delivery,
    Warning,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum AtlasDirection {
    Upstream,
    #[expect(
        dead_code,
        reason = "wire vocabulary for direction-specific readable gaps"
    )]
    Downstream,
    #[expect(dead_code, reason = "wire vocabulary for bidirectional readable gaps")]
    Both,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum AtlasDelivery {
    Pending,
    Accepted,
    #[expect(
        dead_code,
        reason = "wire vocabulary distinguishes definitive failed delivery from unconfirmed"
    )]
    Failed,
    Unconfirmed,
    Expired,
    Ineligible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum AtlasOutcome {
    Passed,
    Failed,
    Rejected,
    Merged,
    Closed,
    Expired,
    CantHold,
    Live,
    Online,
    Reached,
    Opened,
    Settled,
    Died,
    Elapsed,
    Held,
    Missing,
    HeadMoved,
    ReplyReceived,
    Cleared,
    Answered,
    Dismissed,
}

/// Strongly connected visible tasks, including a one-task self-loop. Relationships keep the exact incident evidence.
#[derive(Debug, Serialize, ToSchema)]
pub(super) struct AtlasCycle {
    pub task_keys: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum AtlasCoverage {
    /// All supported, authorized facts were read; not a claim about invisible dependencies.
    Complete,
    /// At least one readable local boundary or cycle. Trace completeness uses the relevant boundary and direction.
    Partial,
}

#[derive(Debug, Serialize, ToSchema)]
pub(super) struct AtlasVocabulary {
    pub workspace: Term,
    pub task: Term,
    pub project: Term,
}
