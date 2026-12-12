//! `placement::place`: one row per rule of docs/design/distributed-overlord/README.md section 5, in its order.
// The row builders return the types the table holds.
#![allow(clippy::unnecessary_wraps)]

use std::time::Duration;

use overlord_node_proto::NodeId;

use crate::placement::{
    NodeState, Placement, PlacementPolicy, Refusal, ReplicaState, SpawnRequest, Target, place,
};

const GIB: u64 = 1 << 30;

fn node(name: &str, tools: &[&str], queue_len: u32, memory_free_gib: u64) -> NodeState {
    NodeState {
        id: id(name),
        name: name.to_owned(),
        online: true,
        tools: tools.iter().map(|t| (*t).to_owned()).collect(),
        queue_len,
        memory_free_bytes: memory_free_gib * GIB,
        disk_free_bytes: 100 * GIB,
    }
}

fn id(name: &str) -> NodeId {
    NodeId(format!("node-{name}"))
}

fn offline(mut n: NodeState) -> NodeState {
    n.online = false;
    n
}

fn disk_gib(mut n: NodeState, gib: u64) -> NodeState {
    n.disk_free_bytes = gib * GIB;
    n
}

fn replica(repo: &str, holder: &str, current: bool) -> ReplicaState {
    ReplicaState {
        replica: repo.to_owned(),
        node: id(holder),
        current,
    }
}

fn to(name: &str) -> SpawnRequest {
    SpawnRequest {
        target: Some(Target::Node(name.to_owned())),
        ..SpawnRequest::default()
    }
}

fn on_repo(repo: &str) -> SpawnRequest {
    SpawnRequest {
        replica: Some(repo.to_owned()),
        ..SpawnRequest::default()
    }
}

fn needing(tools: &[&str]) -> SpawnRequest {
    SpawnRequest {
        needs: tools.iter().map(|t| (*t).to_owned()).collect(),
        ..SpawnRequest::default()
    }
}

fn minutes(m: u64) -> Option<Duration> {
    Some(Duration::from_secs(m * 60))
}

fn at(name: &str) -> Result<Placement, Refusal> {
    Ok(Placement::Node(id(name)))
}

const CENTRAL: Result<Placement, Refusal> = Ok(Placement::Central);

fn refused(name: &str) -> Result<Placement, Refusal> {
    Err(Refusal::NodeUnavailable(name.to_owned()))
}

struct Row {
    rule: &'static str,
    request: SpawnRequest,
    nodes: Vec<NodeState>,
    replicas: Vec<ReplicaState>,
    want: Result<Placement, Refusal>,
}

#[test]
fn place_applies_each_rule_of_section_5_in_order_first_match_wins() {
    let laptop = || node("laptop", &["brew", "gui"], 0, 8);
    let buildbox = || node("buildbox", &["docker", "brew"], 2, 32);
    let fleet = || vec![laptop(), buildbox()];
    let repo = "Les-Sherpas/overlord";
    let rows = vec![
        // 1. Explicit target.
        Row {
            rule: "1: an online explicit target runs there",
            request: to("laptop"),
            nodes: fleet(),
            replicas: vec![],
            want: at("laptop"),
        },
        Row {
            rule: "1 before 3: a durable task explicitly on the laptop stays there (N5)",
            request: SpawnRequest {
                durable: true,
                estimate: minutes(600),
                ..to("laptop")
            },
            nodes: fleet(),
            replicas: vec![],
            want: at("laptop"),
        },
        Row {
            rule: "1 before 2: the explicit target beats the replica's holder",
            request: SpawnRequest {
                replica: Some(repo.to_owned()),
                ..to("buildbox")
            },
            nodes: fleet(),
            replicas: vec![replica(repo, "laptop", true)],
            want: at("buildbox"),
        },
        Row {
            rule: "1: an offline explicit target is refused, never moved to the capable node",
            request: SpawnRequest {
                needs: vec!["brew".to_owned()],
                ..to("laptop")
            },
            nodes: vec![offline(laptop()), buildbox()],
            replicas: vec![],
            want: refused("laptop"),
        },
        Row {
            rule: "1: an explicit target no node is called is refused",
            request: to("phone"),
            nodes: fleet(),
            replicas: vec![],
            want: refused("phone"),
        },
        Row {
            rule: "1: an explicit target low on disk still runs there: the user chose it",
            request: to("laptop"),
            nodes: vec![disk_gib(laptop(), 1)],
            replicas: vec![],
            want: at("laptop"),
        },
        Row {
            rule: "1: the central named explicitly runs there, even for a tool only a node has",
            request: SpawnRequest {
                target: Some(Target::Central),
                needs: vec!["brew".to_owned()],
                ..SpawnRequest::default()
            },
            nodes: fleet(),
            replicas: vec![],
            want: CENTRAL,
        },
        // 2. Replica locality, which yields to 3.
        Row {
            rule: "2: a replica current on exactly one node runs there",
            request: on_repo(repo),
            nodes: fleet(),
            replicas: vec![
                replica(repo, "laptop", true),
                replica(repo, "buildbox", false),
            ],
            want: at("laptop"),
        },
        Row {
            rule: "2: a replica current on two nodes is no reason to leave the central",
            request: on_repo(repo),
            nodes: fleet(),
            replicas: vec![
                replica(repo, "laptop", true),
                replica(repo, "buildbox", true),
            ],
            want: CENTRAL,
        },
        Row {
            rule: "2: a replica that is not current stays on the central",
            request: on_repo(repo),
            nodes: fleet(),
            replicas: vec![replica(repo, "laptop", false)],
            want: CENTRAL,
        },
        Row {
            rule: "2: another repository's replica does not count",
            request: on_repo(repo),
            nodes: fleet(),
            replicas: vec![replica("Les-Sherpas/mimic", "laptop", true)],
            want: CENTRAL,
        },
        Row {
            rule: "2: an offline holder is skipped",
            request: on_repo(repo),
            nodes: vec![offline(laptop()), buildbox()],
            replicas: vec![replica(repo, "laptop", true)],
            want: CENTRAL,
        },
        Row {
            rule: "2: a holder under the disk floor is skipped",
            request: on_repo(repo),
            nodes: vec![disk_gib(laptop(), 4), buildbox()],
            replicas: vec![replica(repo, "laptop", true)],
            want: CENTRAL,
        },
        Row {
            rule: "2 then 4: a holder without the needed tool falls through to a capable node",
            request: SpawnRequest {
                needs: vec!["docker".to_owned()],
                ..on_repo(repo)
            },
            nodes: fleet(),
            replicas: vec![replica(repo, "laptop", true)],
            want: at("buildbox"),
        },
        // 3. Long-running.
        Row {
            rule: "3 before 2: a task over an hour goes to the central, not to the replica's holder",
            request: SpawnRequest {
                estimate: minutes(61),
                ..on_repo(repo)
            },
            nodes: fleet(),
            replicas: vec![replica(repo, "laptop", true)],
            want: CENTRAL,
        },
        Row {
            rule: "3: exactly an hour is not over it, so locality still applies",
            request: SpawnRequest {
                estimate: minutes(60),
                ..on_repo(repo)
            },
            nodes: fleet(),
            replicas: vec![replica(repo, "laptop", true)],
            want: at("laptop"),
        },
        Row {
            rule: "3: a durable task goes to the central whatever its estimate",
            request: SpawnRequest {
                durable: true,
                estimate: minutes(5),
                ..on_repo(repo)
            },
            nodes: fleet(),
            replicas: vec![replica(repo, "laptop", true)],
            want: CENTRAL,
        },
        Row {
            rule: "3 before 4: a long task needing a node's tool still goes to the central",
            request: SpawnRequest {
                estimate: minutes(120),
                ..needing(&["gui"])
            },
            nodes: fleet(),
            replicas: vec![],
            want: CENTRAL,
        },
        // 4. Capabilities.
        Row {
            rule: "4: a missing capability picks the node that reports it",
            request: needing(&["gui"]),
            nodes: fleet(),
            replicas: vec![],
            want: at("laptop"),
        },
        Row {
            rule: "4: every needed tool must be reported by the same node",
            request: needing(&["gui", "docker"]),
            nodes: fleet(),
            replicas: vec![],
            want: CENTRAL,
        },
        Row {
            rule: "4: the only capable node offline leaves the task on the central",
            request: needing(&["gui"]),
            nodes: vec![offline(laptop()), buildbox()],
            replicas: vec![],
            want: CENTRAL,
        },
        Row {
            rule: "4: a request needing nothing stays on the central however idle the nodes are",
            request: SpawnRequest::default(),
            nodes: vec![node("idle", &["brew"], 0, 64)],
            replicas: vec![],
            want: CENTRAL,
        },
        // 5. Load.
        Row {
            rule: "5: among capable nodes the lowest queue wins",
            request: needing(&["brew"]),
            nodes: fleet(),
            replicas: vec![],
            want: at("laptop"),
        },
        Row {
            rule: "5: on an equal queue the most free memory wins",
            request: needing(&["brew"]),
            nodes: vec![
                node("laptop", &["brew"], 1, 8),
                node("buildbox", &["brew"], 1, 32),
            ],
            replicas: vec![],
            want: at("buildbox"),
        },
        Row {
            rule: "5: ties go to the central",
            request: needing(&["brew"]),
            nodes: vec![
                node("laptop", &["brew"], 1, 8),
                node("buildbox", &["brew"], 1, 8),
            ],
            replicas: vec![],
            want: CENTRAL,
        },
        Row {
            rule: "5: a tie for second place does not stop the best node",
            request: needing(&["brew"]),
            nodes: vec![
                node("a", &["brew"], 3, 8),
                node("b", &["brew"], 3, 8),
                node("c", &["brew"], 0, 8),
            ],
            replicas: vec![],
            want: at("c"),
        },
        Row {
            rule: "5: a capable node under the disk floor is not eligible",
            request: needing(&["brew"]),
            nodes: vec![disk_gib(laptop(), 4), buildbox()],
            replicas: vec![],
            want: at("buildbox"),
        },
    ];
    let policy = PlacementPolicy::default();
    for row in rows {
        assert_eq!(
            place(&row.request, &row.nodes, &row.replicas, &policy),
            row.want,
            "rule {}",
            row.rule
        );
    }
}

#[test]
fn the_default_policy_is_over_one_hour_and_five_gib_free() {
    assert_eq!(
        PlacementPolicy::default(),
        PlacementPolicy {
            long_task: Duration::from_secs(3600),
            min_disk_free_bytes: 5 * GIB,
        }
    );
}

#[test]
fn a_stored_long_task_threshold_moves_rule_3() {
    let policy = PlacementPolicy::from_settings(240, 5);
    let three_hours = SpawnRequest {
        estimate: minutes(180),
        ..needing(&["brew"])
    };
    let nodes = [node("laptop", &["brew"], 0, 8)];
    assert_eq!(place(&three_hours, &nodes, &[], &policy), at("laptop"));
    assert_eq!(
        place(&three_hours, &nodes, &[], &PlacementPolicy::default()),
        CENTRAL
    );
}

#[test]
fn the_refusal_names_the_node_and_says_it_is_never_moved() {
    let text = Refusal::NodeUnavailable("laptop".to_owned()).to_string();
    assert!(
        text.contains("node laptop is offline or not enrolled"),
        "{text}"
    );
    assert!(text.contains("never moved"), "{text}");
}
