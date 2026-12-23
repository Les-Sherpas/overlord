//! The migration guard of docs/design/distributed-overlord (plan T13): with no node enrolled, or only nodes that take
//! no work (pending, revoked, offline), placement keeps every request on the central, and a ticket session is
//! spawned, sent, restarted and stopped on the session host exactly as it was before nodes existed.

use super::*;
use crate::config::stored::{PLACEMENT_LONG_TASK_SETTING, PLACEMENT_MIN_DISK_SETTING};
use crate::node::enroll::{issue, redeem};
use crate::node::identity::{generate_key, public_key};
use crate::node::link::{Links, LiveNode};
use crate::node::registry::revoke;
use crate::rpc::remote::Routed;
use crate::store::stored::store_value;
use crate::swarm::placement::{node_states, place_ticket_session, placement_policy};
use crate::swarm::set_model::{CatalogSource, SetModelOptions, restart_session, set_model};
use crate::swarm::stop::stop;
use overlord_core::placement::{
    PlacementInputs, PlacementPolicy, Refusal, ReplicaState, SpawnRequest, Target, place,
};
use overlord_node_proto::{HelloBody, HostFacts, LoadBody, NodeCaps, NodeId};

const EVERY_TOOL: [&str; 3] = ["brew", "gui", "docker"];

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

/// Enroll `name` in the registry, as `node join` does: its id.
fn enroll(db: &Db, name: &str) -> NodeId {
    let code = issue(db, name, 100.0).unwrap();
    redeem(
        db,
        &code.code,
        &public_key(&generate_key().unwrap()).unwrap(),
        &format!("hub-{name}"),
        101.0,
    )
    .unwrap()
}

/// An uplink reporting every tool, plenty of memory and disk and an empty queue: the node placement would pick for any
/// need, were it enrolled and online.
fn uplink(id: &NodeId, name: &str, online: bool) -> LiveNode {
    LiveNode {
        on_central_release: true,
        id: id.clone(),
        name: name.to_owned(),
        online,
        hello: Some(HelloBody {
            version: None,
            majors: vec![1],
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
                memory_total_bytes: 64 << 30,
                disk_free_bytes: 1 << 40,
                tools: EVERY_TOOL.map(str::to_owned).to_vec(),
            },
        }),
        load: Some(LoadBody {
            upgrade: None,
            sessions: Vec::new(),
            load_average: 0.1,
            memory_free_bytes: 32 << 30,
            disk_free_bytes: 1 << 40,
            queue_len: 0,
            capabilities: Vec::new(),
            grants: Vec::new(),
            windows: Vec::new(),
            peers: Vec::new(),
            exec_mode: None,
        }),
        load_ts: Some(T),
    }
}

/// Nodes that take no work, in `fx`'s registry and on its host's uplinks: `tablet` pending (its code never redeemed),
/// `old-laptop` revoked yet still linked and online, `studio` enrolled and linked but offline (its loads stopped),
/// `spare` enrolled and never linked.
fn dead_nodes(fx: &Fx) {
    let db = fx.db();
    issue(&db, "tablet", 100.0).unwrap();
    let old = enroll(&db, "old-laptop");
    revoke(&db, "old-laptop", 102.0).unwrap();
    let studio = enroll(&db, "studio");
    enroll(&db, "spare");
    *fx.sessions.linked.lock().unwrap() = vec![
        uplink(&old, "old-laptop", true),
        uplink(&studio, "studio", false),
    ];
}

#[test]
fn with_only_pending_revoked_or_offline_nodes_every_request_naming_no_node_runs_on_the_central() {
    let fx = Fx::new();
    dead_nodes(&fx);
    let live = fx.swarm.host.nodes();
    let db = fx.db();
    let mut nodes = node_states(&db, &live).unwrap();
    nodes.sort_by(|a, b| a.name.cmp(&b.name));
    assert_eq!(
        nodes
            .iter()
            .map(|n| (n.name.as_str(), n.online))
            .collect::<Vec<_>>(),
        [("spare", false), ("studio", false)],
        "the pending and the revoked node are not placement's to read"
    );
    assert_eq!(nodes[1].tools, EVERY_TOOL, "studio reports every tool");
    // A current replica on the offline node, and one left behind by the revoked node, do not bring them back.
    let replicas: Vec<ReplicaState> = live
        .iter()
        .map(|node| ReplicaState {
            replica: "Les-Sherpas/overlord".to_owned(),
            node: node.id.clone(),
            current: true,
        })
        .collect();
    for (long_task, min_disk) in [(None, None), (Some("1"), Some("0"))] {
        if let (Some(long_task), Some(min_disk)) = (long_task, min_disk) {
            store_value(&db, KEY, PLACEMENT_LONG_TASK_SETTING, long_task, T).unwrap();
            store_value(&db, KEY, PLACEMENT_MIN_DISK_SETTING, min_disk, T).unwrap();
        }
        for request in requests_naming_no_node() {
            for replicas in [&[][..], &replicas[..], &replicas[..1]] {
                assert_eq!(
                    place_ticket_session(&db, KEY, &request, &nodes, replicas).unwrap(),
                    None,
                    "{request:?} with replicas {replicas:?}, stored policy {long_task:?}/{min_disk:?}"
                );
            }
        }
    }
    for name in ["tablet", "old-laptop", "studio", "spare"] {
        let request = SpawnRequest {
            target: Some(Target::named(name)),
            ..SpawnRequest::default()
        };
        let refused = place_ticket_session(&db, KEY, &request, &nodes, &[]).unwrap_err();
        assert!(
            refused
                .message()
                .contains(&format!("node {name} is offline or not enrolled")),
            "{refused}"
        );
    }
}

/// What tickets can ask of placement without naming a node, each of which a live node reporting every tool would take
/// or, for the long and durable ones, leave on the central.
fn asks_naming_no_node() -> Vec<PlacementInputs> {
    let needs = |tools: &[&str]| tools.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>();
    vec![
        PlacementInputs::default(),
        PlacementInputs {
            needs: needs(&["brew"]),
            ..PlacementInputs::default()
        },
        PlacementInputs {
            estimate_minutes: Some(5),
            needs: needs(&["gui", "docker"]),
            ..PlacementInputs::default()
        },
        PlacementInputs {
            estimate_minutes: Some(600),
            needs: needs(&["brew"]),
            ..PlacementInputs::default()
        },
        PlacementInputs {
            durable: true,
            needs: needs(&["brew"]),
            ..PlacementInputs::default()
        },
        PlacementInputs {
            target: Some(Target::Central),
            needs: needs(&EVERY_TOOL),
            ..PlacementInputs::default()
        },
    ]
}

/// What the session host saw of one run of the lifecycle on `fx`, its paths under the fixture's root as `<root>`.
#[derive(Debug, PartialEq)]
struct HostRun {
    calls: Vec<String>,
    specs: String,
    /// Each session's row: name, pane, node.
    rows: Vec<(String, Option<String>, Option<String>)>,
    restored: String,
    stopped: String,
}

/// Dispatch one ticket per entry of `asks` (each spawns its session), send each session a message, let its agent die
/// and bring it back (a restart on its recorded session), then stop the workspace.
async fn lifecycle(fx: &Fx, asks: &[PlacementInputs]) -> HostRun {
    let exec = overlord_core::exec::FakeExec::new();
    let mut names = Vec::new();
    for (n, placement) in asks.iter().enumerate() {
        let slug = format!("guard-{n}");
        let to = Dispatch {
            placement,
            ..documentalist_dispatch(&slug, None)
        };
        let out = dispatch(&fx.swarm, &exec, KEY, &to).await.unwrap();
        assert_eq!(out["started"], json!(true), "{out}");
        names.push(out["session"].as_str().unwrap().to_owned());
    }
    let mut restored = Vec::new();
    for name in &names {
        let pane = crate::store::sessions::read_session(&fx.db(), KEY, name)
            .unwrap()
            .unwrap()
            .pane
            .unwrap();
        assert!(
            fx.sessions.inner.node(&pane).is_none(),
            "{name} runs on a node"
        );
        fx.swarm
            .host
            .prompt(&pane, "guard: still there?")
            .await
            .unwrap();
        fx.swarm.host.stop(&pane).await.unwrap();
        restored.push(
            restart_session(&fx.swarm, KEY, name, None, &SetModelOptions::default())
                .await
                .unwrap(),
        );
    }
    let rows = fx
        .db()
        .conn()
        .prepare("SELECT name, pane, node FROM sessions WHERE workspace=?1 ORDER BY name")
        .unwrap()
        .query_map([KEY], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let stopped = stop(&fx.swarm, KEY, true).await.unwrap();
    let root = fx.world.root().canonicalize().unwrap();
    let roots = [
        root.display().to_string(),
        fx.world.root().display().to_string(),
    ];
    let rooted = |text: String| {
        roots
            .iter()
            .fold(text, |text, root| text.replace(root.as_str(), "<root>"))
    };
    // Its own statement: the guard on `fx.rpc` must drop before `fx.specs()` locks it again.
    let calls = fx
        .rpc
        .lock()
        .unwrap()
        .calls
        .iter()
        .map(|call| rooted(call.clone()))
        .collect();
    HostRun {
        calls,
        specs: rooted(serde_json::to_string(&fx.specs()).unwrap()),
        rows,
        restored: rooted(serde_json::to_string(&restored).unwrap()),
        stopped: rooted(stopped.to_string()),
    }
}

#[tokio::test]
async fn named_switch_and_restart_use_one_listing_each_and_keep_its_resolved_model() {
    use crate::store::overrides::{ModelOverride, override_of, put_override};
    use crate::swarm::models::Catalog;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Debug, Default)]
    struct Listing(AtomicUsize);

    impl CatalogSource for Listing {
        fn catalog(&self) -> BoxFuture<'_, Catalog> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Box::pin(async {
                Ok(Catalog::from([(
                    "openai-codex/gpt-6.2-sol".to_owned(),
                    vec!["high".to_owned()],
                )]))
            })
        }
    }

    let fx = Fx::new();
    std::fs::write(
        fx.world.state_dir().join(MODEL_CATALOG),
        json!({"efforts": {(MODEL): [], "openai-codex/gpt-6.2-sol": ["high"]}}).to_string(),
    )
    .unwrap();
    let exec = overlord_core::exec::FakeExec::new();
    let launched = dispatch(
        &fx.swarm,
        &exec,
        KEY,
        &documentalist_dispatch("omp-listing", None),
    )
    .await
    .unwrap();
    let name = launched["session"].as_str().unwrap();
    let pane = crate::store::sessions::read_session(&fx.db(), KEY, name)
        .unwrap()
        .unwrap()
        .pane
        .unwrap();
    let listing = Arc::new(Listing::default());
    let options = SetModelOptions {
        catalog: Some(listing.clone()),
        ..SetModelOptions::default()
    };
    let selector = "openai-codex/gpt-6.2-sol:high";

    set_model(&fx.swarm, KEY, name, selector, &options)
        .await
        .unwrap();
    assert_eq!(listing.0.load(Ordering::Relaxed), 1);
    assert!(
        fx.rpc
            .lock()
            .unwrap()
            .calls
            .contains(&format!("setModel {pane} openai-codex/gpt-6.2-sol high"))
    );

    let previous = ModelOverride {
        session: name.to_owned(),
        slug: None,
        configured: Some(MODEL.to_owned()),
        back: MODEL.to_owned(),
        back_effort: None,
        back_exact: true,
        model: "openai-codex/gpt-6.2-sol".to_owned(),
        reason: "provider fallback".to_owned(),
        since: T,
    };
    put_override(&fx.db(), KEY, &previous).unwrap();
    fx.swarm.host.stop(&pane).await.unwrap();
    restart_session(&fx.swarm, KEY, name, None, &options)
        .await
        .unwrap();
    assert_eq!(listing.0.load(Ordering::Relaxed), 1);
    assert_eq!(override_of(&fx.db(), KEY, name).unwrap(), Some(previous));

    fx.swarm.host.stop(&pane).await.unwrap();
    restart_session(&fx.swarm, KEY, name, Some(selector), &options)
        .await
        .unwrap();
    assert_eq!(listing.0.load(Ordering::Relaxed), 2);
    assert!(override_of(&fx.db(), KEY, name).unwrap().is_none());
    let recorded = crate::store::sessions::read_session(&fx.db(), KEY, name)
        .unwrap()
        .unwrap();
    assert_eq!(recorded.model.as_deref(), Some("openai-codex/gpt-6.2-sol"));
    assert_eq!(recorded.model_effort.as_deref(), Some("high"));
}

#[tokio::test]
async fn restart_keeps_an_unqualified_legacy_selector_with_no_separate_effort() {
    let fx = Fx::new();
    let selector = "legacy-model:high";
    let spawned = spawn_session(&fx.swarm, KEY, Some(selector)).await.unwrap();
    fx.swarm.host.stop(&spawned.pane).await.unwrap();
    restart_session(
        &fx.swarm,
        KEY,
        &spawned.name,
        None,
        &SetModelOptions::default(),
    )
    .await
    .unwrap();

    let specs = fx.specs();
    let spec = specs.last().unwrap();
    assert_eq!(spec["model"], selector);
    assert!(spec["thinking"].is_null());
}

#[tokio::test]
async fn provider_fallback_temporarily_switches_provider_and_effort_then_restores_the_original_pair()
 {
    use crate::config::stored::FALLBACK_SETTING;
    use crate::store::overrides::override_of;
    use crate::swarm::fallback::{FallbackEpisodes, SwarmFallback, fallback_idle};
    use overlord_core::state::iso_millis;

    let mut fx = Fx::new();
    let catalog = fx.world.root().join("fallback-models.json");
    std::fs::write(
        &catalog,
        r#"{"models":[
            {"provider":"anthropic","id":"claude-opus-5.5","thinking":["high"]},
            {"provider":"openai-codex","id":"gpt-6.2-sol","thinking":["persistent"]}
        ],"efforts":{
            "anthropic/claude-opus-5.5":["high"],
            "openai-codex/gpt-6.2-sol":["persistent"]
        }}"#,
    )
    .unwrap();
    fx.swarm.env = fx
        .swarm
        .env
        .clone()
        .with(crate::catalog::CATALOG_ENV, catalog.to_str().unwrap());
    fx.swarm.models = Arc::new(CatalogModels {
        env: fx.swarm.env.clone(),
    });
    let original_model = "anthropic/claude-opus-5.5";
    let original = "anthropic/claude-opus-5.5:high";
    let fallback_model = "openai-codex/gpt-6.2-sol";
    let fallback = "openai-codex/gpt-6.2-sol:persistent";
    store_value(&fx.db(), KEY, FALLBACK_SETTING, fallback, T).unwrap();

    let spawned = spawn_session(&fx.swarm, KEY, Some(original)).await.unwrap();
    crate::store::sessions::write_model(
        &fx.db(),
        KEY,
        &spawned.name,
        Some(original_model),
        Some("high"),
    )
    .unwrap();
    let file = fx.world.root().join("fallback-session.jsonl");
    let own = |stop_reason, at| {
        json!({
            "type": "message",
            "timestamp": iso_millis(at).unwrap(),
            "message": {
                "role": "assistant", "provider": "anthropic", "model": "claude-opus-5.5",
                "stopReason": stop_reason, "errorMessage": "service unavailable"
            }
        })
    };
    std::fs::write(&file, format!("{}\n", own("error", T))).unwrap();
    fx.rpc
        .lock()
        .unwrap()
        .sessions
        .get_mut(&spawned.pane)
        .unwrap()
        .session = Some(file.to_str().unwrap().to_owned());
    let ops = SwarmFallback { swarm: &fx.swarm };
    let mut episodes = FallbackEpisodes::default();

    let moved = fallback_idle(
        &fx.swarm.db,
        &fx.swarm.env,
        KEY,
        T,
        fx.notices.as_ref(),
        &ops,
        &mut episodes,
    )
    .await
    .unwrap();
    assert_eq!(moved.moved, std::slice::from_ref(&spawned.name));
    {
        let rpc = fx.rpc.lock().unwrap();
        let live = &rpc.sessions[&spawned.pane];
        assert_eq!(live.model.as_deref(), Some(fallback_model));
        assert_eq!(live.thinking.as_deref(), Some("persistent"));
    }
    let over = override_of(&fx.db(), KEY, &spawned.name).unwrap().unwrap();
    assert_eq!(over.model, fallback);
    assert_eq!(over.back, original_model);
    assert_eq!(over.back_effort.as_deref(), Some("high"));
    assert!(over.back_exact);
    assert_eq!(
        crate::store::sessions::recorded_model(&fx.db(), KEY, &spawned.name)
            .unwrap()
            .as_deref(),
        Some(original),
    );

    std::fs::write(&file, format!("{}\n", own("stop", T + 1.0))).unwrap();
    fallback_idle(
        &fx.swarm.db,
        &fx.swarm.env,
        KEY,
        T + 1.0,
        fx.notices.as_ref(),
        &ops,
        &mut episodes,
    )
    .await
    .unwrap();
    assert!(override_of(&fx.db(), KEY, &spawned.name).unwrap().is_none());
    {
        let rpc = fx.rpc.lock().unwrap();
        let live = &rpc.sessions[&spawned.pane];
        assert_eq!(live.model.as_deref(), Some(original_model));
        assert_eq!(live.thinking.as_deref(), Some("high"));
    }

    fx.swarm.host.stop(&spawned.pane).await.unwrap();
    let refused = set_model(
        &fx.swarm,
        KEY,
        &spawned.name,
        fallback_model,
        &SetModelOptions {
            temporary: true,
            exact_effort: Some("persistent".to_owned()),
            ..SetModelOptions::default()
        },
    )
    .await
    .unwrap_err();
    assert!(
        refused.message().contains("cannot temporarily switch"),
        "{refused}"
    );
    assert!(
        fx.rpc
            .lock()
            .unwrap()
            .sessions
            .get(&spawned.pane)
            .is_none_or(|session| !session.running)
    );
}

#[tokio::test]
async fn with_only_dead_nodes_sessions_spawn_send_restart_and_stop_as_with_no_node() {
    let asks = asks_naming_no_node();
    // Before nodes: no registry row, a session host that knows no node, tickets that ask nothing of placement.
    let before = Fx::new();
    let expected = lifecycle(&before, &vec![PlacementInputs::default(); asks.len()]).await;
    assert_eq!(expected.rows.len(), asks.len() + 1, "{:?}", expected.rows);
    let tickets: Vec<_> = expected
        .rows
        .iter()
        .filter(|(name, ..)| name != "Lead")
        .collect();
    assert!(
        tickets.len() == asks.len()
            && tickets
                .iter()
                .all(|(_, pane, node)| pane.is_some() && node.is_none()),
        "{:?}",
        expected.rows
    );
    for verb in ["home ", "start ", "prompt ", "stop "] {
        assert!(
            expected
                .calls
                .iter()
                .filter(|c| c.starts_with(verb))
                .count()
                >= asks.len(),
            "{verb}for each session: {:?}",
            expected.calls
        );
    }

    // With nodes: overlordd's session host (`Routed` over the uplinks), nodes that take no work, tickets asking all
    // placement can be asked without naming a node.
    let db = Arc::new(Mutex::new(testdb()));
    let links = Links::new(
        Arc::new(Frozen),
        Arc::clone(&db),
        std::env::temp_dir(),
        Arc::new(crate::node::channel::CentralKey::generate().unwrap()),
    )
    .unwrap();
    let after = Fx::over(db, move |local| Arc::new(Routed::new(local, links)));
    dead_nodes(&after);
    let got = lifecycle(&after, &asks).await;
    assert_eq!(got, expected);
}
