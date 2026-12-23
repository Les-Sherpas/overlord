#![allow(clippy::unwrap_used)]

use std::cell::{Cell, RefCell};
use std::num::NonZeroU32;

use overlord_core::Env;
use overlord_db::testdb;
use serde_json::Value;

use super::*;
use crate::merge::execution::contract::{
    CheckPublisher, ObjectId, PolicyRevision, PrId, ProtectionRevision, ProviderInstance,
    RefIncarnation, ReviewReceipt, SlotId, SlotRevision, V1,
};

// Synthetic pair shared with the separately owned Écluse V1 adapter. No real repository, users or receipts.
const OFFER: &str = r#"{"version":1,"lane":{"forge":"github.com","repo_id":101,"target_ref":"refs/heads/main","ref_incarnation":"ref-inc-1"},"grant":{"instance":"ecluse-office","epoch":1,"protection_revision":"rules-1"},"store_generation":"store-1","operation_id":"offer-41","attempt":1,"policy_revision":"policy-1","intent":{"kind":"offer","subject":{"kind":"single","slot_id":"slot-41","slot_revision":"slot-r2","pr_id":"PR_demo_7","pr_number":7,"source_repo_id":101,"source_ref":"refs/heads/topic","head":"1111111111111111111111111111111111111111","base_tip":"2222222222222222222222222222222222222222","merge_base":"3333333333333333333333333333333333333333","owner_review_receipt":"omp-run-demo"}}}"#;
const ACK: &str = r#"{"version":1,"lane":{"forge":"github.com","repo_id":101,"target_ref":"refs/heads/main","ref_incarnation":"ref-inc-1"},"grant":{"instance":"ecluse-office","epoch":1,"protection_revision":"rules-1"},"operation_id":"offer-41","attempt":1,"store_generation":"store-1","result":{"kind":"admitted","entry_generation":1}}"#;

fn nz(value: u64) -> NonZeroU64 {
    NonZeroU64::new(value).unwrap()
}

fn cmd() -> Command {
    serde_json::from_str(OFFER).unwrap()
}

fn principal(name: &str) -> Principal {
    Principal::parse(name).unwrap()
}

fn offer_subject(cmd: &Command) -> &Subject {
    let Intent::Offer { subject } = &cmd.intent else {
        unreachable!()
    };
    subject
}

fn single(cmd: &Command) -> PullRevision {
    let Subject::Single(pull) = offer_subject(cmd) else {
        unreachable!()
    };
    *pull.clone()
}

fn reply(cmd: &Command, result: EffectResult) -> Reply {
    Reply {
        version: V1,
        lane: cmd.lane.clone(),
        grant: cmd.grant.clone(),
        store_generation: cmd.store_generation.clone(),
        operation_id: cmd.operation_id.clone(),
        attempt: cmd.attempt,
        result,
    }
}

fn capability(train: bool) -> Capabilities {
    Capabilities {
        single: true,
        train,
        exact_admission: true,
        protected_exact_effect: true,
        epoch_fence: true,
        shared_policy_fence: true,
        generation_read: true,
        generation_cancel: true,
        exact_member_close: false,
    }
}

fn bound(command: &Command, owner: Owner, train: bool) -> Active {
    Active {
        owner,
        binding: Binding {
            lane: command.lane.clone(),
            grant: command.grant.clone(),
        },
        store_generation: command.store_generation.clone(),
        capabilities: capability(train),
        evidence_id: EvidenceId::parse("fence-1").unwrap(),
    }
}

#[derive(Debug)]
struct Adapter {
    owner: Owner,
    inspected: RefCell<Option<AuthorityInspection>>,
    writes: Cell<u32>,
    response: RefCell<Option<EffectResult>>,
    drift: Cell<Option<MissingEvidence>>,
}

impl Adapter {
    fn new(owner: Owner) -> Self {
        Self {
            owner,
            inspected: RefCell::new(None),
            writes: Cell::new(0),
            response: RefCell::new(None),
            drift: Cell::new(None),
        }
    }

    fn inspection(&self, evidence: AuthorityInspection) {
        self.inspected.replace(Some(evidence));
    }
}

impl Inspector for Adapter {
    fn owner(&self) -> Owner {
        self.owner
    }

    fn inspect(&self, _: &RecoveryScope<'_>) -> AuthorityInspection {
        self.inspected
            .take()
            .unwrap_or(AuthorityInspection::Missing(
                MissingEvidence::Authentication,
            ))
    }
}

impl Provider for Adapter {
    fn verify_current(&self, _: &Active) -> Result<(), MissingEvidence> {
        self.drift.get().map_or(Ok(()), Err)
    }

    fn send(&self, send: Dispatch<'_>) -> Option<Reply> {
        self.writes.set(self.writes.get() + 1);
        self.response
            .take()
            .map(|result| reply(send.command(), result))
    }
}

fn clean(db: &Db, command: &Command, adapter: &Adapter, train: bool) {
    let key = &command.lane.key;
    select(
        db,
        key,
        if adapter.owner == Owner::Native {
            Selection::Default
        } else {
            Selection::Named(adapter.owner)
        },
        100,
    )
    .unwrap();
    adapter.inspection(AuthorityInspection::CleanUnassigned(Box::new(bound(
        command,
        adapter.owner,
        train,
    ))));
    recover_due(db, 100, &[adapter]).unwrap();
}

fn run(db: &Db, adapter: &Adapter, command: &Command) -> Decision {
    execute(
        db,
        adapter,
        &principal("policy-caller"),
        command,
        100,
        |_, subject| {
            Ok(Policy::Authorized {
                revision: PolicyRevision::parse("policy-1")?,
                subject: Box::new(subject.clone()),
            })
        },
    )
    .unwrap()
}

#[test]
fn v1_fixture_round_trips_and_proven_unassigned_uses_native_only() {
    let db = testdb();
    let command = cmd();
    for (input, value) in [
        (OFFER, serde_json::to_value(&command).unwrap()),
        (
            ACK,
            serde_json::to_value(serde_json::from_str::<Reply>(ACK).unwrap()).unwrap(),
        ),
    ] {
        assert_eq!(serde_json::from_str::<Value>(input).unwrap(), value);
    }
    let ecluse = Adapter::new(Owner::Ecluse);
    let native = Adapter::new(Owner::Native);
    clean(&db, &command, &native, false);
    assert_eq!(
        status(&db, &command.lane.key)
            .unwrap()
            .unwrap()
            .description(),
        "Overlord active (epoch 1)"
    );
    assert_eq!(
        run(&db, &ecluse, &command),
        Decision::Blocked(Blocked::Inactive)
    );
    native.response.replace(Some(EffectResult::Admitted {
        entry_generation: nz(1),
    }));
    assert_eq!(
        run(&db, &native, &command),
        Decision::Recorded(Outcome::Reply {
            reply: Box::new(serde_json::from_str(ACK).unwrap())
        })
    );
    assert_eq!((native.writes.get(), ecluse.writes.get()), (1, 0));
}

#[test]
fn uncertainty_restart_and_lost_ack_wait_for_positive_fence() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("authority.db");
    let db = Db::open(&path, &Env::default()).unwrap();
    let old = cmd();
    let key = &old.lane.key;
    let ecluse = Adapter::new(Owner::Ecluse);
    let native = Adapter::new(Owner::Native);
    clean(&db, &old, &ecluse, false);
    assert_eq!(
        run(&db, &ecluse, &old),
        Decision::Recorded(Outcome::Unknown)
    );
    let selected = select(&db, key, Selection::Default, 101).unwrap();
    assert_eq!(
        selected.description(),
        "Overlord selected as default; waiting to fence old owner Écluse"
    );
    let mut new = old.clone();
    new.grant.epoch = nz(2);
    new.operation_id = OperationId::parse("new-native").unwrap();
    new.lane.ref_incarnation = RefIncarnation::parse("ref-recreated").unwrap();
    // Rollback/restart cannot resubmit the same key, nor make timeout/401/empty observation proof.
    drop(db);
    let db = Db::open(&path, &Env::default()).unwrap();
    let replay = || run(&db, &ecluse, &old);
    assert_eq!(replay(), Decision::Recorded(Outcome::Unknown));
    assert_eq!(
        run(&db, &native, &new),
        Decision::Blocked(Blocked::Inactive)
    );
    assert_eq!(
        observe(&db, key, Owner::Ecluse, Observation::ObservationStale, 102).unwrap(),
        Decision::Blocked(Blocked::Pending)
    );
    for now in [101, 131, 191, 192, 400] {
        recover_due(&db, now, &[&ecluse, &native]).unwrap();
        publish_blockers(&db, 500.0).unwrap();
    }
    let alerts = crate::store::host_alerts::live(&db, 500.0).unwrap();
    assert_eq!(alerts.len(), 1);
    assert!(alerts.first().unwrap().why.contains("offer-41"));
    assert!(alerts.first().unwrap().why.contains("Authentication"));
    assert_eq!(
        run(&db, &native, &new),
        Decision::Blocked(Blocked::Inactive)
    );
    native.inspection(AuthorityInspection::PriorAuthorityFenced {
        previous: Some(Box::new(bound(&old, Owner::Ecluse, false).binding)),
        successor: Box::new(bound(&new, Owner::Native, false)),
    });
    recover_due(&db, 641, &[&ecluse, &native]).unwrap();
    publish_blockers(&db, 641.0).unwrap();
    assert_eq!(
        crate::store::host_alerts::live(&db, 641.0)
            .unwrap()
            .as_slice(),
        []
    );
    assert_eq!(replay(), Decision::Recorded(Outcome::FencedUnknown));
    let late = reply(
        &old,
        EffectResult::Admitted {
            entry_generation: nz(1),
        },
    );
    assert!(matches!(
        observe(
            &db,
            key,
            Owner::Ecluse,
            Observation::Bound(Box::new(late)),
            642
        )
        .unwrap(),
        Decision::Recorded(_)
    ));
    assert_eq!(
        status(&db, key).unwrap().unwrap().description(),
        "Overlord active (epoch 2)"
    );
    assert_eq!(run(&db, &native, &new), Decision::Blocked(Blocked::Claim));
    let Subject::Single(pull) = new_intent(&mut new) else {
        unreachable!()
    };
    pull.pr_id = PrId::parse("PR_new").unwrap();
    pull.source.source_ref = BranchRef::from_branch("new-topic").unwrap();
    assert_eq!(
        run(&db, &native, &new),
        Decision::Recorded(Outcome::Unknown)
    );
    assert_eq!((native.writes.get(), ecluse.writes.get()), (1, 1));
}

fn new_intent(command: &mut Command) -> &mut Subject {
    let Intent::Offer { subject } = &mut command.intent else {
        unreachable!()
    };
    subject
}

#[test]
fn same_principal_regrant_cannot_replay_an_old_send_or_recreate_its_epoch() {
    let db = testdb();
    let command = cmd();
    let key = &command.lane.key;
    let native = Adapter::new(Owner::Native);
    clean(&db, &command, &native, false);
    // Crash after claiming the send but before making it: timing and an empty journal read cannot prove no send.
    let p = principal("policy-caller");
    let prepared = db
        .tx(|_| {
            prepare(&db, Owner::Native, &p, &command, |_, subject| {
                Ok(Policy::Authorized {
                    revision: PolicyRevision::parse("policy-1")?,
                    subject: Box::new(subject.clone()),
                })
            })
        })
        .unwrap();
    assert!(matches!(prepared, Prepared::Send));
    freeze(&db, key, MissingEvidence::GrantChanged, 101).unwrap();
    let old = Box::new(bound(&command, Owner::Native, false));
    native.inspection(AuthorityInspection::PriorAuthorityFenced {
        previous: Some(Box::new(old.binding.clone())),
        successor: old.clone(),
    });
    recover_due(&db, 101, &[&native]).unwrap();
    assert!(matches!(
        status(&db, key).unwrap().unwrap().phase,
        Phase::Recovering { .. }
    ));
    assert_eq!(
        run(&db, &native, &command),
        Decision::Recorded(Outcome::Unknown)
    );
    let mut replacement = command.clone();
    replacement.lane.ref_incarnation = RefIncarnation::parse("after-recreate").unwrap();
    replacement.grant.epoch = nz(2);
    native.inspection(AuthorityInspection::PriorAuthorityFenced {
        previous: Some(Box::new(old.binding.clone())),
        successor: Box::new(bound(&replacement, Owner::Native, false)),
    });
    recover_due(&db, 131, &[&native]).unwrap();
    assert_eq!(
        run(&db, &native, &command),
        Decision::Recorded(Outcome::FencedUnknown)
    );
    let mut old_new_key = command.clone();
    old_new_key.operation_id = OperationId::parse("old-same-principal").unwrap();
    assert_eq!(
        run(&db, &native, &old_new_key),
        Decision::Blocked(Blocked::Inactive)
    );
    assert_eq!(native.writes.get(), 0);
}

#[test]
fn exact_recovery_can_resume_an_unchanged_grant_but_not_after_external_enrollment() {
    let db = testdb();
    let command = cmd();
    let key = &command.lane.key;
    let native = Adapter::new(Owner::Native);
    clean(&db, &command, &native, false);
    let grant = Box::new(bound(&command, Owner::Native, false));
    freeze(&db, key, MissingEvidence::ProviderUnavailable, 101).unwrap();
    // No watcher registered; the schedule stays durable and later observations are still processed.
    recover_due(&db, 101, &[]).unwrap();
    native.inspection(AuthorityInspection::CurrentGrant(grant.clone()));
    recover_due(&db, 131, &[&native]).unwrap();
    assert!(matches!(
        status(&db, key).unwrap().unwrap().phase,
        Phase::Active { .. }
    ));
    let event = Observation::ExternalObserved {
        pr: single(&command).pr_id,
        commit: None,
    };
    observe(&db, key, Owner::GitHub, event, 132).unwrap();
    native.inspection(AuthorityInspection::CurrentGrant(grant));
    recover_due(&db, 132, &[&native]).unwrap();
    assert_eq!(
        run(&db, &native, &command),
        Decision::Blocked(Blocked::Inactive)
    );
    assert_eq!(native.writes.get(), 0);
}

#[test]
fn two_connections_cannot_admit_a_singleton_while_its_train_claims_membership() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("concurrent.db");
    let primary = Db::open(&path, &Env::default()).unwrap();
    let worker = Db::open(&path, &Env::default()).unwrap();
    let command = cmd();
    let native = Adapter::new(Owner::Native);
    clean(&primary, &command, &native, true);
    let binding = bound(&command, Owner::Native, true).binding;
    let member = single(&command);
    let group = GroupEdit::Declare(Draft {
        group_id: GroupId::parse("concurrent-group").unwrap(),
        revision: GroupRevision::parse("draft-1").unwrap(),
        output: SourceRef {
            source_repo_id: member.source.source_repo_id,
            source_ref: BranchRef::from_branch("train/concurrent").unwrap(),
        },
        members: vec![DraftMember {
            lane: binding.lane.clone(),
            pull: member,
        }],
    });
    let race = std::sync::Barrier::new(2);
    let (solo, grouped) = std::thread::scope(|scope| {
        let gate = &race;
        let group = scope.spawn(move || {
            gate.wait();
            edit_group(&worker, &binding, &group, |_, _| Ok(true)).unwrap()
        });
        race.wait();
        let solo = run(&primary, &native, &command);
        (solo, group.join().unwrap())
    });
    assert!(
        matches!(
            (&solo, grouped),
            (
                Decision::Recorded(Outcome::Unknown),
                GroupResult::Blocked(Blocked::Claim)
            ) | (Decision::Blocked(Blocked::Claim), GroupResult::Applied)
        ),
        "{solo:?}, {grouped:?}"
    );
    assert_eq!(
        native.writes.get(),
        u32::from(matches!(solo, Decision::Recorded(_)))
    );
}

#[test]
fn same_repo_and_pr_identity_survive_workspace_aliases_and_retarget() {
    let db = testdb();
    let old = cmd();
    let native = Adapter::new(Owner::Native);
    clean(&db, &old, &native, false);
    assert_eq!(
        run(&db, &native, &old),
        Decision::Recorded(Outcome::Unknown)
    );
    let mut alias = old.clone();
    alias.operation_id = OperationId::parse("workspace-b-slot").unwrap();
    let Subject::Single(pull) = new_intent(&mut alias) else {
        unreachable!()
    };
    pull.slot_id = SlotId::parse("workspace-b/one").unwrap();
    assert_eq!(run(&db, &native, &alias), Decision::Blocked(Blocked::Claim));
    alias.lane.key.target = BranchRef::from_branch("release").unwrap();
    clean(&db, &alias, &native, false);
    assert_eq!(run(&db, &native, &alias), Decision::Blocked(Blocked::Claim));
    alias.operation_id = old.operation_id.clone();
    assert_eq!(run(&db, &native, &alias), Decision::Conflict);
    assert_eq!(native.writes.get(), 1);
}

#[test]
fn held_group_members_cannot_be_substituted_and_retired_output_is_not_reused() {
    let db = testdb();
    let command = cmd();
    let native = Adapter::new(Owner::Native);
    clean(&db, &command, &native, true);
    let binding = bound(&command, Owner::Native, true).binding;
    let member = single(&command);
    let mut output = member.clone();
    output.source.source_ref = BranchRef::from_branch("train/demo").unwrap();
    output.pr_id = PrId::parse("PR_output").unwrap();
    let draft = Draft {
        group_id: GroupId::parse("group-demo").unwrap(),
        revision: GroupRevision::parse("draft-1").unwrap(),
        output: output.source.clone(),
        members: vec![DraftMember {
            lane: binding.lane.clone(),
            pull: member.clone(),
        }],
    };
    let declare = GroupEdit::Declare(draft.clone());
    assert_eq!(
        edit_group(&db, &binding, &declare, |_, _| Ok(false)).unwrap(),
        GroupResult::Blocked(Blocked::Policy)
    );
    assert_eq!(
        edit_group(&db, &binding, &declare, |_, _| Ok(true)).unwrap(),
        GroupResult::Applied
    );
    assert_eq!(
        run(&db, &native, &command),
        Decision::Blocked(Blocked::Claim)
    );
    let assemble = GroupEdit::Assemble {
        id: draft.group_id.clone(),
        revision: draft.revision.clone(),
        output: Box::new(output.clone()),
    };
    assert_eq!(
        edit_group(&db, &binding, &assemble, |_, _| Ok(true)).unwrap(),
        GroupResult::Applied
    );
    let mut group_offer = command.clone();
    group_offer.intent = Intent::Offer {
        subject: Subject::Train {
            group_id: draft.group_id.clone(),
            group_revision: draft.revision.clone(),
            output: Box::new(output.clone()),
            members: vec![member],
        },
    };
    let worker = principal("policy-caller");
    assert_eq!(
        execute(&db, &native, &worker, &group_offer, 100, |_, _| Ok(
            Policy::Blocked
        ))
        .unwrap(),
        Decision::Blocked(Blocked::Policy)
    );
    let retire = GroupEdit::Retire {
        id: draft.group_id,
        revision: draft.revision,
    };
    assert_eq!(
        edit_group(&db, &binding, &retire, |_, _| unreachable!()).unwrap(),
        GroupResult::Applied
    );
    let mut single_output = command.clone();
    output.pr_id = PrId::parse("another-pr-same-source").unwrap();
    single_output.intent = Intent::Offer {
        subject: Subject::Single(Box::new(output.clone())),
    };
    assert_eq!(
        run(&db, &native, &single_output),
        Decision::Blocked(Blocked::Retired)
    );
    output.source.source_repo_id = RepoId::parse(999).unwrap(); // same branch spelling is harmless in a different fork
    single_output.intent = Intent::Offer {
        subject: Subject::Single(Box::new(output)),
    };
    assert_eq!(
        run(&db, &native, &single_output),
        Decision::Recorded(Outcome::Unknown)
    );
    assert_eq!(native.writes.get(), 1);
}

#[test]
fn unsupported_trains_stale_policy_order_and_release_gate_do_not_send() {
    let db = testdb();
    let command = cmd();
    let ecluse = Adapter::new(Owner::Ecluse);
    let native = Adapter::new(Owner::Native);
    clean(&db, &command, &ecluse, false);
    let mut train = command.clone();
    train.intent = Intent::Offer {
        subject: Subject::Train {
            group_id: GroupId::parse("group-demo").unwrap(),
            group_revision: GroupRevision::parse("draft-1").unwrap(),
            output: Box::new(single(&command)),
            members: vec![single(&command)],
        },
    };
    assert_eq!(
        run(&db, &ecluse, &train),
        Decision::Unsupported(Capability::Train)
    );
    assert_eq!(
        run(&db, &native, &train),
        Decision::Blocked(Blocked::Inactive)
    );
    let p = principal("policy-caller");
    let release_pending = Cell::new(true);
    let manual_hold = Cell::new(true);
    let policy = |_: &Db, _: &Subject| {
        if release_pending.get() || manual_hold.get() {
            Ok(Policy::Blocked)
        } else {
            Ok(Policy::WaitingForPredecessor)
        }
    };
    assert_eq!(
        execute(&db, &ecluse, &p, &command, 100, policy).unwrap(),
        Decision::Blocked(Blocked::Policy)
    );
    release_pending.set(false);
    assert_eq!(
        execute(&db, &ecluse, &p, &command, 100, policy).unwrap(),
        Decision::Blocked(Blocked::Policy)
    );
    manual_hold.set(false);
    assert_eq!(
        execute(&db, &ecluse, &p, &command, 100, policy).unwrap(),
        Decision::Blocked(Blocked::Order)
    );
    for change in ["head", "base", "receipt", "slot"] {
        let mut current = single(&command);
        let oid = || ObjectId::parse("4444444444444444444444444444444444444444").unwrap();
        match change {
            "head" => current.head = oid(),
            "base" => current.base_tip = oid(),
            "receipt" => {
                current.owner_review_receipt = ReviewReceipt::parse("new-receipt").unwrap();
            }
            _ => current.slot_revision = SlotRevision::parse("slot-r3").unwrap(),
        }
        assert_eq!(
            execute(&db, &ecluse, &p, &command, 100, |_, _| Ok(
                Policy::Authorized {
                    revision: PolicyRevision::parse("policy-1")?,
                    subject: Box::new(Subject::Single(Box::new(current))),
                }
            ))
            .unwrap(),
            Decision::Stale
        );
    }
    assert_eq!((native.writes.get(), ecluse.writes.get()), (0, 0));
}

#[test]
fn late_candidate_check_cannot_authorize_new_build_or_unbound_landing() {
    let db = testdb();
    let offer = cmd();
    let native = Adapter::new(Owner::Native);
    clean(&db, &offer, &native, false);
    native.response.replace(Some(EffectResult::Admitted {
        entry_generation: nz(1),
    }));
    run(&db, &native, &offer);
    let entry = Entry {
        operation_id: offer.operation_id.clone(),
        generation: nz(1),
    };
    let mut first = offer.clone();
    first.operation_id = OperationId::parse("build-1").unwrap();
    first.intent = Intent::Build {
        entry: entry.clone(),
    };
    let pull = single(&offer);
    let candidate = Candidate {
        entry: entry.clone(),
        generation: nz(1),
        integration_head: pull.head.clone(),
        base_tip: pull.base_tip.clone(),
        tested_tree: pull.head.clone(),
        member_heads: vec![pull.head],
        publisher: CheckPublisher::parse("queue-publisher").unwrap(),
    };
    native
        .response
        .replace(Some(EffectResult::CandidateChanged {
            candidate: candidate.clone(),
        }));
    run(&db, &native, &first);
    let mut second = first.clone();
    second.operation_id = OperationId::parse("build-2").unwrap();
    assert_eq!(
        run(&db, &native, &second),
        Decision::Recorded(Outcome::Unknown)
    );
    let late = reply(
        &first,
        EffectResult::ChecksObserved {
            candidate,
            passed: true,
        },
    );
    assert_eq!(
        observe(
            &db,
            &offer.lane.key,
            Owner::Native,
            Observation::Bound(Box::new(late)),
            102
        )
        .unwrap(),
        Decision::Stale
    );
    let mut dispatch = offer.clone();
    dispatch.operation_id = OperationId::parse("dispatch").unwrap();
    dispatch.intent = Intent::Dispatch {
        entry,
        candidate_generation: nz(1),
    };
    assert_eq!(
        run(&db, &native, &dispatch),
        Decision::Blocked(Blocked::Candidate)
    );
    assert_eq!(native.writes.get(), 3); // offer plus two builds; no protected write
}

#[test]
fn capability_loss_holds_strict_lane_without_legacy_or_native_fallback() {
    let db = testdb();
    let command = cmd();
    let ecluse = Adapter::new(Owner::Ecluse);
    let native = Adapter::new(Owner::Native);
    clean(&db, &command, &ecluse, false);
    ecluse.drift.set(Some(MissingEvidence::Unqualified(
        Capability::GenerationRead,
    )));
    assert_eq!(
        run(&db, &ecluse, &command),
        Decision::Blocked(Blocked::Inactive)
    );
    let lane = &command.lane.key;
    let legacy = compatibility(&db, lane, Ok(LegacyRoute::Native), 100).unwrap();
    assert!(
        matches!(legacy.phase, Phase::Recovering { recovery } if recovery.missing == MissingEvidence::Unqualified(Capability::GenerationRead))
    );
    assert_eq!(
        run(&db, &native, &command),
        Decision::Blocked(Blocked::Inactive)
    );
    assert_eq!((ecluse.writes.get(), native.writes.get()), (0, 0));
}

#[test]
fn provider_generation_and_noncanonical_wire_are_refused() {
    let db = testdb();
    let mut command = cmd();
    let native = Adapter::new(Owner::Native);
    clean(&db, &command, &native, false);
    command.store_generation = StoreGeneration::parse("wiped-store").unwrap();
    assert_eq!(
        run(&db, &native, &command),
        Decision::Blocked(Blocked::Inactive)
    );
    assert_eq!(native.writes.get(), 0);
    for bad in [
        OFFER.replace("\"repo_id\":101", "\"repo_id\":0"),
        OFFER.replace("refs/heads/main", "refs/heads/../main"),
        OFFER.replace("\"version\":1", "\"version\":2"),
    ] {
        assert!(serde_json::from_str::<Command>(&bad).is_err());
    }
    assert_ne!(
        BranchRef::from_branch("main").unwrap(),
        BranchRef::from_branch("Main").unwrap()
    );
    assert!(NonZeroU32::new(0).is_none());
    assert_eq!(
        ProtectionRevision::parse("rules-1").unwrap(),
        command.grant.protection_revision
    );
    assert_eq!(
        ProviderInstance::parse("ecluse-office").unwrap(),
        command.grant.instance
    );
}
