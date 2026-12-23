//! V1 merge execution identities, intents and observations. A wire reply is data, never a capability or a grant.

use std::fmt;
use std::num::{NonZeroI64, NonZeroU64};

use overlord_core::Error;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Forge {
    #[serde(rename = "github.com")]
    GitHub,
}

impl Forge {
    pub fn parse(origin: &str) -> Result<Self, Error> {
        match origin {
            "github.com" => Ok(Self::GitHub),
            _ => Err(Error::refused("unrecognized merge forge identity")),
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::GitHub => "github.com",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "i64", into = "i64")]
pub struct RepoId(NonZeroI64);

impl RepoId {
    pub fn parse(id: i64) -> Result<Self, Error> {
        id.try_into()
    }

    pub fn get(self) -> i64 {
        self.0.get()
    }
}

impl TryFrom<i64> for RepoId {
    type Error = Error;

    fn try_from(id: i64) -> Result<Self, Self::Error> {
        NonZeroI64::new(id)
            .filter(|id| id.get() > 0)
            .map(Self)
            .ok_or_else(|| Error::refused("merge repository ID must be positive"))
    }
}

impl From<RepoId> for i64 {
    fn from(id: RepoId) -> Self {
        id.get()
    }
}

/// Git ref spelling is literal. In particular, branch names are not case folded.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct BranchRef(String);

impl BranchRef {
    pub fn parse(literal: &str) -> Result<Self, Error> {
        literal.to_owned().try_into()
    }

    pub fn from_branch(branch: &str) -> Result<Self, Error> {
        format!("refs/heads/{branch}").try_into()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for BranchRef {
    type Error = Error;

    #[expect(
        clippy::case_sensitive_file_extension_comparisons,
        reason = "Git's ref suffix check is case-sensitive, not a file type test"
    )]
    fn try_from(literal: String) -> Result<Self, Self::Error> {
        let valid = literal.strip_prefix("refs/heads/").is_some_and(|branch| {
            !branch.ends_with('.')
                && !branch.contains("..")
                && !branch.contains("@{")
                && !branch
                    .bytes()
                    .any(|b| b <= b' ' || b == 127 || b"~^:?*[\\".contains(&b))
                && branch.split('/').all(|part| {
                    !part.is_empty() && !part.starts_with('.') && !part.ends_with(".lock")
                })
        });
        if valid {
            Ok(Self(literal))
        } else {
            Err(Error::refused("invalid literal merge branch ref"))
        }
    }
}

macro_rules! identities {
    ($($name:ident),+ $(,)?) => {$(
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String")]
        pub struct $name(String);

        impl $name {
            pub fn parse(value: &str) -> Result<Self, Error> {
                value.to_owned().try_into()
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = Error;

            fn try_from(value: String) -> Result<Self, Error> {
                if value.is_empty() || value.chars().any(|ch| ch.is_control() || ch.is_whitespace()) {
                    Err(Error::refused(concat!("invalid merge ", stringify!($name))))
                } else {
                    Ok(Self(value))
                }
            }
        }
    )+};
}

identities!(
    RefIncarnation,
    ProviderInstance,
    ProtectionRevision,
    PolicyRevision,
    OperationId,
    PrId,
    SlotId,
    SlotRevision,
    ReviewReceipt,
    GroupId,
    GroupRevision,
    Principal,
    EvidenceId,
    StoreGeneration,
    CheckPublisher,
    TransitionRevision,
);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct ObjectId(String);

impl ObjectId {
    pub fn parse(value: &str) -> Result<Self, Error> {
        value.to_owned().try_into()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ObjectId {
    type Error = Error;

    fn try_from(value: String) -> Result<Self, Error> {
        if crate::sha::is_sha40(&value) {
            Ok(Self(value))
        } else {
            Err(Error::refused("expected a full GitHub object ID"))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Owner {
    Native,
    Ecluse,
    GitHub,
}

impl fmt::Display for Owner {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Native => "Overlord",
            Self::Ecluse => "Écluse",
            Self::GitHub => "GitHub",
        })
    }
}

/// A missing name selects Native as a successor, not as the active executor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    Named(Owner),
    Default,
}

impl Selection {
    pub fn desired(self) -> Owner {
        match self {
            Self::Named(owner) => owner,
            Self::Default => Owner::Native,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaneKey {
    pub forge: Forge,
    #[serde(rename = "repo_id")]
    pub repo: RepoId,
    #[serde(rename = "target_ref")]
    pub target: BranchRef,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lane {
    #[serde(flatten)]
    pub key: LaneKey,
    pub ref_incarnation: RefIncarnation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub instance: ProviderInstance,
    pub epoch: NonZeroU64,
    pub protection_revision: ProtectionRevision,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ClaimKey {
    Pr { repo: RepoId, pr: PrId },
    Source { repo: RepoId, branch: BranchRef },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRef {
    pub source_repo_id: RepoId,
    pub source_ref: BranchRef,
}

impl SourceRef {
    pub fn claim(&self) -> ClaimKey {
        ClaimKey::Source {
            repo: self.source_repo_id,
            branch: self.source_ref.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRevision {
    pub slot_id: SlotId,
    pub slot_revision: SlotRevision,
    pub pr_id: PrId,
    pub pr_number: NonZeroU64,
    #[serde(flatten)]
    pub source: SourceRef,
    pub head: ObjectId,
    pub base_tip: ObjectId,
    pub merge_base: ObjectId,
    pub owner_review_receipt: ReviewReceipt,
}

impl PullRevision {
    pub fn claim(&self, repo: RepoId) -> ClaimKey {
        ClaimKey::Pr {
            repo,
            pr: self.pr_id.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Subject {
    Single(Box<PullRevision>),
    Train {
        group_id: GroupId,
        group_revision: GroupRevision,
        output: Box<PullRevision>,
        members: Vec<PullRevision>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub operation_id: OperationId,
    pub generation: NonZeroU64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Intent {
    Offer {
        subject: Subject,
    },
    Build {
        entry: Entry,
    },
    Dispatch {
        entry: Entry,
        candidate_generation: NonZeroU64,
    },
    Land {
        entry: Entry,
        candidate_generation: NonZeroU64,
    },
    UpdateBranch {
        subject: Subject,
    },
    Cancel {
        entry: Entry,
    },
    CloseMember {
        entry: Entry,
        member: Box<PullRevision>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectKind {
    Offer,
    Build,
    Dispatch,
    Land,
    UpdateBranch,
    Cancel,
    CloseMember,
}

impl Intent {
    pub fn kind(&self) -> EffectKind {
        match self {
            Self::Offer { .. } => EffectKind::Offer,
            Self::Build { .. } => EffectKind::Build,
            Self::Dispatch { .. } => EffectKind::Dispatch,
            Self::Land { .. } => EffectKind::Land,
            Self::UpdateBranch { .. } => EffectKind::UpdateBranch,
            Self::Cancel { .. } => EffectKind::Cancel,
            Self::CloseMember { .. } => EffectKind::CloseMember,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct V1;

impl TryFrom<u8> for V1 {
    type Error = Error;

    fn try_from(version: u8) -> Result<Self, Error> {
        if version == 1 {
            Ok(Self)
        } else {
            Err(Error::refused("unsupported merge execution version"))
        }
    }
}

impl From<V1> for u8 {
    fn from(_: V1) -> Self {
        1
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub version: V1,
    pub lane: Lane,
    pub grant: Grant,
    pub store_generation: StoreGeneration,
    pub operation_id: OperationId,
    pub attempt: NonZeroU64,
    pub policy_revision: PolicyRevision,
    pub intent: Intent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    ProtectedExactEffect,
    EpochFence,
    SharedPolicyFence,
    ExactAdmission,
    Train,
    GenerationRead,
    GenerationCancel,
    ExactMemberClose,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent capability bits in the V1 provider wire format"
)]
pub struct Capabilities {
    pub single: bool,
    pub train: bool,
    pub exact_admission: bool,
    pub protected_exact_effect: bool,
    pub epoch_fence: bool,
    pub shared_policy_fence: bool,
    pub generation_read: bool,
    pub generation_cancel: bool,
    // V1 providers do not by default promise a protected compare-and-close for train members.
    #[serde(default)]
    pub exact_member_close: bool,
}

impl Capabilities {
    pub fn required_missing(&self) -> Option<Capability> {
        [
            (
                self.protected_exact_effect,
                Capability::ProtectedExactEffect,
            ),
            (self.epoch_fence, Capability::EpochFence),
            (self.shared_policy_fence, Capability::SharedPolicyFence),
            (
                self.single && self.exact_admission,
                Capability::ExactAdmission,
            ),
            (self.generation_read, Capability::GenerationRead),
        ]
        .into_iter()
        .find_map(|(supported, capability)| (!supported).then_some(capability))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Candidate {
    pub entry: Entry,
    pub generation: NonZeroU64,
    pub integration_head: ObjectId,
    pub base_tip: ObjectId,
    pub tested_tree: ObjectId,
    pub member_heads: Vec<ObjectId>,
    pub publisher: CheckPublisher,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum EffectResult {
    Unavailable,
    Unknown,
    Admitted {
        entry_generation: NonZeroU64,
    },
    CandidateChanged {
        candidate: Candidate,
    },
    ChecksObserved {
        candidate: Candidate,
        passed: bool,
    },
    DispatchRecorded,
    Updated {
        head: ObjectId,
    },
    Landed {
        commit: ObjectId,
        tested_tree: ObjectId,
        included: Vec<PrId>,
    },
    MemberClosed,
    Ejected {
        evidence_id: EvidenceId,
    },
    Cancelled {
        evidence_id: EvidenceId,
    },
    Rejected {
        evidence_id: EvidenceId,
    },
    TooLate,
    Blocked {
        reason: String,
    },
    Stale {
        reason: String,
    },
    Conflict {
        reason: String,
    },
    Unsupported {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reply {
    pub version: V1,
    pub lane: Lane,
    pub grant: Grant,
    pub operation_id: OperationId,
    pub attempt: NonZeroU64,
    pub store_generation: StoreGeneration,
    pub result: EffectResult,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantAddress {
    pub lane: Lane,
    pub grant: Grant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inspect {
    pub version: V1,
    pub lane: Lane,
    pub intent: InspectIntent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum InspectIntent {
    Authority {
        #[serde(deserialize_with = "required_nullable")]
        previous_grant: Option<Box<GrantAddress>>,
        successor_grant: Grant,
        transition_revision: TransitionRevision,
    },
    Attempt {
        grant: Grant,
        operation_id: OperationId,
        attempt: NonZeroU64,
        store_generation: StoreGeneration,
        #[serde(deserialize_with = "required_nullable")]
        cursor: Option<u64>,
    },
}

fn required_nullable<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> Result<Option<T>, D::Error> {
    Option::deserialize(input)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FenceKind {
    CleanUnassigned,
    PriorAuthorityFenced,
    CurrentGrant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FenceReceipt {
    pub kind: FenceKind,
    #[serde(deserialize_with = "required_nullable")]
    pub previous_grant: Option<GrantAddress>,
    pub successor_grant: Grant,
    pub transition_revision: TransitionRevision,
    pub evidence_id: EvidenceId,
}

/// Provider wire data. Only an authenticated inspector that validates the proof and its effective forge enforcement
/// can turn this into an authority inspection; it is not itself a grant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum InspectAuthorityReply {
    Qualified {
        lane: Lane,
        store_generation: StoreGeneration,
        capabilities: Capabilities,
        proof: Box<FenceReceipt>,
    },
    Unqualified {
        missing: Vec<Capability>,
    },
    Unavailable {
        reason: String,
    },
    Blocked {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Observation {
    Bound(Box<Reply>),
    ExternalObserved { pr: PrId, commit: Option<ObjectId> },
    ObservationStale,
}
