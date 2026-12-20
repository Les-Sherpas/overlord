#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

//! Placement over the nodes as overlordd reads them: a registry with enrolled, pending and revoked nodes, and the live
//! uplinks of some of them ([`node_states`]), through [`place_ticket_session`] and the workspace's policy.

use overlord_core::placement::{NodeState, PlacementInputs, Target};
use overlord_db::{Db, testdb};
use overlord_node_proto::{HelloBody, HostFacts, LoadBody, MAJOR, NodeCaps, NodeId};

use super::{node_states, place_ticket_session};
use crate::config::stored::PLACEMENT_MIN_DISK_SETTING;
use crate::node::enroll::{issue, redeem};
use crate::node::identity::{generate_key, public_key};
use crate::node::link::LiveNode;
use crate::node::registry::revoke;
use crate::store::stored::store_value;
use crate::store::workspaces::{WorkspaceFields, init_workspace};

const KEY: &str = "/perso/garden";
const GIB: u64 = 1 << 30;

fn enroll(db: &Db, name: &str, at: f64) -> NodeId {
    let code = issue(db, name, at).unwrap();
    redeem(
        db,
        &code.code,
        &public_key(&generate_key().unwrap()).unwrap(),
        "hub-garden",
        at + 1.0,
    )
    .unwrap()
}

fn hello(tools: &[&str], disk_gib: u64) -> HelloBody {
    HelloBody {
        version: None,
        majors: vec![MAJOR],
        caps: NodeCaps {
            self_upgrade: 0,
            nodes: 1,
            session_layer: 1,
            ask_approval: 1,
            exec: 1,
            session_move: 2,
            transcript_tail: 0,
            mesh_bridge: 0,
            exec_mode: 0,
        },
        host: HostFacts {
            os: "macos".to_owned(),
            arch: "aarch64".to_owned(),
            cpus: 8,
            memory_total_bytes: 32 * GIB,
            disk_free_bytes: disk_gib * GIB,
            tools: tools.iter().map(|t| (*t).to_owned()).collect(),
        },
    }
}

fn load(queue_len: u32, memory_gib: u64, disk_gib: u64) -> LoadBody {
    LoadBody {
        upgrade: None,
        sessions: Vec::new(),
        load_average: 0.5,
        memory_free_bytes: memory_gib * GIB,
        disk_free_bytes: disk_gib * GIB,
        queue_len,
        capabilities: Vec::new(),
        grants: Vec::new(),
        windows: Vec::new(),
        peers: Vec::new(),
        exec_mode: None,
    }
}

/// The registry: `laptop` and `mini` linked and online, `tablet` linked but offline (no recent `load`), `attic`
/// enrolled and never linked, `spare` pending, `old` revoked. The live uplinks, `old`'s among them as a link a revoke
/// has not cut yet.
fn registry() -> (Db, Vec<LiveNode>) {
    let db = testdb();
    init_workspace(&db, KEY, "Lead", 1.0, &WorkspaceFields::default()).unwrap();
    let laptop = enroll(&db, "laptop", 100.0);
    let mini = enroll(&db, "mini", 110.0);
    let tablet = enroll(&db, "tablet", 120.0);
    enroll(&db, "attic", 130.0);
    issue(&db, "spare", 140.0).unwrap();
    let old = enroll(&db, "old", 150.0);
    revoke(&db, "old", 160.0).unwrap();
    let live =
        |id: NodeId, name: &str, online: bool, hello: HelloBody, load: Option<LoadBody>| LiveNode {
            id,
            name: name.to_owned(),
            online,
            hello: Some(hello),
            load_ts: load.as_ref().map(|_| 1_000.0),
            on_central_release: true,
            load,
        };
    let links = vec![
        live(
            laptop,
            "laptop",
            true,
            hello(&["brew"], 40),
            Some(load(0, 8, 50)),
        ),
        live(
            mini,
            "mini",
            true,
            hello(&["brew", "xcodebuild"], 90),
            Some(load(2, 16, 100)),
        ),
        live(tablet, "tablet", false, hello(&["brew", "gui"], 7), None),
        live(
            old,
            "old",
            true,
            hello(&["brew"], 500),
            Some(load(0, 64, 500)),
        ),
    ];
    (db, links)
}

#[test]
fn node_states_are_the_enrolled_nodes_with_what_their_uplinks_said() {
    let (db, live) = registry();
    let states = node_states(&db, &live).unwrap();
    let names: Vec<&str> = states.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(
        names,
        ["laptop", "mini", "tablet", "attic"],
        "pending and revoked nodes are left out"
    );
    let by = |name: &str| states.iter().find(|n| n.name == name).unwrap().clone();
    let laptop = by("laptop");
    assert!(laptop.online);
    assert_eq!(laptop.tools, ["brew"]);
    assert_eq!(laptop.queue_len, 0);
    assert_eq!(laptop.memory_free_bytes, 8 * GIB);
    assert_eq!(
        laptop.disk_free_bytes,
        50 * GIB,
        "the last load's disk, not the hello's"
    );
    let tablet = by("tablet");
    assert!(!tablet.online);
    assert_eq!(
        tablet.disk_free_bytes,
        7 * GIB,
        "before any load, the hello's disk"
    );
    assert_eq!(tablet.tools, ["brew", "gui"]);
    assert_eq!(
        by("attic"),
        NodeState {
            id: by("attic").id,
            name: "attic".to_owned(),
            online: false,
            tools: Vec::new(),
            queue_len: 0,
            memory_free_bytes: 0,
            disk_free_bytes: 0,
        },
        "never linked: offline, nothing reported"
    );
}

fn asks(
    target: Option<&str>,
    estimate_minutes: Option<u32>,
    durable: bool,
    needs: &[&str],
) -> PlacementInputs {
    PlacementInputs {
        target: target.map(Target::named),
        estimate_minutes,
        durable,
        needs: needs.iter().map(|t| (*t).to_owned()).collect(),
    }
}

/// Where an ask lands: `Ok(None)` the central, `Ok(Some(node))` that node, `Err(message)` a refusal's message.
type Lands = Result<Option<String>, String>;

fn lands(db: &Db, live: &[LiveNode], ask: &PlacementInputs) -> Lands {
    let nodes = node_states(db, live).unwrap();
    place_ticket_session(db, KEY, &ask.request(None), &nodes, &[]).map_err(|e| {
        assert!(e.is_refusal(), "{e:?} is not a refusal");
        e.message().to_owned()
    })
}

#[test]
fn placement_over_the_registry_follows_the_rules_in_order() {
    let (db, live) = registry();
    let central = Ok(None);
    let on = |name: &str| Ok(Some(name.to_owned()));
    let refused = |name: &str| {
        Err(format!(
            "node {name} is offline or not enrolled: the work was asked to run there and is never moved elsewhere"
        ))
    };
    let table: Vec<(&str, PlacementInputs, Lands)> = vec![
        (
            "nothing asked",
            asks(None, None, false, &[]),
            central.clone(),
        ),
        (
            "rule 1: an online node",
            asks(Some("laptop"), None, false, &[]),
            on("laptop"),
        ),
        (
            "rule 1 beats rule 3",
            asks(Some("laptop"), Some(600), true, &[]),
            on("laptop"),
        ),
        (
            "rule 1: the central, whatever is needed",
            asks(Some("central"), None, false, &["xcodebuild"]),
            central.clone(),
        ),
        (
            "rule 1: linked but offline",
            asks(Some("tablet"), None, false, &[]),
            refused("tablet"),
        ),
        (
            "rule 1: never linked",
            asks(Some("attic"), None, false, &[]),
            refused("attic"),
        ),
        (
            "rule 1: pending",
            asks(Some("spare"), None, false, &[]),
            refused("spare"),
        ),
        (
            "rule 1: revoked, link not cut yet",
            asks(Some("old"), None, false, &[]),
            refused("old"),
        ),
        (
            "rule 1: unknown",
            asks(Some("nowhere"), None, false, &[]),
            refused("nowhere"),
        ),
        (
            "rule 3: durable",
            asks(None, None, true, &["brew"]),
            central.clone(),
        ),
        (
            "rule 3: over the hour",
            asks(None, Some(61), false, &["brew"]),
            central.clone(),
        ),
        (
            "rule 3: at the hour, not over",
            asks(None, Some(60), false, &["brew"]),
            on("laptop"),
        ),
        (
            "rules 4-5: least queued capable",
            asks(None, None, false, &["brew"]),
            on("laptop"),
        ),
        (
            "rule 4: the only capable",
            asks(None, None, false, &["xcodebuild"]),
            on("mini"),
        ),
        (
            "rule 4: every tool on one node",
            asks(None, None, false, &["brew", "xcodebuild"]),
            on("mini"),
        ),
        (
            "rule 4: only on an offline node",
            asks(None, None, false, &["gui"]),
            central.clone(),
        ),
        (
            "rule 4: on no node",
            asks(None, None, false, &["docker"]),
            central,
        ),
    ];
    for (why, ask, want) in table {
        assert_eq!(lands(&db, &live, &ask), want, "{why}: {ask:?}");
    }
}

#[test]
fn a_node_under_the_workspace_s_disk_floor_takes_no_work_by_capability_but_its_name_still_places() {
    let (db, live) = registry();
    store_value(&db, KEY, PLACEMENT_MIN_DISK_SETTING, "60", 1.0).unwrap();
    assert_eq!(
        lands(&db, &live, &asks(None, None, false, &["brew"])),
        Ok(Some("mini".to_owned())),
        "laptop's 50 GiB is under the 60 GiB floor"
    );
    assert_eq!(
        lands(&db, &live, &asks(Some("laptop"), None, false, &[])),
        Ok(Some("laptop".to_owned()))
    );
}

#[test]
fn a_vault_only_node_is_never_a_placement_candidate() {
    let (db, mut live) = registry();
    let laptop = live.iter_mut().find(|n| n.name == "laptop").unwrap();
    laptop.hello.as_mut().unwrap().caps.session_layer = 0;
    let states = node_states(&db, &live).unwrap();
    let by = |name: &str| states.iter().find(|n| n.name == name).unwrap().clone();
    assert!(!by("laptop").online, "a node running no session takes none");
    assert!(by("mini").online, "a node with a session layer still does");
}
