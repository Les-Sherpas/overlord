//! The migration guard of docs/design/distributed-overlord (plan T13): with no node enrolled, placement keeps every
//! request on the central, and a ticket session starts on the session host exactly as it did before placement.

use super::*;
use crate::config::stored::{PLACEMENT_LONG_TASK_SETTING, PLACEMENT_MIN_DISK_SETTING};
use crate::store::stored::store_value;
use crate::swarm::placement::{place_ticket_session, placement_policy};
use overlord_core::placement::{
    Placement, PlacementPolicy, Refusal, ReplicaState, SpawnRequest, Target, place,
};
use overlord_node_proto::NodeId;

/// Every request a ticket can make without naming a node: targets, replicas, estimates around the threshold, the
/// durable flag and needed tools.
fn requests_naming_no_node() -> Vec<SpawnRequest> {
    let mut all = Vec::new();
    for target in [None, Some(Target::Central)] {
        for replica in [None, Some("Les-Sherpas/overlord".to_owned())] {
            for estimate in [None, Some(5), Some(60), Some(61), Some(600)] {
                for durable in [false, true] {
                    for needs in [
                        vec![],
                        vec!["brew".to_owned()],
                        vec!["gui".to_owned(), "docker".to_owned()],
                    ] {
                        all.push(SpawnRequest {
                            target: target.clone(),
                            replica: replica.clone(),
                            estimate: estimate.map(|m| Duration::from_secs(m * 60)),
                            durable,
                            needs,
                        });
                    }
                }
            }
        }
    }
    all
}

#[test]
fn with_no_node_enrolled_place_returns_central_for_every_request() {
    // A replica row left behind by a revoked node does not bring it back.
    let stale = [ReplicaState {
        replica: "Les-Sherpas/overlord".to_owned(),
        node: NodeId("node-revoked".to_owned()),
        current: true,
    }];
    let policies = [
        PlacementPolicy::default(),
        PlacementPolicy::from_settings(1, 0),
        PlacementPolicy::from_settings(100_000, 1_000),
    ];
    let requests = requests_naming_no_node();
    assert_eq!(requests.len(), 120);
    for policy in &policies {
        for request in &requests {
            for replicas in [&[][..], &stale[..]] {
                assert_eq!(
                    place(request, &[], replicas, policy),
                    Ok(Placement::Central),
                    "{request:?} under {policy:?} with replicas {replicas:?}"
                );
            }
        }
    }
}

#[test]
fn with_no_node_enrolled_a_named_node_is_refused_never_run_on_the_central() {
    let request = SpawnRequest {
        target: Some(Target::Node("laptop".to_owned())),
        ..SpawnRequest::default()
    };
    assert_eq!(
        place(&request, &[], &[], &PlacementPolicy::default()),
        Err(Refusal::NodeUnavailable("laptop".to_owned()))
    );
    let fx = Fx::new();
    let refused = place_ticket_session(&fx.db(), KEY, &request, &[], &[]).unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("node laptop is offline or not enrolled"),
        "{refused}"
    );
}

#[test]
fn a_workspace_storing_no_placement_reads_the_defaults_and_a_stored_one_reads_back() {
    let fx = Fx::new();
    assert_eq!(
        placement_policy(&fx.db(), KEY).unwrap(),
        PlacementPolicy::default()
    );
    store_value(&fx.db(), KEY, PLACEMENT_LONG_TASK_SETTING, "180", T).unwrap();
    store_value(&fx.db(), KEY, PLACEMENT_MIN_DISK_SETTING, "20", T).unwrap();
    assert_eq!(
        placement_policy(&fx.db(), KEY).unwrap(),
        PlacementPolicy::from_settings(180, 20)
    );
}

#[tokio::test]
async fn with_no_node_enrolled_a_ticket_session_starts_on_the_session_host_as_before() {
    let fx = Fx::new();
    let first = spawn_session(&fx.swarm, KEY, None).await.unwrap();
    // A stored policy changes nothing while no node is enrolled.
    store_value(&fx.db(), KEY, PLACEMENT_LONG_TASK_SETTING, "1", T).unwrap();
    store_value(&fx.db(), KEY, PLACEMENT_MIN_DISK_SETTING, "0", T).unwrap();
    let second = spawn_session(&fx.swarm, KEY, None).await.unwrap();
    let specs = fx.specs();
    assert_eq!(specs.len(), 2, "{specs:?}");
    for (spawned, spec) in [(&first, &specs[0]), (&second, &specs[1])] {
        assert_eq!(spec["model"], json!(MODEL));
        assert!(
            fx.label(&spawned.pane).is_some(),
            "{spawned:?} has no home on the host"
        );
        let row = crate::store::sessions::read_session(&fx.db(), KEY, &spawned.name)
            .unwrap()
            .unwrap();
        assert_eq!(row.pane.as_deref(), Some(spawned.pane.as_str()));
    }
}
