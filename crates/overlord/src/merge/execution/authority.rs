//! One durable executor per forge lane. SQLite coordinates the Overlord writers sharing this store; the
//! provider/forge must reject old epochs and independently exclude alternate entrances at the effect.

use std::collections::HashSet;
use std::num::NonZeroU64;

use overlord_core::Error;
use overlord_db::Db;
use serde::{Deserialize, Serialize};

use super::contract::{
    BranchRef, Candidate, Capabilities, Capability, ClaimKey, Command, EffectKind, EffectResult,
    Entry, EvidenceId, FenceKind, Forge, GroupId, GroupRevision, Inspect, InspectAuthorityReply,
    InspectIntent, Intent, Lane, LaneKey, Observation, OperationId, Owner, Principal, PullRevision,
    Reply, RepoId, Selection, SourceRef, StoreGeneration, Subject, TransitionRevision, V1,
};
use super::store;

pub use super::contract::GrantAddress as Binding;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Active {
    pub owner: Owner,
    pub binding: Binding,
    pub store_generation: StoreGeneration,
    pub capabilities: Capabilities,
    pub evidence_id: EvidenceId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MissingEvidence {
    InventoryAndFence,
    Authentication,
    ProviderUnavailable,
    Unqualified(Capability),
    GrantChanged,
    ExternalEnrollment,
    UnexpectedEffect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Coordinator {
    MergeExecutionPass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RecoveryMode {
    ResumeOrFence,
    FenceRequired,
}

/// One recovery record per lane, not one question or notice per failed read or workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recovery {
    pub coordinator: Coordinator,
    pub outgoing: Option<Box<Active>>,
    pub legacy_owner: Option<Owner>,
    mode: RecoveryMode,
    pub missing: MissingEvidence,
    pub checks: u32,
    pub next_check: u64,
}

impl MissingEvidence {
    fn requires_fence(self) -> bool {
        matches!(self, Self::ExternalEnrollment | Self::UnexpectedEffect)
    }
}

impl Recovery {
    fn retry(&mut self, now: u64, missing: MissingEvidence) {
        if missing.requires_fence() {
            self.mode = RecoveryMode::FenceRequired;
        }
        self.missing = missing;
        self.checks = self.checks.saturating_add(1);
        self.next_check = now.saturating_add(30 << self.checks.saturating_sub(1).min(5));
    }

    pub fn action(&self) -> Option<&'static str> {
        (self.checks >= 3).then_some(match self.missing {
            MissingEvidence::Authentication => "Restore the selected provider’s authenticated lane read; verify its effective grant.",
            MissingEvidence::Unqualified(_) => "Qualify the provider’s exact protected operation and fence before granting the lane.",
            MissingEvidence::ExternalEnrollment => "Identify and revoke the alternate enrollment route at the forge, then reconcile the unowned effect.",
            MissingEvidence::UnexpectedEffect => "Reconcile the actual protected ref and per-member effects with the provider before allowing any further admission.",
            MissingEvidence::InventoryAndFence | MissingEvidence::GrantChanged | MissingEvidence::ProviderUnavailable =>
                "Obtain the provider/forge inventory and durable revocation of the outgoing authority, including in-flight effects.",
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Phase {
    Compatibility { route: LegacyRoute },
    Recovering { recovery: Recovery },
    Active { grant: Box<Active> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaneStatus {
    pub desired: Owner,
    pub revision: u64,
    pub phase: Phase,
}

impl LaneStatus {
    pub fn description(&self) -> String {
        match &self.phase {
            Phase::Compatibility { route } => format!(
                "{} · existing compatibility route (not a strict grant)",
                route.owner()
            ),
            Phase::Active { grant } => format!(
                "{} active (epoch {})",
                grant.owner, grant.binding.grant.epoch
            ),
            Phase::Recovering { recovery } => {
                let selected = if self.desired == Owner::Native {
                    "Overlord selected as default".to_owned()
                } else {
                    format!("{} selected", self.desired)
                };
                let outgoing = recovery
                    .outgoing
                    .as_deref()
                    .map(|old| old.owner)
                    .or(recovery.legacy_owner);
                let condition = outgoing.map_or_else(
                    || "waiting for proof that earlier writers cannot act".to_owned(),
                    |old| format!("waiting to fence old owner {old}"),
                );
                let action = recovery
                    .action()
                    .map_or_else(String::new, |action| format!(" · {action}"));
                format!("{selected}; {condition}{action}")
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct LaneRow {
    status: LaneStatus,
    epoch_floor: u64,
    /// Set by [`select`], which registers strict authority. Rows written before this field had no production
    /// caller of `select`, so their default `false` is accurate.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    selected: bool,
}

impl LaneRow {
    /// Overlord never recorded an owner, a selection, a grant or an outside effect here: the row only holds reads
    /// that did not place the lane, a failed read or an older build's refusal to place a lane on an absent écluse
    /// file. The next successful read places it as if no row existed. Nothing else returns a lane to a legacy route.
    fn unplaced(&self) -> bool {
        !self.selected
            && self.epoch_floor == 0
            && self.status.desired == Owner::Native
            && matches!(&self.status.phase, Phase::Recovering { recovery }
                if recovery.outgoing.is_none()
                    && recovery.legacy_owner.is_none()
                    && recovery.mode == RecoveryMode::ResumeOrFence
                    && matches!(recovery.missing, MissingEvidence::InventoryAndFence
                        | MissingEvidence::Authentication
                        | MissingEvidence::ProviderUnavailable
                        | MissingEvidence::Unqualified(_)))
    }

    fn recovering(desired: Owner, now: u64) -> Self {
        Self {
            status: LaneStatus {
                desired,
                revision: 1,
                phase: Phase::Recovering {
                    recovery: Recovery {
                        coordinator: Coordinator::MergeExecutionPass,
                        outgoing: None,
                        legacy_owner: None,
                        mode: RecoveryMode::ResumeOrFence,
                        missing: MissingEvidence::InventoryAndFence,
                        checks: 0,
                        next_check: now,
                    },
                },
            },
            epoch_floor: 0,
            selected: false,
        }
    }

    fn advance_revision(&mut self) -> Result<(), Error> {
        self.status.revision = self
            .status
            .revision
            .checked_add(1)
            .ok_or_else(|| Error::refused("merge lane revision exhausted"))?;
        Ok(())
    }

    fn freeze(&mut self, desired: Owner, why: MissingEvidence, now: u64) -> Result<(), Error> {
        self.advance_revision()?;
        let (outgoing, legacy_owner, previous_mode) = match &mut self.status.phase {
            Phase::Compatibility { route } => {
                (None, Some(route.owner()), RecoveryMode::FenceRequired)
            }
            Phase::Recovering { recovery } => (
                recovery.outgoing.take(),
                recovery.legacy_owner,
                recovery.mode,
            ),
            Phase::Active { grant } => (Some(grant.clone()), None, RecoveryMode::ResumeOrFence),
        };
        let mode = if desired != self.status.desired || why.requires_fence() {
            RecoveryMode::FenceRequired
        } else {
            previous_mode
        };
        self.status.desired = desired;
        self.status.phase = Phase::Recovering {
            recovery: Recovery {
                coordinator: Coordinator::MergeExecutionPass,
                outgoing,
                legacy_owner,
                mode,
                missing: why,
                checks: 0,
                next_check: now,
            },
        };
        Ok(())
    }
}

/// Result of an authenticated provider/forge inspection, not a deserializable assertion of trust. Implementations
/// must validate the provider's evidence against actual protection and write boundaries, not config or queue emptiness.
#[derive(Debug)]
pub enum AuthorityInspection {
    Missing(MissingEvidence),
    CleanUnassigned(Box<Active>),
    PriorAuthorityFenced {
        previous: Option<Box<Binding>>,
        successor: Box<Active>,
    },
    CurrentGrant(Box<Active>),
}

#[derive(Debug)]
pub struct RecoveryScope<'a> {
    pub lane: &'a LaneKey,
    pub desired: Owner,
    pub transition_revision: u64,
    pub epoch_floor: u64,
    pub recovery: &'a Recovery,
}

impl RecoveryScope<'_> {
    /// Build the exact read-only V1 query; the successor grant is configured at the provider/forge, not elected by
    /// looking for an empty queue. Probe revisions are stable across restarts of the same transition.
    pub fn query(&self, successor: &Binding) -> Result<Inspect, Error> {
        if &successor.lane.key != self.lane {
            return Err(Error::refused("provider grant is for a different lane"));
        }
        Ok(Inspect {
            version: V1,
            lane: successor.lane.clone(),
            intent: InspectIntent::Authority {
                previous_grant: self
                    .recovery
                    .outgoing
                    .as_ref()
                    .map(|old| Box::new(old.binding.clone())),
                successor_grant: successor.grant.clone(),
                transition_revision: TransitionRevision::parse(&format!(
                    "transition-{}",
                    self.transition_revision
                ))?,
            },
        })
    }

    /// Check the exact response binding after the adapter authenticates the provider and verifies the effective
    /// provider/forge fence. This method checks correlation, not authenticity or the truth of a JSON assertion.
    pub fn correlate_authenticated(
        &self,
        requested: &Binding,
        reply: InspectAuthorityReply,
    ) -> AuthorityInspection {
        let missing = |why| AuthorityInspection::Missing(why);
        let Ok(request) = self.query(requested) else {
            return missing(MissingEvidence::GrantChanged);
        };
        let InspectIntent::Authority {
            previous_grant,
            successor_grant,
            transition_revision,
        } = request.intent
        else {
            return missing(MissingEvidence::GrantChanged);
        };
        match reply {
            InspectAuthorityReply::Qualified {
                lane,
                store_generation,
                capabilities,
                proof,
            } if lane == request.lane
                && proof.previous_grant.as_ref() == previous_grant.as_deref()
                && proof.successor_grant == successor_grant
                && proof.transition_revision == transition_revision =>
            {
                let active = Box::new(Active {
                    owner: self.desired,
                    binding: Binding {
                        lane,
                        grant: successor_grant,
                    },
                    store_generation,
                    capabilities,
                    evidence_id: proof.evidence_id,
                });
                match proof.kind {
                    FenceKind::CleanUnassigned => AuthorityInspection::CleanUnassigned(active),
                    FenceKind::CurrentGrant => AuthorityInspection::CurrentGrant(active),
                    FenceKind::PriorAuthorityFenced => AuthorityInspection::PriorAuthorityFenced {
                        previous: previous_grant,
                        successor: active,
                    },
                }
            }
            InspectAuthorityReply::Qualified { .. } => missing(MissingEvidence::GrantChanged),
            InspectAuthorityReply::Unqualified {
                missing: capabilities,
            } => missing(capabilities.first().copied().map_or(
                MissingEvidence::InventoryAndFence,
                MissingEvidence::Unqualified,
            )),
            InspectAuthorityReply::Unavailable { .. } => {
                missing(MissingEvidence::ProviderUnavailable)
            }
            InspectAuthorityReply::Blocked { .. } => missing(MissingEvidence::InventoryAndFence),
        }
    }
}

/// Trusted adapter code only. `send` is called once, after durable reservation. At the final effect the adapter must
/// compare the entire grant plus exact command, revocable policy and subject/candidate revisions. A failed check is
/// never re-executed by a different adapter. This interface is not an endpoint for user-supplied evidence.
pub trait Inspector {
    fn owner(&self) -> Owner;
    fn inspect(&self, recovery: &RecoveryScope<'_>) -> AuthorityInspection;
}

pub trait Provider: Inspector {
    /// Check the exact current grant and effective capabilities before reserving work. `send` still needs the
    /// atomic effect-time fence; a positive read immediately before sending is not that fence.
    fn verify_current(&self, expected: &Active) -> Result<(), MissingEvidence>;
    fn send(&self, dispatch: Dispatch<'_>) -> Option<Reply>;
}

/// Non-serializable local authorization to send this exact operation once through the selected adapter.
#[derive(Debug)]
pub struct Dispatch<'a> {
    command: &'a Command,
    principal: &'a Principal,
}

impl Dispatch<'_> {
    pub fn command(&self) -> &Command {
        self.command
    }
    pub fn principal(&self) -> &Principal {
        self.principal
    }
}

/// Current providers do not implement a strict exact effect. No compatibility wire response can promote a lane.
#[derive(Debug)]
pub struct ExistingProvider(pub Owner);

impl Inspector for ExistingProvider {
    fn owner(&self) -> Owner {
        self.0
    }

    fn inspect(&self, _: &RecoveryScope<'_>) -> AuthorityInspection {
        AuthorityInspection::Missing(MissingEvidence::Unqualified(match self.0 {
            Owner::Native => Capability::ProtectedExactEffect,
            Owner::Ecluse => Capability::ExactAdmission,
            Owner::GitHub => Capability::EpochFence,
        }))
    }
}

pub fn status(db: &Db, lane: &LaneKey) -> Result<Option<LaneStatus>, Error> {
    Ok(store::lane::<LaneRow>(db, lane)?.map(|row| row.status))
}

/// Persist desired selection immediately. This operation never assigns or revokes forge rights.
pub fn select(
    db: &Db,
    lane: &LaneKey,
    selection: Selection,
    now: u64,
) -> Result<LaneStatus, Error> {
    let desired = selection.desired();
    db.atomically(|| {
        let mut row = match store::lane::<LaneRow>(db, lane)? {
            Some(row)
                if row.status.desired == desired
                    && !matches!(row.status.phase, Phase::Compatibility { .. }) =>
            {
                if row.selected {
                    return Ok(row.status);
                }
                row
            }
            Some(mut row) => {
                row.freeze(desired, MissingEvidence::InventoryAndFence, now)?;
                row
            }
            None => LaneRow::recovering(desired, now),
        };
        row.selected = true;
        store::put_lane(db, lane, &row)?;
        Ok(row.status)
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "owner", rename_all = "snake_case")]
pub enum LegacyRoute {
    Native,
    Ecluse {
        label: String,
        admission_checks: Vec<String>,
    },
}

impl LegacyRoute {
    fn owner(&self) -> Owner {
        match self {
            Self::Native => Owner::Native,
            Self::Ecluse { .. } => Owner::Ecluse,
        }
    }
}

/// Preserve a legacy route only while it is unchanged. Registering strict authority, encountering unknown
/// discovery, or changing the route permanently ends compatibility on this lane. Only a verified grant can resume.
/// A lane that was never placed ([`LaneRow::unplaced`]) takes the route of its first successful read.
pub(in crate::merge) fn compatibility(
    db: &Db,
    lane: &LaneKey,
    observation: Result<LegacyRoute, MissingEvidence>,
    now: u64,
) -> Result<LaneStatus, Error> {
    db.atomically(|| {
        let existing = store::lane::<LaneRow>(db, lane)?;
        let desired = observation.as_ref().map_or(Owner::Native, LegacyRoute::owner);
        let row = match (existing, observation) {
            (Some(row), Ok(route)) if matches!(&row.status.phase, Phase::Compatibility { route: pinned } if pinned == &route) => return Ok(row.status),
            (Some(row), Ok(route)) if row.unplaced() => {
                // The revision keeps rising: a permit read before this transition never matches the placed lane.
                let mut placed = place(db, lane, route, now)?;
                placed.status.revision = row.status.revision;
                placed.advance_revision()?;
                placed
            }
            (Some(row), _) if !matches!(row.status.phase, Phase::Compatibility { .. }) => return Ok(row.status),
            (Some(mut row), observation) => {
                row.freeze(desired, observation.err().unwrap_or(MissingEvidence::InventoryAndFence), now)?;
                row
            }
            (None, Ok(route)) => place(db, lane, route, now)?,
            (None, Err(why)) => {
                let mut row = LaneRow::recovering(desired, now);
                row.freeze(desired, why, now)?;
                row
            }
        };
        store::put_lane(db, lane, &row)?;
        Ok(row.status)
    })
}

/// The first route of a lane with no recorded owner. A route that replaces the other legacy owner's recorded
/// history must fence that owner first. A verified-absent écluse file on a lane Overlord never labelled names no
/// writer but Overlord's own land: écluse admits only labelled pull requests, and Overlord labels only where the file
/// is. Such a lane takes the native route. It is not asked for a strict fence: no provider in this build can give
/// one ([`ExistingProvider`]), so the lane would recover forever.
fn place(db: &Db, lane: &LaneKey, route: LegacyRoute, now: u64) -> Result<LaneRow, Error> {
    let fence = |desired, previous| {
        let mut row = LaneRow::recovering(desired, now);
        if let Phase::Recovering { recovery } = &mut row.status.phase {
            recovery.legacy_owner = Some(previous);
            recovery.mode = RecoveryMode::FenceRequired;
        }
        row
    };
    Ok(match route {
        LegacyRoute::Native if legacy_ecluse_history(db, lane)? => {
            fence(Owner::Native, Owner::Ecluse)
        }
        LegacyRoute::Ecluse { .. }
            if legacy_native_history(db, lane)? && !legacy_ecluse_history(db, lane)? =>
        {
            fence(Owner::Ecluse, Owner::Native)
        }
        route => {
            let mut row = LaneRow::recovering(route.owner(), now);
            row.status.phase = Phase::Compatibility { route };
            row
        }
    })
}

fn legacy_ecluse_history(db: &Db, lane: &LaneKey) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_event e JOIN merge_slot s USING(workspace,slot_no)
            JOIN task_links l USING(workspace,slot_no)
            WHERE e.kind='ecluse-labelled' AND l.repo_id=?1 AND 'refs/heads/' || s.base=?2)",
        rusqlite::params![lane.repo.get(), lane.target.as_str()],
        |row| row.get(0),
    )?)
}

fn legacy_native_history(db: &Db, lane: &LaneKey) -> Result<bool, Error> {
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM merge_event e JOIN merge_slot s USING(workspace,slot_no)
            JOIN task_links l USING(workspace,slot_no)
            WHERE e.kind='land-merged' AND l.repo_id=?1 AND 'refs/heads/' || s.base=?2
              AND l.pr=s.pr AND l.merge_sha=e.detail AND l.state='merged')",
        rusqlite::params![lane.repo.get(), lane.target.as_str()],
        |row| row.get(0),
    )?)
}

pub fn freeze(db: &Db, lane: &LaneKey, why: MissingEvidence, now: u64) -> Result<(), Error> {
    db.atomically(|| {
        let mut row = store::lane::<LaneRow>(db, lane)?
            .unwrap_or_else(|| LaneRow::recovering(Owner::Native, now));
        if matches!(&row.status.phase, Phase::Recovering { recovery } if recovery.missing == why
            && (!why.requires_fence() || recovery.mode == RecoveryMode::FenceRequired))
        {
            return Ok(());
        }
        row.freeze(row.status.desired, why, now)?;
        store::put_lane(db, lane, &row)
    })
}

/// Advance every due recovery independently of open slots. Only compare-and-set on the exact inspected state.
pub fn recover_due(db: &Db, now: u64, providers: &[&dyn Inspector]) -> Result<(), Error> {
    for (lane, row) in store::lanes::<LaneRow>(db)? {
        let Phase::Recovering { recovery } = &row.status.phase else {
            continue;
        };
        if recovery.next_check > now {
            continue;
        }
        let inspected = providers
            .iter()
            .find(|provider| provider.owner() == row.status.desired)
            .map_or(
                AuthorityInspection::Missing(MissingEvidence::ProviderUnavailable),
                |provider| {
                    provider.inspect(&RecoveryScope {
                        lane: &lane,
                        desired: row.status.desired,
                        transition_revision: row.status.revision,
                        epoch_floor: row.epoch_floor,
                        recovery,
                    })
                },
            );
        db.atomically(|| finish_recovery(db, &lane, row, inspected, now))?;
    }
    Ok(())
}

fn finish_recovery(
    db: &Db,
    lane: &LaneKey,
    mut inspected_row: LaneRow,
    inspection: AuthorityInspection,
    now: u64,
) -> Result<(), Error> {
    if store::lane::<LaneRow>(db, lane)?.as_ref() != Some(&inspected_row) {
        return Ok(());
    }
    let Phase::Recovering { recovery } = &mut inspected_row.status.phase else {
        return Ok(());
    };
    let grant = match inspection {
        AuthorityInspection::Missing(why) => {
            recovery.retry(now, why);
            return store::put_lane(db, lane, &inspected_row);
        }
        AuthorityInspection::CleanUnassigned(grant)
            if inspected_row.epoch_floor == 0
                && recovery.outgoing.is_none()
                && recovery.legacy_owner.is_none()
                && recovery.mode == RecoveryMode::ResumeOrFence =>
        {
            grant
        }
        AuthorityInspection::PriorAuthorityFenced {
            previous,
            successor,
        } if previous.as_deref() == recovery.outgoing.as_ref().map(|old| &old.binding)
            && successor.binding.grant.epoch.get() > inspected_row.epoch_floor =>
        {
            successor
        }
        AuthorityInspection::CurrentGrant(grant)
            if recovery.outgoing.as_deref() == Some(&grant)
                && recovery.mode == RecoveryMode::ResumeOrFence =>
        {
            grant
        }
        AuthorityInspection::CleanUnassigned(_)
        | AuthorityInspection::PriorAuthorityFenced { .. }
        | AuthorityInspection::CurrentGrant(_) => {
            recovery.retry(now, MissingEvidence::InventoryAndFence);
            return store::put_lane(db, lane, &inspected_row);
        }
    };
    if &grant.binding.lane.key != lane || grant.owner != inspected_row.status.desired {
        recovery.retry(now, MissingEvidence::GrantChanged);
        return store::put_lane(db, lane, &inspected_row);
    }
    if let Some(missing) = grant.capabilities.required_missing() {
        recovery.retry(now, MissingEvidence::Unqualified(missing));
        return store::put_lane(db, lane, &inspected_row);
    }
    if grant.binding.grant.epoch.get() > inspected_row.epoch_floor {
        fence_operations(db, lane, grant.binding.grant.epoch)?;
        retire_unoffered_groups(db, lane, grant.binding.grant.epoch)?;
    }
    inspected_row.epoch_floor = grant.binding.grant.epoch.get();
    inspected_row.advance_revision()?;
    inspected_row.status.phase = Phase::Active { grant };
    store::put_lane(db, lane, &inspected_row)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Outcome {
    Unknown,
    FencedUnknown,
    Unsupported { capability: Capability },
    Reply { reply: Box<Reply> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Recorded {
    principal: Principal,
    command: Command,
    provider: Owner,
    store_generation: StoreGeneration,
    outcome: Outcome,
    /// The first acknowledgement, retained independently of subsequent candidate/check/terminal observations.
    acknowledgement: Option<Box<Reply>>,
    progress: Option<Progress>,
    lineage: Lineage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Lineage {
    Current,
    Fenced,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Progress {
    Queued,
    Candidate {
        candidate: Candidate,
        passed: bool,
        built_by: OperationId,
    },
    Working {
        operation: OperationId,
        before: Option<Candidate>,
    },
    Landed {
        closed: HashSet<super::contract::PrId>,
    },
    Terminal,
}

fn fence_operations(db: &Db, lane: &LaneKey, epoch: NonZeroU64) -> Result<(), Error> {
    for id in store::operation_ids(db, lane)? {
        let Some(mut record) = store::operation::<Recorded>(db, lane, &id)? else {
            continue;
        };
        if record.command.grant.epoch >= epoch || record.lineage == Lineage::Fenced {
            continue;
        }
        if record.outcome == Outcome::Unknown {
            record.outcome = Outcome::FencedUnknown;
        }
        record.lineage = Lineage::Fenced;
        store::put_operation(db, lane, &id, &record)?;
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Blocked(Blocked),
    Unsupported(Capability),
    Stale,
    Conflict,
    Recorded(Outcome),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blocked {
    Inactive,
    Policy,
    Claim,
    Retired,
    Order,
    Candidate,
    Pending,
}

/// Exact subject policy from the owner gates, re-read inside the store writer. Never synthesized from provider
/// history or a green candidate. Unfulfilled hard constraints/holds (manual, release, or carried) refuse a send.
#[derive(Debug)]
pub enum Policy {
    Blocked,
    WaitingForPredecessor,
    Authorized {
        revision: super::contract::PolicyRevision,
        subject: Box<Subject>,
    },
    WithdrawAuthorized,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Holder {
    Single(OperationId),
    Group(GroupId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Claim {
    Reserved { binding: Binding, holder: Holder },
    Retired,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub group_id: GroupId,
    pub revision: GroupRevision,
    pub output: SourceRef,
    pub members: Vec<DraftMember>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftMember {
    pub lane: Lane,
    pub pull: PullRevision,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Group {
    binding: Binding,
    draft: Draft,
    revisions: HashSet<GroupRevision>,
    output: Option<PullRevision>,
    offer: Option<OperationId>,
    retired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupEdit {
    Declare(Draft),
    SetMembers {
        expected: GroupRevision,
        draft: Draft,
    },
    Assemble {
        id: GroupId,
        revision: GroupRevision,
        output: Box<PullRevision>,
    },
    Retire {
        id: GroupId,
        revision: GroupRevision,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GroupResult {
    Applied,
    AlreadyApplied,
    Stale,
    Blocked(Blocked),
    Unsupported,
}

fn group_claims(
    repo: RepoId,
    draft: &Draft,
    output: Option<&PullRevision>,
) -> Option<HashSet<ClaimKey>> {
    let mut keys = HashSet::from([draft.output.claim()]);
    if let Some(output) = output
        && !keys.insert(output.claim(repo))
    {
        return None;
    }
    for member in &draft.members {
        let pull = &member.pull;
        if !keys.insert(pull.claim(repo)) || !keys.insert(pull.source.claim()) {
            return None;
        }
    }
    Some(keys)
}

fn retire_group(db: &Db, lane: &LaneKey, group: &mut Group) -> Result<(), Error> {
    let id = &group.draft.group_id;
    let claims = group_claims(lane.repo, &group.draft, group.output.as_ref())
        .ok_or_else(|| Error::internal("group has incompatible execution claims"))?;
    let holder = Holder::Group(id.clone());
    if claims_blocker(db, &group.binding, &holder, &claims)?.is_some() {
        return Err(Error::internal(
            "refusing to retire a group whose claims changed",
        ));
    }
    for claim in claims {
        store::delete_claim(db, lane.forge, &claim)?;
    }
    store::put_claim(db, lane.forge, &group.draft.output.claim(), &Claim::Retired)?;
    if let Some(output) = &group.output {
        store::put_claim(db, lane.forge, &output.claim(lane.repo), &Claim::Retired)?;
    }
    group.retired = true;
    store::put_group(db, lane, id, group)
}

fn retire_unoffered_groups(db: &Db, lane: &LaneKey, next: NonZeroU64) -> Result<(), Error> {
    for id in store::group_ids(db, lane)? {
        if let Some(mut group) = store::group::<Group>(db, lane, &id)?
            && group.binding.grant.epoch < next
            && !group.retired
            && group.offer.is_none()
        {
            retire_group(db, lane, &mut group)?;
        }
    }
    Ok(())
}

fn claims_blocker(
    db: &Db,
    binding: &Binding,
    holder: &Holder,
    keys: &HashSet<ClaimKey>,
) -> Result<Option<Blocked>, Error> {
    for key in keys {
        match store::claim::<Claim>(db, binding.lane.key.forge, key)? {
            Some(Claim::Retired) => return Ok(Some(Blocked::Retired)),
            Some(Claim::Reserved {
                binding: current,
                holder: owner,
            }) if &current != binding || &owner != holder => {
                return Ok(Some(Blocked::Claim));
            }
            None | Some(Claim::Reserved { .. }) => {}
        }
    }
    Ok(None)
}

fn assign_claims(
    db: &Db,
    binding: &Binding,
    holder: Holder,
    keys: &HashSet<ClaimKey>,
) -> Result<(), Error> {
    let claim = Claim::Reserved {
        binding: binding.clone(),
        holder,
    };
    for key in keys {
        store::put_claim(db, binding.lane.key.forge, key, &claim)?;
    }
    Ok(())
}

fn active_for(db: &Db, binding: &Binding) -> Result<Option<Box<Active>>, Error> {
    Ok(
        store::lane::<LaneRow>(db, &binding.lane.key)?.and_then(|row| match row.status.phase {
            Phase::Active { grant } if &grant.binding == binding => Some(grant),
            _ => None,
        }),
    )
}

/// Group declaration/edit/assembly uses the same identities as admission. Held removal is retirement, never a
/// mutation of an already assembled output. Unresolved old offers retain their claims until reconciled.
pub fn edit_group(
    db: &Db,
    binding: &Binding,
    edit: &GroupEdit,
    policy_allows_members: impl FnOnce(&Db, &Draft) -> Result<bool, Error>,
) -> Result<GroupResult, Error> {
    db.atomically(|| {
        let Some(grant) = active_for(db, binding)? else {
            return Ok(GroupResult::Blocked(Blocked::Inactive));
        };
        if !grant.capabilities.train {
            return Ok(GroupResult::Unsupported);
        }
        let key = &binding.lane.key;
        let group_id = match edit {
            GroupEdit::Declare(draft) | GroupEdit::SetMembers { draft, .. } => &draft.group_id,
            GroupEdit::Assemble { id, .. } | GroupEdit::Retire { id, .. } => id,
        };
        let prior = store::group::<Group>(db, key, group_id)?;
        let (mut group, old_claims) = match (edit, prior) {
            (GroupEdit::Declare(draft), None) => (
                Group {
                    binding: binding.clone(),
                    draft: draft.clone(),
                    revisions: HashSet::from([draft.revision.clone()]),
                    output: None,
                    offer: None,
                    retired: false,
                },
                None,
            ),
            (GroupEdit::Declare(draft), Some(old))
                if old.binding == *binding && old.draft == *draft && !old.retired =>
            {
                return Ok(GroupResult::AlreadyApplied);
            }
            (_, Some(old)) if old.retired => return Ok(GroupResult::Blocked(Blocked::Retired)),
            (_, Some(old)) if old.binding != *binding => return Ok(GroupResult::Stale),
            (_, Some(old)) if old.offer.is_some() => {
                return Ok(GroupResult::Blocked(Blocked::Pending));
            }
            (GroupEdit::Declare(_), Some(_)) | (_, None) => return Ok(GroupResult::Stale),
            (_, Some(old)) => {
                let claims = group_claims(key.repo, &old.draft, old.output.as_ref());
                (old, claims)
            }
        };
        match edit {
            GroupEdit::Declare(_) => {}
            GroupEdit::SetMembers { expected, draft } => {
                if group.draft.revision != *expected
                    || group.revisions.contains(&draft.revision)
                    || group.draft.output != draft.output
                    || group.output.is_some()
                {
                    return Ok(GroupResult::Stale);
                }
                group.revisions.insert(draft.revision.clone());
                group.draft = draft.clone();
            }
            GroupEdit::Assemble {
                revision, output, ..
            } => {
                if group.draft.revision != *revision
                    || group.draft.output != output.source
                    || group.output.is_some()
                    || group
                        .draft
                        .members
                        .iter()
                        .any(|member| member.pull.base_tip != output.base_tip)
                {
                    return Ok(GroupResult::Stale);
                }
                group.output = Some(*output.clone());
            }
            GroupEdit::Retire { revision, .. } => {
                if group.draft.revision != *revision {
                    return Ok(GroupResult::Stale);
                }
                retire_group(db, key, &mut group)?;
                return Ok(GroupResult::Applied);
            }
        }
        if group.draft.members.is_empty()
            || group
                .draft
                .members
                .iter()
                .any(|member| member.lane != binding.lane)
            || !policy_allows_members(db, &group.draft)?
        {
            return Ok(GroupResult::Blocked(Blocked::Policy));
        }
        let Some(claims) = group_claims(key.repo, &group.draft, group.output.as_ref()) else {
            return Ok(GroupResult::Blocked(Blocked::Claim));
        };
        let holder = Holder::Group(group_id.clone());
        if let Some(reason) = claims_blocker(db, binding, &holder, &claims)? {
            return Ok(GroupResult::Blocked(reason));
        }
        for old in old_claims
            .into_iter()
            .flatten()
            .filter(|old| !claims.contains(old))
        {
            store::delete_claim(db, key.forge, &old)?;
        }
        assign_claims(db, binding, holder, &claims)?;
        store::put_group(db, key, group_id, &group)?;
        Ok(GroupResult::Applied)
    })
}

/// Submit through exactly the active adapter. The policy closure must read existing gates and return the current
/// exact subject/receipt (not the input command). It runs in the same writer transaction as the send claim.
pub fn execute(
    db: &Db,
    provider: &dyn Provider,
    principal: &Principal,
    command: &Command,
    now: u64,
    policy: impl FnOnce(&Db, &Subject) -> Result<Policy, Error>,
) -> Result<Decision, Error> {
    let owner = provider.owner();
    if let Some(prior) = store::operation::<Recorded>(db, &command.lane.key, &command.operation_id)?
    {
        return Ok(replay(prior, owner, principal, command));
    }
    let binding = Binding {
        lane: command.lane.clone(),
        grant: command.grant.clone(),
    };
    let Some(active) = active_for(db, &binding)?.filter(|active| {
        active.owner == owner && active.store_generation == command.store_generation
    }) else {
        return Ok(Decision::Blocked(Blocked::Inactive));
    };
    if let Err(why) = provider.verify_current(&active) {
        db.atomically(|| -> Result<(), Error> {
            if active_for(db, &binding)?.as_deref() == Some(&active) {
                freeze(db, &command.lane.key, why, now)?;
            }
            Ok(())
        })?;
        return Ok(Decision::Blocked(Blocked::Inactive));
    }
    // Do not compose prepare + remote send inside another transaction: only a committed reservation may dispatch.
    let prepared = db.tx(|_| {
        if active_for(db, &binding)?.as_deref() != Some(&active) {
            return Ok(Prepared::Stop(Decision::Stale));
        }
        prepare(db, owner, principal, command, policy)
    })?;
    let Prepared::Send = prepared else {
        return Ok(prepared.decision());
    };
    let Some(reply) = provider.send(Dispatch { command, principal }) else {
        return Ok(Decision::Recorded(Outcome::Unknown));
    };
    correlate(db, owner, reply, now)
}

fn replay(prior: Recorded, owner: Owner, principal: &Principal, command: &Command) -> Decision {
    if prior.command == *command && prior.principal == *principal && prior.provider == owner {
        match prior.outcome {
            Outcome::Unsupported { capability } => Decision::Unsupported(capability),
            other => Decision::Recorded(
                prior
                    .acknowledgement
                    .map_or(other, |reply| Outcome::Reply { reply }),
            ),
        }
    } else {
        Decision::Conflict
    }
}

#[derive(Debug)]
enum Prepared {
    Send,
    Stop(Decision),
}

impl Prepared {
    fn decision(self) -> Decision {
        match self {
            Self::Send => Decision::Recorded(Outcome::Unknown),
            Self::Stop(decision) => decision,
        }
    }
}

fn prepare(
    db: &Db,
    owner: Owner,
    principal: &Principal,
    command: &Command,
    policy: impl FnOnce(&Db, &Subject) -> Result<Policy, Error>,
) -> Result<Prepared, Error> {
    let stop = |decision| Ok(Prepared::Stop(decision));
    let key = &command.lane.key;
    if let Some(prior) = store::operation::<Recorded>(db, key, &command.operation_id)? {
        return stop(replay(prior, owner, principal, command));
    }
    let binding = Binding {
        lane: command.lane.clone(),
        grant: command.grant.clone(),
    };
    let Some(active) = active_for(db, &binding)? else {
        return stop(Decision::Blocked(Blocked::Inactive));
    };
    if active.owner != owner || active.store_generation != command.store_generation {
        return stop(Decision::Blocked(Blocked::Inactive));
    }
    let unsupported = |capability| -> Result<Prepared, Error> {
        store::insert_operation(
            db,
            key,
            &command.operation_id,
            &Recorded {
                principal: principal.clone(),
                command: command.clone(),
                provider: owner,
                store_generation: active.store_generation.clone(),
                outcome: Outcome::Unsupported { capability },
                acknowledgement: None,
                progress: None,
                lineage: Lineage::Current,
            },
        )?;
        stop(Decision::Unsupported(capability))
    };
    if let Some(missing) = active.capabilities.required_missing() {
        return unsupported(missing);
    }
    if command.intent.kind() == EffectKind::Cancel && !active.capabilities.generation_cancel {
        return unsupported(Capability::GenerationCancel);
    }
    if command.intent.kind() == EffectKind::CloseMember && !active.capabilities.exact_member_close {
        return unsupported(Capability::ExactMemberClose);
    }
    let mut entry = None;
    let subject = match &command.intent {
        Intent::Offer { subject } | Intent::UpdateBranch { subject } => subject,
        Intent::Build { entry: e }
        | Intent::Dispatch { entry: e, .. }
        | Intent::Land { entry: e, .. }
        | Intent::Cancel { entry: e }
        | Intent::CloseMember { entry: e, .. } => {
            let Some(found) = bound_entry(db, command, e, owner)? else {
                return stop(Decision::Stale);
            };
            entry = Some(found);
            let Some(Recorded {
                command:
                    Command {
                        intent: Intent::Offer { subject },
                        ..
                    },
                ..
            }) = &entry
            else {
                return stop(Decision::Stale);
            };
            subject
        }
    };
    if matches!(subject, Subject::Train { .. }) && !active.capabilities.train {
        return unsupported(Capability::Train);
    }
    match policy(db, subject)? {
        Policy::Blocked => return stop(Decision::Blocked(Blocked::Policy)),
        Policy::WaitingForPredecessor => return stop(Decision::Blocked(Blocked::Order)),
        Policy::Authorized {
            revision,
            subject: current,
        } if revision == command.policy_revision && current.as_ref() == subject => {}
        Policy::WithdrawAuthorized if matches!(command.intent, Intent::Cancel { .. }) => {}
        Policy::Authorized { .. } | Policy::WithdrawAuthorized => return stop(Decision::Stale),
    }
    match (&command.intent, subject) {
        (Intent::Offer { .. } | Intent::UpdateBranch { .. }, Subject::Single(pull)) => {
            let claims = HashSet::from([pull.claim(key.repo), pull.source.claim()]);
            let holder = Holder::Single(command.operation_id.clone());
            if let Some(reason) = claims_blocker(db, &binding, &holder, &claims)? {
                return stop(Decision::Blocked(reason));
            }
            assign_claims(db, &binding, holder, &claims)?;
        }
        (
            Intent::Offer { .. },
            Subject::Train {
                group_id,
                group_revision,
                output,
                members,
            },
        ) => {
            let Some(mut group) = store::group::<Group>(db, key, group_id)? else {
                return stop(Decision::Stale);
            };
            if group.retired {
                return stop(Decision::Blocked(Blocked::Retired));
            }
            if group.offer.is_some() {
                return stop(Decision::Blocked(Blocked::Pending));
            }
            if group.binding != binding
                || &group.draft.revision != group_revision
                || group
                    .draft
                    .members
                    .iter()
                    .map(|member| &member.pull)
                    .ne(members)
                || group.output.as_ref() != Some(output.as_ref())
            {
                return stop(Decision::Stale);
            }
            group.offer = Some(command.operation_id.clone());
            store::put_group(db, key, group_id, &group)?;
        }
        (Intent::UpdateBranch { .. }, Subject::Train { .. }) => {
            return unsupported(Capability::Train);
        }
        _ => {}
    }
    if let Some(mut offer) = entry {
        let Some(progress) = &offer.progress else {
            return stop(Decision::Stale);
        };
        match &command.intent {
            Intent::Dispatch {
                candidate_generation,
                ..
            }
            | Intent::Land {
                candidate_generation,
                ..
            } => {
                if !matches!(progress, Progress::Candidate { candidate, passed: true, .. } if candidate.generation == *candidate_generation)
                {
                    return stop(Decision::Blocked(Blocked::Candidate));
                }
                offer.progress = Some(Progress::Working {
                    operation: command.operation_id.clone(),
                    before: match progress {
                        Progress::Candidate { candidate, .. } => Some(candidate.clone()),
                        _ => None,
                    },
                });
            }
            Intent::Build { .. } | Intent::Cancel { .. } => {
                if !matches!(progress, Progress::Queued | Progress::Candidate { .. }) {
                    return stop(Decision::Blocked(Blocked::Pending));
                }
                // A build/cancel with a lost result must not race dispatch or another build/cancel.
                offer.progress = Some(Progress::Working {
                    operation: command.operation_id.clone(),
                    before: match progress {
                        Progress::Candidate { candidate, .. } => Some(candidate.clone()),
                        _ => None,
                    },
                });
            }
            Intent::CloseMember { member, .. } => {
                if !matches!(&offer.command.intent, Intent::Offer { subject: Subject::Train { members, .. } } if members.contains(member))
                    || !matches!(progress, Progress::Landed { closed } if !closed.contains(&member.pr_id))
                {
                    return stop(Decision::Stale);
                }
                if let Some(Progress::Landed { closed }) = &mut offer.progress {
                    closed.insert(member.pr_id.clone());
                }
            }
            Intent::Offer { .. } | Intent::UpdateBranch { .. } => return stop(Decision::Stale),
        }
        store::put_operation(db, key, &offer.command.operation_id, &offer)?;
    }
    store::insert_operation(
        db,
        key,
        &command.operation_id,
        &Recorded {
            principal: principal.clone(),
            command: command.clone(),
            provider: owner,
            store_generation: active.store_generation,
            outcome: Outcome::Unknown,
            acknowledgement: None,
            progress: None,
            lineage: Lineage::Current,
        },
    )?;
    Ok(Prepared::Send)
}

fn bound_entry(
    db: &Db,
    command: &Command,
    entry: &Entry,
    owner: Owner,
) -> Result<Option<Recorded>, Error> {
    Ok(
        store::operation::<Recorded>(db, &command.lane.key, &entry.operation_id)?.filter(|prior| {
            prior.command.lane == command.lane
                && prior.command.grant == command.grant
                && prior.command.attempt == command.attempt
                && prior.provider == owner
                && prior.store_generation == command.store_generation
                && matches!(&prior.outcome, Outcome::Reply { reply } if matches!(reply.result,
            EffectResult::Admitted { entry_generation } if entry_generation == entry.generation))
        }),
    )
}

/// Build a read-only query from the original durable reservation, never from the lane's current owner. This remains
/// valid for historical attempts after an ownership transition and can only be used to settle the exact operation.
pub fn attempt_inspection(
    db: &Db,
    lane: &LaneKey,
    operation: &OperationId,
    cursor: Option<u64>,
) -> Result<Option<(Owner, Inspect)>, Error> {
    let Some(record) = store::operation::<Recorded>(db, lane, operation)? else {
        return Ok(None);
    };
    if record.command.lane.key != *lane || matches!(record.outcome, Outcome::Unsupported { .. }) {
        return Ok(None);
    }
    Ok(Some((
        record.provider,
        Inspect {
            version: V1,
            lane: record.command.lane,
            intent: InspectIntent::Attempt {
                grant: record.command.grant,
                operation_id: record.command.operation_id,
                attempt: record.command.attempt,
                store_generation: record.store_generation,
                cursor,
            },
        },
    )))
}

/// A read arriving after a deadline, restart or ownership change can only settle its original operation. An
/// unbound external effect freezes the lane; it is not misattributed to a queued operation.
pub fn observe(
    db: &Db,
    lane: &LaneKey,
    owner: Owner,
    observation: Observation,
    now: u64,
) -> Result<Decision, Error> {
    match observation {
        Observation::Bound(reply) if &reply.lane.key == lane => correlate(db, owner, *reply, now),
        Observation::Bound(_) => Ok(Decision::Stale),
        Observation::ObservationStale => Ok(Decision::Blocked(Blocked::Pending)),
        Observation::ExternalObserved { .. } => {
            freeze(db, lane, MissingEvidence::ExternalEnrollment, now)?;
            Ok(Decision::Blocked(Blocked::Inactive))
        }
    }
}

fn correlate(db: &Db, owner: Owner, reply: Reply, now: u64) -> Result<Decision, Error> {
    db.atomically(|| {
        let key = &reply.lane.key;
        let Some(mut record) = store::operation::<Recorded>(db, key, &reply.operation_id)? else { return Ok(Decision::Stale) };
        if matches!(record.outcome, Outcome::Unsupported { .. }) { return Ok(Decision::Stale); }
        if record.provider != owner || record.command.lane != reply.lane || record.command.grant != reply.grant
            || record.command.attempt != reply.attempt || record.store_generation != reply.store_generation {
            return Ok(Decision::Stale);
        }
        if matches!(reply.result, EffectResult::Unknown | EffectResult::Unavailable | EffectResult::TooLate
            | EffectResult::Blocked { .. } | EffectResult::Stale { .. } | EffectResult::Conflict { .. }
            | EffectResult::Unsupported { .. }) { return Ok(Decision::Recorded(record.outcome)); }
        if let Outcome::Reply { reply: prior } = &record.outcome {
            if **prior == reply { return Ok(Decision::Recorded(record.outcome)); }
            // Candidate check evidence is a later observation on a completed build, not a new build receipt.
            let checks = matches!((&prior.result, &reply.result),
                (EffectResult::CandidateChanged { candidate: before }, EffectResult::ChecksObserved { candidate: after, .. })
                | (EffectResult::ChecksObserved { candidate: before, passed: true }, EffectResult::ChecksObserved { candidate: after, passed: false })
                if before == after);
            let final_effect = matches!((&prior.result, &reply.result),
                (EffectResult::DispatchRecorded, EffectResult::Landed { .. } | EffectResult::Ejected { .. } | EffectResult::Rejected { .. })
                | (EffectResult::CandidateChanged { .. } | EffectResult::ChecksObserved { .. }, EffectResult::Ejected { .. }));
            let cancelled_or_ejected = matches!((&prior.result, &reply.result),
                (EffectResult::Admitted { .. }, EffectResult::Cancelled { .. } | EffectResult::Ejected { .. }));
            if !checks && !final_effect && !cancelled_or_ejected {
                return Ok(Decision::Conflict);
            }
        }
        if !result_matches(&record.command.intent, &reply.result) {
            let desired = store::lane::<LaneRow>(db, key)?.map_or(Owner::Native, |row| row.status.desired);
            if desired == owner && active_for(db, &Binding { lane: reply.lane.clone(), grant: reply.grant.clone() })?.is_some() {
                freeze(db, key, MissingEvidence::GrantChanged, now)?;
            }
            return Ok(Decision::Recorded(record.outcome));
        }
        if record.lineage == Lineage::Fenced {
            if !settle_fenced_claim(db, &record, &reply)? { return Ok(Decision::Stale); }
            match reply.result {
                EffectResult::Admitted { .. } if record.progress.is_none() => {
                    // History still has a live entry to reconcile, but fenced progress never feeds the scheduler.
                    record.progress = Some(Progress::Queued);
                }
                EffectResult::Rejected { .. } | EffectResult::Cancelled { .. } | EffectResult::Ejected { .. }
                | EffectResult::Landed { .. } | EffectResult::Updated { .. } | EffectResult::MemberClosed => {
                    record.progress = Some(Progress::Terminal);
                }
                _ => {}
            }
        } else if !project(db, &mut record, &reply)? {
            if matches!(reply.result, EffectResult::Landed { .. }) &&
                active_for(db, &Binding { lane: reply.lane.clone(), grant: reply.grant.clone() })?.is_some() {
                freeze(db, key, MissingEvidence::UnexpectedEffect, now)?;
            }
            return Ok(Decision::Stale);
        }
        let previous = std::mem::replace(&mut record.outcome, Outcome::Reply { reply: Box::new(reply) });
        if record.acknowledgement.is_none()
            && let Outcome::Reply { reply } = previous {
            record.acknowledgement = Some(reply);
        }
        store::put_operation(db, &record.command.lane.key, &record.command.operation_id, &record)?;
        Ok(Decision::Recorded(record.outcome))
    })
}

fn result_matches(intent: &Intent, result: &EffectResult) -> bool {
    matches!(result, EffectResult::Rejected { .. })
        || matches!(
            (intent.kind(), result),
            (
                EffectKind::Offer,
                EffectResult::Admitted { .. }
                    | EffectResult::Cancelled { .. }
                    | EffectResult::Ejected { .. }
            ) | (
                EffectKind::Build,
                EffectResult::CandidateChanged { .. }
                    | EffectResult::ChecksObserved { .. }
                    | EffectResult::Ejected { .. }
            ) | (
                EffectKind::Dispatch | EffectKind::Land,
                EffectResult::DispatchRecorded
                    | EffectResult::Landed { .. }
                    | EffectResult::Ejected { .. }
            ) | (EffectKind::UpdateBranch, EffectResult::Updated { .. })
                | (EffectKind::Cancel, EffectResult::Cancelled { .. })
                | (EffectKind::CloseMember, EffectResult::MemberClosed)
        )
}

fn project(db: &Db, record: &mut Recorded, reply: &Reply) -> Result<bool, Error> {
    let key = &record.command.lane.key;
    match (&record.command.intent, &reply.result) {
        (Intent::Offer { .. }, EffectResult::Admitted { .. }) => {
            record.progress = Some(Progress::Queued);
        }
        (Intent::Offer { subject } | Intent::UpdateBranch { subject }, _) => {
            release_subject(db, &record.command, subject)?;
            record.progress = Some(Progress::Terminal);
        }
        (intent, result) => {
            let entry = match intent {
                Intent::Build { entry }
                | Intent::Dispatch { entry, .. }
                | Intent::Land { entry, .. }
                | Intent::Cancel { entry }
                | Intent::CloseMember { entry, .. } => entry,
                Intent::Offer { .. } | Intent::UpdateBranch { .. } => return Ok(false),
            };
            let Some(mut offer) = bound_entry(db, &record.command, entry, record.provider)? else {
                return Ok(false);
            };
            if offer.lineage == Lineage::Fenced {
                return Ok(false);
            }
            let Intent::Offer { subject } = &offer.command.intent else {
                return Ok(false);
            };
            if matches!(intent, Intent::CloseMember { .. }) {
                return Ok(true);
            }
            let before = match &offer.progress {
                Some(Progress::Working { operation, before })
                    if operation == &reply.operation_id =>
                {
                    before.as_ref()
                }
                Some(Progress::Candidate {
                    candidate,
                    built_by,
                    ..
                }) if built_by == &reply.operation_id
                    && (matches!(result, EffectResult::ChecksObserved { candidate: check, .. } if check == candidate)
                        || matches!(result, EffectResult::Ejected { .. })) =>
                {
                    Some(candidate)
                }
                _ => return Ok(false),
            };
            offer.progress = Some(match result {
                EffectResult::CandidateChanged { candidate }
                | EffectResult::ChecksObserved { candidate, .. } => {
                    if &candidate.entry != entry || !candidate_binds(candidate, subject) {
                        return Ok(false);
                    }
                    if before.is_some_and(|latest| {
                        latest.generation > candidate.generation
                            || (latest.generation == candidate.generation
                                && (latest != candidate
                                    || !matches!(offer.progress, Some(Progress::Candidate { .. }))))
                    }) {
                        return Ok(false);
                    }
                    Progress::Candidate {
                        candidate: candidate.clone(),
                        passed: matches!(result, EffectResult::ChecksObserved { passed: true, .. }),
                        built_by: reply.operation_id.clone(),
                    }
                }
                EffectResult::Landed {
                    included,
                    tested_tree,
                    ..
                } => {
                    if included
                        .iter()
                        .ne(subject_members(subject).map(|p| &p.pr_id))
                        || !before.is_some_and(|candidate| candidate.tested_tree == *tested_tree)
                    {
                        return Ok(false);
                    }
                    if matches!(subject, Subject::Single(_)) {
                        release_subject(db, &offer.command, subject)?;
                    }
                    Progress::Landed {
                        closed: HashSet::new(),
                    }
                }
                EffectResult::Cancelled { .. } | EffectResult::Ejected { .. } => {
                    release_subject(db, &offer.command, subject)?;
                    Progress::Terminal
                }
                EffectResult::DispatchRecorded => return Ok(true),
                EffectResult::Rejected { .. } => Progress::Queued,
                _ => return Ok(false),
            });
            store::put_operation(db, key, &entry.operation_id, &offer)?;
        }
    }
    Ok(true)
}

/// Definitive old-epoch evidence releases only the original holder. The old progress remains historical and
/// cannot run the current scheduler or satisfy a candidate gate. A lost result by itself keeps the claim.
fn settle_fenced_claim(db: &Db, record: &Recorded, reply: &Reply) -> Result<bool, Error> {
    match (&record.command.intent, &reply.result) {
        (
            Intent::Offer { subject },
            EffectResult::Rejected { .. }
            | EffectResult::Cancelled { .. }
            | EffectResult::Ejected { .. },
        )
        | (
            Intent::UpdateBranch { subject },
            EffectResult::Rejected { .. } | EffectResult::Updated { .. },
        ) => {
            release_fenced_subject(db, &record.command, subject)?;
        }
        (
            Intent::Build { entry }
            | Intent::Dispatch { entry, .. }
            | Intent::Land { entry, .. }
            | Intent::Cancel { entry },
            EffectResult::Cancelled { .. }
            | EffectResult::Ejected { .. }
            | EffectResult::Landed { .. },
        ) => {
            if let Some(mut offer) = bound_entry(db, &record.command, entry, record.provider)?
                && offer.lineage == Lineage::Fenced
                && let Intent::Offer { subject } = &offer.command.intent
            {
                if let EffectResult::Landed {
                    included,
                    tested_tree,
                    ..
                } = &reply.result
                    && (included
                        .iter()
                        .ne(subject_members(subject).map(|p| &p.pr_id))
                        || !matches!(&offer.progress, Some(Progress::Working { operation, before: Some(candidate) })
                            if operation == &reply.operation_id && &candidate.tested_tree == tested_tree))
                {
                    return Ok(false);
                }
                release_fenced_subject(db, &offer.command, subject)?;
                offer.progress = Some(Progress::Terminal);
                store::put_operation(db, &record.command.lane.key, &entry.operation_id, &offer)?;
            } else {
                return Ok(false);
            }
        }
        _ => {}
    }
    Ok(true)
}

fn release_fenced_subject(db: &Db, command: &Command, subject: &Subject) -> Result<(), Error> {
    if let Subject::Train { group_id, .. } = subject {
        let lane = &command.lane.key;
        if let Some(mut group) = store::group::<Group>(db, lane, group_id)?
            && !group.retired
            && group.binding.lane == command.lane
            && group.binding.grant == command.grant
            && group.offer.as_ref() == Some(&command.operation_id)
        {
            retire_group(db, lane, &mut group)?;
        }
        Ok(())
    } else {
        release_subject(db, command, subject)
    }
}

fn release_subject(db: &Db, command: &Command, subject: &Subject) -> Result<(), Error> {
    let key = &command.lane.key;
    match subject {
        Subject::Single(pull) => {
            for id in [pull.claim(key.repo), pull.source.claim()] {
                if matches!(store::claim::<Claim>(db, key.forge, &id)?, Some(Claim::Reserved { binding, holder: Holder::Single(op) })
                    if binding.lane == command.lane && binding.grant == command.grant && op == command.operation_id)
                {
                    store::delete_claim(db, key.forge, &id)?;
                }
            }
        }
        Subject::Train { group_id, .. } => {
            if let Some(mut group) = store::group::<Group>(db, key, group_id)?
                && group.binding.lane == command.lane
                && group.binding.grant == command.grant
                && group.offer.as_ref() == Some(&command.operation_id)
            {
                group.offer = None;
                store::put_group(db, key, group_id, &group)?;
            }
        }
    }
    Ok(())
}

fn subject_members(subject: &Subject) -> impl Iterator<Item = &PullRevision> {
    match subject {
        Subject::Single(pull) => std::slice::from_ref(pull.as_ref()).iter(),
        Subject::Train { members, .. } => members.iter(),
    }
}

fn candidate_binds(candidate: &Candidate, subject: &Subject) -> bool {
    let output = match subject {
        Subject::Single(pull) | Subject::Train { output: pull, .. } => pull,
    };
    candidate.base_tip == output.base_tip
        && candidate
            .member_heads
            .iter()
            .eq(subject_members(subject).map(|p| &p.head))
}

pub(super) fn publish_blockers(db: &Db, now: f64) -> Result<(), Error> {
    for (lane, row) in store::lanes::<LaneRow>(db)? {
        use std::fmt::Write as _;

        if matches!(row.status.phase, Phase::Compatibility { .. }) {
            continue;
        }

        // Host alert keys cannot contain refs. A lane row has a stable SQLite identity, even after ref recreation.
        let key = format!("merge-execution-{}", store::lane_id(db, &lane)?);
        if let Phase::Recovering { recovery } = &row.status.phase
            && let Some(action) = recovery.action()
        {
            let what = format!(
                "Merge execution blocked: {} #{}",
                lane.forge.key(),
                lane.repo.get()
            );
            let mut why = format!(
                "{} · {:?} · {} checks, next at {} · {:?}. {action}",
                row.status.description(),
                recovery.missing,
                recovery.checks,
                recovery.next_check,
                recovery.coordinator
            );
            for id in pending_operations(db, &lane)?.iter().take(3) {
                let shown: String = id.as_str().chars().take(55).collect();
                write!(why, " · {shown}").map_err(Error::internal)?;
            }
            let mut statement = db.conn().prepare_cached(
                "SELECT id,pr FROM merge_execution_legacy_effects
                  WHERE forge=?1 AND repo=?2 AND target=?3 ORDER BY id DESC LIMIT 3",
            )?;
            let legacy = statement.query_map(
                rusqlite::params![lane.forge.key(), lane.repo.get(), lane.target.as_str()],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
            )?;
            for effect in legacy {
                let (id, pr) = effect?;
                write!(why, " · legacy write {id} (#{pr})").map_err(Error::internal)?;
            }
            crate::store::host_alerts::keep(db, &key, Some((&what, &why)), now)?;
        } else {
            crate::store::host_alerts::keep(db, &key, None, now)?;
        }
    }
    Ok(())
}

pub fn pending_operations(db: &Db, key: &LaneKey) -> Result<Vec<OperationId>, Error> {
    let mut pending = Vec::new();
    for id in store::operation_ids(db, key)? {
        if store::operation::<Recorded>(db, key, &id)?.is_some_and(|record| {
            matches!(record.outcome, Outcome::Unknown | Outcome::FencedUnknown)
                || matches!(
                    record.progress,
                    Some(Progress::Queued | Progress::Candidate { .. } | Progress::Working { .. })
                )
        }) {
            pending.push(id);
        }
    }
    Ok(pending)
}

/// Legacy identifiers are only a locator for recovery/status. They never construct a `Lane` (ref incarnation).
pub(in crate::merge) fn legacy_key(
    db: &Db,
    workspace: &str,
    slot: i64,
    base: &str,
) -> Result<Option<LaneKey>, Error> {
    use rusqlite::OptionalExtension as _;
    let repo: Option<i64> = db.conn().query_row(
        "SELECT repo_id FROM task_links WHERE workspace=?1 AND slot_no=?2 AND repo_id IS NOT NULL
          ORDER BY seen_ts DESC LIMIT 1", rusqlite::params![workspace, slot], |row| row.get(0),
    ).optional()?;
    repo.map(|id| {
        Ok(LaneKey {
            forge: Forge::GitHub,
            repo: RepoId::parse(id)?,
            target: BranchRef::from_branch(base)?,
        })
    })
    .transpose()
}

#[cfg(test)]
mod tests;
