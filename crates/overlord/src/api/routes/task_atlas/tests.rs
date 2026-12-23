#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use std::collections::{BTreeMap, BTreeSet};

use overlord_core::github::{CheckRead, CheckState, CiCheck};
use overlord_db::{Db, testdb};
use rusqlite::params;
use serde_json::{Value, json};

use super::{BoundedJson, BuildError, Visibility, read_snapshot};
use crate::store::task_link_checks::{
    self, QueueCandidate, QueueLink, QueueObservation, TrunkChecks, TrunkCiKind,
};
use crate::store::tickets::{self, NewTicket};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::store::{blockers, task_deps};
use std::io::Write as _;

const KEY: &str = "/atlas/synthetic";
const KEY_BYTES: &[u8] = b"invented atlas test key";
const NOW: f64 = 1_800_000_100.0;
const OLDER: f64 = 1_800_000_000.0;
const PR: &str = "https://github.com/example/widgets/pull/42";
const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OTHER_HEAD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const MERGE: &str = "cccccccccccccccccccccccccccccccccccccccc";
const QUEUE: &str = "dddddddddddddddddddddddddddddddddddddddd";

fn world() -> Db {
    let db = testdb();
    init_workspace(&db, KEY, "AtlasLead", OLDER, &WorkspaceFields::default()).unwrap();
    db.conn().execute("INSERT INTO sessions (workspace,name,profile,created_ts) VALUES (?1,'Worker','worker',?2)", (KEY, OLDER)).unwrap();
    db
}

fn task(db: &Db, slug: &str, holder: Option<&str>, pending: bool, at: f64) {
    tickets::add(
        db,
        KEY,
        &NewTicket {
            slug,
            title: slug,
            session: holder,
            ..NewTicket::default()
        },
        at,
    )
    .unwrap();
    if pending {
        db.conn().execute("UPDATE subjects SET pending_brief='synthetic brief' WHERE workspace=?1 AND slug=?2", (KEY, slug)).unwrap();
    }
}

fn row(db: &Db, id: i64, slug: &str, name: &str, target: &str) {
    db.conn().execute(
        "INSERT INTO blockers (id,workspace,slug,kind,name,target,prose,raised_by,raised_ts,next_ts,every_s)
             VALUES (?1,?2,?3,'wait',?4,?5,'private invented prose','Worker',?6,?7,300)",
        params![id, KEY, slug, name, target, OLDER + 10.0, NOW + 100.0],
    ).unwrap();
}

fn snapshot(db: &Db, visible: Visibility<'_>) -> Value {
    serde_json::from_slice(&read_snapshot(db, KEY, KEY_BYTES, || NOW, visible).unwrap()).unwrap()
}

fn keys(sample: &Value) -> BTreeMap<&str, &str> {
    sample["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| {
            (
                task["slug"].as_str().unwrap(),
                task["task_key"].as_str().unwrap(),
            )
        })
        .collect()
}

fn pairs(sample: &Value, quarantined: bool) -> BTreeSet<(&str, &str)> {
    sample["relationships"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|edge| edge["quarantined"] == quarantined)
        .map(|edge| {
            (
                edge["prerequisite"].as_str().unwrap(),
                edge["waiter"].as_str().unwrap(),
            )
        })
        .collect()
}

#[test]
fn fifo_direct_gates_follow_visible_sql_order_including_younger_nonpending_siblings() {
    let db = world();
    // Equal timestamps use slug ordering, not insertion order. A younger sibling without a brief gates the first.
    for (slug, pending, at) in [
        ("pending-c", true, OLDER),
        ("pending-a", true, OLDER),
        ("pending-b", true, OLDER),
        ("nonpending-early", false, OLDER - 1.0),
        ("nonpending-late", false, OLDER + 1.0),
    ] {
        task(&db, slug, Some("Worker"), pending, at);
    }
    let all = snapshot(&db, Visibility::OWNER);
    let k = keys(&all);
    assert_eq!(
        pairs(&all, false),
        BTreeSet::from([
            (k["nonpending-early"], k["pending-a"]),
            (k["nonpending-late"], k["pending-a"]),
            (k["pending-a"], k["pending-b"]),
            (k["pending-b"], k["pending-c"]),
        ])
    );
    let lane = &all["lanes"][0];
    assert_eq!(
        lane["pending"],
        json!([k["pending-a"], k["pending-b"], k["pending-c"]])
    );
    assert_eq!(
        lane["nonpending"],
        json!([k["nonpending-early"], k["nonpending-late"]])
    );

    let hide = |slug: &str| {
        snapshot(
            &db,
            Visibility {
                task: &|s| s != slug,
                ..Visibility::OWNER
            },
        )
    };
    let middle = hide("pending-b");
    assert_eq!(
        pairs(&middle, false),
        BTreeSet::from([
            (k["nonpending-early"], k["pending-a"]),
            (k["nonpending-late"], k["pending-a"]),
            (k["pending-a"], k["pending-c"]),
        ])
    );
    let first = hide("pending-a");
    assert_eq!(
        pairs(&first, false),
        BTreeSet::from([
            (k["nonpending-early"], k["pending-b"]),
            (k["nonpending-late"], k["pending-b"]),
            (k["pending-b"], k["pending-c"]),
        ])
    );
    let no_lane = snapshot(
        &db,
        Visibility {
            lane: &|_| false,
            ..Visibility::OWNER
        },
    );
    assert_eq!(no_lane["lanes"], json!([]));
    assert!(pairs(&no_lane, false).is_empty());

    db.conn()
        .execute(
            "UPDATE subjects SET closed_ts=?2 WHERE workspace=?1 AND slug='nonpending-early'",
            (KEY, NOW),
        )
        .unwrap();
    db.conn().execute("INSERT INTO sessions (workspace,name,profile,created_ts) VALUES (?1,'Elsewhere','worker',?2)", (KEY, NOW)).unwrap();
    db.conn()
        .execute(
            "UPDATE subjects SET session='Elsewhere' WHERE workspace=?1 AND slug='pending-b'",
            [KEY],
        )
        .unwrap();
    let after = snapshot(&db, Visibility::OWNER);
    assert_eq!(keys(&after)["pending-b"], k["pending-b"]);
    assert_eq!(
        pairs(&after, false),
        BTreeSet::from([
            (k["nonpending-late"], k["pending-a"]),
            (k["pending-a"], k["pending-c"]),
        ])
    );
}

#[test]
fn legacy_cycle_self_loop_and_incident_edges_are_diagnostics_not_paths() {
    let db = world();
    for slug in ["a", "b", "c", "d", "e", "self", "unknown"] {
        task(&db, slug, None, false, OLDER);
    }
    for (id, waiter, prereq) in [
        (1, "a", "b"),
        (2, "b", "a"),
        (3, "b", "c"),
        (4, "c", "d"),
        (5, "e", "a"),
        (6, "self", "self"),
    ] {
        row(
            &db,
            id,
            waiter,
            "probe:ticket-closed",
            &json!({"ticket":prereq}).to_string(),
        );
    }
    row(
        &db,
        7,
        "unknown",
        "probe:ticket-closed",
        "{\"ticket\":false}",
    );
    let sample = snapshot(&db, Visibility::OWNER);
    let k = keys(&sample);
    assert_eq!(sample["coverage"], "partial");
    assert_eq!(pairs(&sample, false), BTreeSet::from([(k["d"], k["c"])]));
    assert_eq!(
        pairs(&sample, true),
        BTreeSet::from([
            (k["a"], k["b"]),
            (k["b"], k["a"]),
            (k["c"], k["b"]),
            (k["a"], k["e"]),
            (k["self"], k["self"]),
        ])
    );
    let cycles: BTreeSet<BTreeSet<&str>> = sample["cycles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cycle| {
            cycle["task_keys"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_str().unwrap())
                .collect()
        })
        .collect();
    assert_eq!(
        cycles,
        BTreeSet::from([
            BTreeSet::from([k["a"], k["b"]]),
            BTreeSet::from([k["self"]])
        ])
    );
    assert!(sample["annotations"].as_array().unwrap().iter().any(|a| {
        a["task_key"] == k["unknown"]
            && a["reason"] == "unavailable_hold"
            && a["direction"] == "upstream"
    }));
    assert_eq!(sample["blockages"], json!([]));
    assert!(
        sample["relationships"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["quarantined"] == true && e["bindings"][0]["read_ref"]["id"] == "B6")
    );
}

#[test]
fn hidden_membership_and_unreadable_cards_cannot_change_payload_or_limit_decision() {
    let db = world();
    for slug in ["a", "c"] {
        task(&db, slug, Some("Worker"), true, OLDER);
    }
    row(
        &db,
        1,
        "c",
        "probe:pr-merged",
        &json!({"pr":PR}).to_string(),
    );
    let visible = || Visibility {
        task: &|slug| !slug.starts_with("hidden"),
        record: &|_, id| id < 100,
        ..Visibility::OWNER
    };
    let before = snapshot(&db, visible());
    let transaction = db.conn().unchecked_transaction().unwrap();
    transaction
        .execute(
            "WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<1001)
         INSERT INTO subjects (workspace,slug,title,created_ts,session,pending_brief)
         SELECT ?1,'hidden'||i,CAST(x'ff' AS TEXT),?2,'Worker','hidden pending brief' FROM n",
            (KEY, OLDER - 1.0),
        )
        .unwrap();
    transaction
        .execute(
            "WITH RECURSIVE n(i) AS (VALUES(0) UNION ALL SELECT i+1 FROM n WHERE i<4001)
         INSERT INTO blockers (id,workspace,slug,kind,name,target,prose,raised_by,raised_ts)
         SELECT 100+i,?1,'c','wait',CAST(x'ff' AS TEXT),zeroblob(4096),'hidden','Hidden',?2 FROM n",
            (KEY, OLDER),
        )
        .unwrap();
    transaction.execute(
        "INSERT INTO task_links (workspace,slug,repo,pr,state,how,seen_ts) VALUES (?1,'hidden0','example/widgets',42,'open','recorded',?2)",
        (KEY, OLDER),
    ).unwrap();
    transaction.commit().unwrap();
    assert_eq!(snapshot(&db, visible()), before);
}

#[test]
fn pr_progress_reuses_exact_owner_link_and_sha_without_changing_causality() {
    let db = world();
    for slug in ["owner", "waiter-a", "waiter-b"] {
        task(&db, slug, None, false, OLDER);
    }
    for (id, waiter) in [(1, "waiter-a"), (2, "waiter-b")] {
        row(
            &db,
            id,
            waiter,
            "probe:pr-merged",
            &json!({"pr":PR}).to_string(),
        );
    }
    db.conn().execute("INSERT INTO merge_slot (workspace,slot_no,repo,base,slug,session,pr,head_sha,state,ordered_ts,updated_ts)
        VALUES (?1,1,'example/widgets','main','owner','AtlasLead',42,?2,'preparing',?3,?3)", (KEY, HEAD, OLDER)).unwrap();
    db.conn()
        .execute(
            "INSERT INTO task_links (workspace,link_id,slug,repo,repo_id,pr,slot_no,state,how,seen_ts)
        VALUES (?1,4,'owner','example/widgets',11,42,1,'open','recorded',?2)",
            (KEY, OLDER),
        )
        .unwrap();
    let checks = [CheckRead {
        check: CiCheck {
            name: "synthetic check output is not copied".to_owned(),
            url: "https://ci.example.invalid".to_owned(),
        },
        state: CheckState::Pending,
        started: None,
        finished: None,
        queued: true,
    }];
    task_link_checks::record(&db, KEY, 4, HEAD, &checks, NOW).unwrap();
    task_link_checks::record_trunk(&db, KEY, 4, TrunkCiKind::Queue, QUEUE, &checks, NOW).unwrap();
    let legacy = snapshot(&db, Visibility::OWNER);
    assert_eq!(
        legacy["relationships"][0]["bindings"][0]["ci_refs"][0]["phase"],
        "branch"
    );
    assert_eq!(
        legacy["relationships"][0]["bindings"][0]["ci_refs"]
            .as_array()
            .unwrap()
            .len(),
        1,
        "an existing queue SHA does not prove which PR it belongs to",
    );
    let owners = || task_link_checks::queue_links(&db, KEY).unwrap();
    let queue_on = |base, head, repo_id| {
        task_link_checks::record_queue(
            &db,
            KEY,
            ("example/widgets", 42),
            &owners()["example/widgets"][&42],
            base,
            QueueObservation::Live(QueueCandidate {
                head,
                candidate: QUEUE,
                repo_id,
                checks: &checks,
            }),
            NOW,
        )
        .unwrap();
    };
    queue_on("main", HEAD, None);
    assert_eq!(snapshot(&db, Visibility::OWNER), legacy);
    queue_on("main", HEAD, Some(99));
    assert_eq!(snapshot(&db, Visibility::OWNER), legacy);
    queue_on("main", HEAD, Some(11));
    let branch = snapshot(&db, Visibility::OWNER);
    let links = branch["relationships"].as_array().unwrap();
    assert_eq!(links.len(), 2);
    let refs = |sample: &Value| sample["relationships"][0]["bindings"][0]["ci_refs"].clone();
    let branch_refs = refs(&branch);
    assert_eq!(branch_refs, links[1]["bindings"][0]["ci_refs"]);
    assert_eq!(branch_refs[0]["phase"], "branch");
    assert_eq!(branch_refs[0]["sha"], HEAD);
    assert_eq!(branch_refs[0]["link_id"], 4);
    assert_eq!(branch_refs[1]["phase"], "queue");
    assert_eq!(branch_refs[1]["sha"], QUEUE);
    assert_eq!(branch_refs[1]["link_id"], 4);
    assert_eq!(branch["topology_revision"], legacy["topology_revision"]);
    assert!(branch["blockages"][0].get("ci_refs").is_none());
    assert!(!branch.to_string().contains("synthetic check output"));

    db.conn()
        .execute(
            "INSERT INTO task_link_checks (workspace,link_id,head,name,state,url,since)
          VALUES (?1,4,?2,'Synthetic old-head check','pass','',?3)",
            (KEY, OTHER_HEAD, NOW),
        )
        .unwrap();
    let mixed = snapshot(&db, Visibility::OWNER);
    assert_eq!(refs(&mixed)[0]["phase"], "queue");
    assert_eq!(
        refs(&mixed).as_array().unwrap().len(),
        1,
        "mixed branch heads cannot produce a branch reference"
    );
    assert_eq!(mixed["topology_revision"], branch["topology_revision"]);
    task_link_checks::record(&db, KEY, 4, HEAD, &checks, NOW).unwrap();

    let old_head = owners();
    db.conn()
        .execute(
            "UPDATE merge_slot SET head_sha=?2 WHERE workspace=?1 AND slot_no=1",
            (KEY, OTHER_HEAD),
        )
        .unwrap();
    let moved = snapshot(&db, Visibility::OWNER);
    assert!(refs(&moved).is_null());
    assert_eq!(moved["topology_revision"], branch["topology_revision"]);
    task_link_checks::record_queue(
        &db,
        KEY,
        ("example/widgets", 42),
        &old_head["example/widgets"][&42],
        "main",
        QueueObservation::Live(QueueCandidate {
            head: HEAD,
            candidate: OTHER_HEAD,
            repo_id: Some(11),
            checks: &checks,
        }),
        NOW,
    )
    .unwrap();
    let retained = task_link_checks::trunk_of_tasks(&db, KEY, &["owner".to_owned()]).unwrap();
    assert_eq!(
        retained[&4][0].sha, QUEUE,
        "a late old-head result cannot replace the last candidate"
    );
    task_link_checks::record(&db, KEY, 4, OTHER_HEAD, &[], NOW).unwrap();
    queue_on("main", OTHER_HEAD, Some(11));
    assert_eq!(refs(&snapshot(&db, Visibility::OWNER))[0]["phase"], "queue");

    db.conn()
        .execute(
            "UPDATE merge_slot SET base='release' WHERE workspace=?1 AND slot_no=1",
            [KEY],
        )
        .unwrap();
    queue_on("main", OTHER_HEAD, Some(11));
    assert!(
        refs(&snapshot(&db, Visibility::OWNER)).is_null(),
        "old base must not decorate a retargeted PR"
    );
    queue_on("release", OTHER_HEAD, Some(11));
    assert_eq!(refs(&snapshot(&db, Visibility::OWNER))[0]["phase"], "queue");

    db.conn()
        .execute(
            "UPDATE task_links SET repo_id=12 WHERE workspace=?1 AND link_id=4",
            [KEY],
        )
        .unwrap();
    assert!(
        refs(&snapshot(&db, Visibility::OWNER)).is_null(),
        "repo identity changed"
    );
    task_link_checks::record_trunk(&db, KEY, 4, TrunkCiKind::Queue, QUEUE, &checks, NOW).unwrap();
    assert!(
        refs(&snapshot(&db, Visibility::OWNER)).is_null(),
        "a legacy writer cannot bless the same candidate"
    );
    queue_on("release", OTHER_HEAD, Some(12));
    assert_eq!(refs(&snapshot(&db, Visibility::OWNER))[0]["phase"], "queue");

    db.conn()
        .execute(
            "UPDATE task_links SET state='merged',merge_sha=?2 WHERE workspace=?1 AND link_id=4",
            (KEY, MERGE),
        )
        .unwrap();
    task_link_checks::record_trunk(&db, KEY, 4, TrunkCiKind::Main, OTHER_HEAD, &checks, NOW)
        .unwrap();
    assert_eq!(
        refs(&snapshot(&db, Visibility::OWNER))[0]["phase"],
        "queue",
        "wrong main commit must not become Main CI"
    );
    task_link_checks::record_trunk(&db, KEY, 4, TrunkCiKind::Main, MERGE, &checks, NOW).unwrap();
    let main = snapshot(&db, Visibility::OWNER);
    assert_eq!(refs(&main)[0]["phase"], "main");
    assert_eq!(refs(&main)[0]["sha"], MERGE);
    assert_eq!(main["topology_revision"], branch["topology_revision"]);
    assert_eq!(main["blockages"], branch["blockages"]);
    assert_eq!(pairs(&main, false), pairs(&branch, false));

    let hidden = || {
        snapshot(
            &db,
            Visibility {
                task: &|slug| slug != "owner",
                ..Visibility::OWNER
            },
        )
    };
    let before = hidden();
    assert!(refs(&before).is_null());
    db.conn()
        .execute(
            "UPDATE task_links SET merge_sha=?2 WHERE workspace=?1 AND link_id=4",
            (KEY, OTHER_HEAD),
        )
        .unwrap();
    assert_eq!(hidden(), before);
}

#[test]
fn an_orphan_queue_candidate_and_an_unrepresentable_link_id_do_not_acquire_ci_refs() {
    const BIG: i64 = 9_007_199_254_740_992;
    let db = world();
    for slug in ["old-owner", "new-owner", "waiter"] {
        task(&db, slug, None, false, OLDER);
    }
    db.conn()
        .execute(
            "INSERT INTO task_links (workspace,link_id,slug,repo,repo_id,pr,base,state,how,seen_ts)
          VALUES (?1,1,'old-owner','example/widgets',11,42,'main','open','recorded',?2)",
            (KEY, OLDER),
        )
        .unwrap();
    let checks = [CheckRead {
        check: CiCheck {
            name: "Synthetic previous run".to_owned(),
            url: String::new(),
        },
        state: CheckState::Pending,
        started: None,
        finished: None,
        queued: true,
    }];
    task_link_checks::record(&db, KEY, 1, HEAD, &checks, NOW).unwrap();
    let previous = task_link_checks::queue_links(&db, KEY).unwrap();
    let previous = &previous["example/widgets"][&42];
    task_link_checks::record_queue(
        &db,
        KEY,
        ("example/widgets", 42),
        previous,
        "main",
        QueueObservation::Live(QueueCandidate {
            head: HEAD,
            candidate: QUEUE,
            repo_id: Some(11),
            checks: &checks,
        }),
        NOW,
    )
    .unwrap();
    tickets::remove(&db, KEY, "old-owner").unwrap();
    db.conn()
        .execute(
            "INSERT INTO task_links (workspace,slug,repo,repo_id,pr,base,state,how,seen_ts)
          VALUES (?1,'new-owner','example/widgets',11,42,'main','open','recorded',?2)",
            (KEY, NOW),
        )
        .unwrap();
    assert_eq!(db.conn().last_insert_rowid(), 1);
    task_link_checks::record(&db, KEY, 1, HEAD, &checks, NOW).unwrap();
    task_link_checks::record_queue(
        &db,
        KEY,
        ("example/widgets", 42),
        previous,
        "main",
        QueueObservation::Live(QueueCandidate {
            head: HEAD,
            candidate: OTHER_HEAD,
            repo_id: Some(11),
            checks: &checks,
        }),
        NOW,
    )
    .unwrap();
    let stored = task_link_checks::trunk_of_tasks(&db, KEY, &["new-owner".to_owned()]).unwrap();
    assert_eq!(
        stored[&1][0].sha, QUEUE,
        "an in-flight result cannot replace the reused link's observations"
    );
    row(
        &db,
        1,
        "waiter",
        "probe:pr-merged",
        &json!({"pr":PR}).to_string(),
    );
    let binding = |sample: &Value| sample["relationships"][0]["bindings"][0].clone();
    let orphan = binding(&snapshot(&db, Visibility::OWNER));
    assert_eq!(orphan["provenance"]["owner"]["id"], "new-owner");
    assert_eq!(orphan["ci_refs"].as_array().unwrap().len(), 1);
    assert_eq!(
        orphan["ci_refs"][0]["phase"], "branch",
        "never bind an orphaned candidate to a new owner"
    );

    db.conn()
        .execute(
            "DELETE FROM task_link_checks WHERE workspace=?1 AND link_id=1",
            [KEY],
        )
        .unwrap();
    db.conn()
        .execute(
            "UPDATE task_links SET link_id=?2 WHERE workspace=?1 AND link_id=1",
            (KEY, BIG),
        )
        .unwrap();
    task_link_checks::record(&db, KEY, BIG, HEAD, &checks, NOW).unwrap();
    let oversized = binding(&snapshot(&db, Visibility::OWNER));
    assert_eq!(oversized["provenance"], orphan["provenance"]);
    assert_eq!(oversized["binding_key"], orphan["binding_key"]);
    assert!(oversized.get("ci_refs").is_none());
}

#[test]
fn a_closed_pr_can_finish_its_existing_queue_checks_without_an_atlas_ref() {
    let db = world();
    task(&db, "owner", None, false, OLDER);
    task(&db, "waiter", None, false, OLDER);
    row(
        &db,
        1,
        "waiter",
        "probe:pr-merged",
        &json!({"pr":PR}).to_string(),
    );
    db.conn().execute(
        "INSERT INTO task_links (workspace,link_id,slug,repo,repo_id,pr,base,state,how,seen_ts,checks_head)
         VALUES (?1,1,'owner','example/widgets',11,42,'main','closed','recorded',?2,?3)",
        (KEY, NOW, HEAD),
    ).unwrap();
    let check = |state| CheckRead {
        check: CiCheck {
            name: "Synthetic build".to_owned(),
            url: String::new(),
        },
        state,
        started: None,
        finished: None,
        queued: false,
    };
    task_link_checks::record_trunk(
        &db,
        KEY,
        1,
        TrunkCiKind::Queue,
        QUEUE,
        &[check(CheckState::Pending)],
        NOW,
    )
    .unwrap();
    assert!(task_link_checks::trunk_running(&db, KEY, TrunkCiKind::Queue, OLDER).unwrap());
    let links = task_link_checks::queue_links(&db, KEY).unwrap();
    task_link_checks::record_queue(
        &db,
        KEY,
        ("example/widgets", 42),
        &links["example/widgets"][&42],
        "main",
        QueueObservation::Recent(QueueCandidate {
            head: HEAD,
            candidate: QUEUE,
            repo_id: Some(11),
            checks: &[check(CheckState::Pass)],
        }),
        NOW,
    )
    .unwrap();
    assert!(!task_link_checks::trunk_running(&db, KEY, TrunkCiKind::Queue, OLDER).unwrap());
    let sample = snapshot(&db, Visibility::OWNER);
    assert!(
        sample["relationships"][0]["bindings"][0]
            .get("ci_refs")
            .is_none()
    );
}

fn slotted_queue() -> Db {
    let db = world();
    task(&db, "owner", None, false, OLDER);
    task(&db, "waiter", None, false, OLDER);
    row(
        &db,
        1,
        "waiter",
        "probe:pr-merged",
        &json!({"pr":PR}).to_string(),
    );
    db.conn().execute(
        "INSERT INTO merge_slot (workspace,slot_no,repo,base,slug,session,pr,head_sha,state,ordered_ts,updated_ts)
         VALUES (?1,1,'example/widgets','main','owner','AtlasLead',42,?2,'preparing',?3,?3)",
        (KEY, HEAD, OLDER),
    ).unwrap();
    db.conn().execute(
        "INSERT INTO task_links (workspace,link_id,slug,repo,repo_id,pr,slot_no,state,how,seen_ts)
         VALUES (?1,1,'owner','example/widgets',11,42,1,'open','recorded',?2)",
        (KEY, OLDER),
    ).unwrap();
    db
}

fn queue_owner(db: &Db) -> QueueLink {
    task_link_checks::queue_links(db, KEY)
        .unwrap()
        .remove("example/widgets")
        .unwrap()
        .remove(&42)
        .unwrap()
}

fn observe_queue(db: &Db, link: &QueueLink, base: &str, observation: QueueObservation<'_>) {
    task_link_checks::record_queue(
        db,
        KEY,
        ("example/widgets", 42),
        link,
        base,
        observation,
        NOW,
    )
    .unwrap();
}

fn candidate<'a>(head: &'a str, sha: &'a str, checks: &'a [CheckRead]) -> QueueCandidate<'a> {
    QueueCandidate {
        head,
        candidate: sha,
        repo_id: Some(11),
        checks,
    }
}

fn queue_ref(db: &Db) -> Value {
    snapshot(db, Visibility::OWNER)["relationships"][0]["bindings"][0]["ci_refs"]
        .as_array()
        .and_then(|refs| refs.iter().find(|reference| reference["phase"] == "queue"))
        .map_or(Value::Null, |reference| reference["sha"].clone())
}

fn legacy_queue(db: &Db) -> TrunkChecks {
    task_link_checks::trunk_of_tasks(db, KEY, &["owner".to_owned()])
        .unwrap()
        .remove(&1)
        .unwrap()
        .into_iter()
        .find(|row| row.kind == TrunkCiKind::Queue)
        .unwrap()
}

fn queue_check(state: CheckState) -> CheckRead {
    CheckRead {
        check: CiCheck {
            name: "Synthetic build".to_owned(),
            url: String::new(),
        },
        state,
        started: None,
        finished: None,
        queued: false,
    }
}

#[test]
fn queue_provenance_requires_the_pr_facts_and_slot_heads_not_to_conflict() {
    let db = slotted_queue();
    let pending = [queue_check(CheckState::Pending)];
    let live = |head, sha| QueueObservation::Live(candidate(head, sha, &pending));
    let missing_pr_head = queue_owner(&db);
    task_link_checks::record(&db, KEY, 1, HEAD, &[], NOW).unwrap();
    observe_queue(&db, &missing_pr_head, "main", live(HEAD, QUEUE));
    assert!(
        queue_ref(&db).is_null(),
        "learning the PR head fences the in-flight write"
    );

    observe_queue(&db, &queue_owner(&db), "main", live(HEAD, QUEUE));
    assert_eq!(queue_ref(&db), QUEUE);

    task_link_checks::record(&db, KEY, 1, OTHER_HEAD, &[], NOW).unwrap();
    assert!(
        queue_ref(&db).is_null(),
        "a push hides the old ref before the slot catches up"
    );

    let conflicting = queue_owner(&db);
    for head in [HEAD, OTHER_HEAD] {
        observe_queue(&db, &conflicting, "main", live(head, MERGE));
    }
    assert_eq!(
        legacy_queue(&db).sha,
        QUEUE,
        "neither conflicting head can replace the build"
    );
}

#[test]
fn requeue_removes_only_the_current_lanes_ref_and_keeps_legacy_queue_checks() {
    let db = slotted_queue();
    let link = queue_owner(&db);
    let pending = [queue_check(CheckState::Pending)];
    observe_queue(
        &db,
        &link,
        "main",
        QueueObservation::Live(candidate(HEAD, QUEUE, &pending)),
    );
    assert_eq!(queue_ref(&db), QUEUE);
    let before = legacy_queue(&db);

    for (base, head) in [("release", HEAD), ("main", OTHER_HEAD)] {
        observe_queue(&db, &link, base, QueueObservation::Superseded { head });
        assert_eq!(
            queue_ref(&db),
            QUEUE,
            "supersession is scoped to the exact base and head"
        );
    }

    observe_queue(
        &db,
        &link,
        "main",
        QueueObservation::Superseded { head: HEAD },
    );
    assert!(queue_ref(&db).is_null());
    assert_eq!(legacy_queue(&db), before);
    assert!(task_link_checks::trunk_running(&db, KEY, TrunkCiKind::Queue, OLDER).unwrap());

    let finished = [queue_check(CheckState::Pass)];
    observe_queue(
        &db,
        &link,
        "main",
        QueueObservation::LegacyTerminal(candidate(HEAD, QUEUE, &finished)),
    );
    assert!(queue_ref(&db).is_null());
    assert_eq!(legacy_queue(&db).checks[0].state, CheckState::Pass);
}

#[test]
fn requeue_cannot_revive_a_previous_candidate_on_a_push_back_to_its_head() {
    let db = slotted_queue();
    let pending = [queue_check(CheckState::Pending)];
    observe_queue(
        &db,
        &queue_owner(&db),
        "main",
        QueueObservation::Live(candidate(HEAD, QUEUE, &pending)),
    );
    assert_eq!(queue_ref(&db), QUEUE);

    let move_head = |head| {
        db.conn()
            .execute(
                "UPDATE merge_slot SET head_sha=?2 WHERE workspace=?1 AND slot_no=1",
                (KEY, head),
            )
            .unwrap();
        task_link_checks::record(&db, KEY, 1, head, &pending, NOW).unwrap();
    };
    move_head(OTHER_HEAD);
    observe_queue(
        &db,
        &queue_owner(&db),
        "main",
        QueueObservation::Superseded { head: OTHER_HEAD },
    );
    move_head(HEAD);
    assert!(queue_ref(&db).is_null());
    assert_eq!(legacy_queue(&db).sha, QUEUE);
}

#[test]
fn queue_lane_round_trips_do_not_restore_a_receipt_or_authorize_an_in_flight_result() {
    let db = slotted_queue();
    let pending = [queue_check(CheckState::Pending)];
    let before = queue_owner(&db);
    observe_queue(
        &db,
        &before,
        "main",
        QueueObservation::Live(candidate(HEAD, QUEUE, &pending)),
    );
    assert_eq!(queue_ref(&db), QUEUE);

    for base in ["release", "main"] {
        db.conn()
            .execute(
                "UPDATE merge_slot SET base=?2 WHERE workspace=?1 AND slot_no=1",
                (KEY, base),
            )
            .unwrap();
    }
    assert!(queue_ref(&db).is_null());
    assert!(
        task_link_checks::legacy_queue_candidate(&db, KEY, &before)
            .unwrap()
            .is_none()
    );
    observe_queue(
        &db,
        &before,
        "main",
        QueueObservation::Live(candidate(HEAD, MERGE, &pending)),
    );
    assert!(queue_ref(&db).is_null());
    assert_eq!(legacy_queue(&db).sha, QUEUE);
    observe_queue(
        &db,
        &queue_owner(&db),
        "main",
        QueueObservation::Live(candidate(HEAD, MERGE, &pending)),
    );
    assert_eq!(queue_ref(&db), MERGE);
}

#[test]
fn old_base_terminal_candidate_finishes_legacy_bar_without_proving_the_new_lane() {
    let db = slotted_queue();
    let pending = [queue_check(CheckState::Pending)];
    let passed = [queue_check(CheckState::Pass)];
    observe_queue(
        &db,
        &queue_owner(&db),
        "main",
        QueueObservation::Live(candidate(HEAD, QUEUE, &pending)),
    );
    db.conn()
        .execute(
            "UPDATE merge_slot SET base='release' WHERE workspace=?1 AND slot_no=1",
            [KEY],
        )
        .unwrap();
    let retargeted = queue_owner(&db);
    assert_eq!(
        task_link_checks::legacy_queue_candidate(&db, KEY, &retargeted)
            .unwrap()
            .as_deref(),
        Some(QUEUE)
    );

    for sha in [MERGE, QUEUE] {
        observe_queue(
            &db,
            &retargeted,
            "main",
            QueueObservation::LegacyTerminal(candidate(HEAD, sha, &passed)),
        );
        assert_eq!(legacy_queue(&db).sha, QUEUE);
        assert!(queue_ref(&db).is_null());
    }
    assert_eq!(legacy_queue(&db).checks[0].state, CheckState::Pass);
    assert!(
        task_link_checks::legacy_queue_candidate(&db, KEY, &retargeted)
            .unwrap()
            .is_none()
    );
}

#[test]
fn finished_prior_head_only_settles_its_already_stored_legacy_candidate() {
    let db = slotted_queue();
    let pending = [queue_check(CheckState::Pending)];
    let finished = [queue_check(CheckState::Pass)];
    let before_push = queue_owner(&db);
    observe_queue(
        &db,
        &before_push,
        "main",
        QueueObservation::Live(candidate(HEAD, QUEUE, &pending)),
    );
    let before = legacy_queue(&db);

    task_link_checks::record(&db, KEY, 1, OTHER_HEAD, &[], NOW).unwrap();
    observe_queue(
        &db,
        &before_push,
        "main",
        QueueObservation::Recent(candidate(HEAD, QUEUE, &finished)),
    );
    assert_eq!(
        legacy_queue(&db),
        before,
        "the owner fence also applies to a late finish"
    );

    let after_push = queue_owner(&db);
    let partial = [
        queue_check(CheckState::Pass),
        CheckRead {
            check: CiCheck {
                name: "Another check".to_owned(),
                url: String::new(),
            },
            ..queue_check(CheckState::Pending)
        },
    ];
    for (sha, reads) in [(QUEUE, &partial[..]), (MERGE, &finished[..])] {
        observe_queue(
            &db,
            &after_push,
            "main",
            QueueObservation::Recent(candidate(HEAD, sha, reads)),
        );
        assert_eq!(legacy_queue(&db), before);
    }

    observe_queue(
        &db,
        &after_push,
        "main",
        QueueObservation::Recent(candidate(HEAD, QUEUE, &finished)),
    );
    assert_eq!(legacy_queue(&db).checks[0].state, CheckState::Pass);
    assert!(!task_link_checks::trunk_running(&db, KEY, TrunkCiKind::Queue, OLDER).unwrap());
    assert!(queue_ref(&db).is_null());

    db.conn()
        .execute(
            "UPDATE merge_slot SET head_sha=?2 WHERE workspace=?1 AND slot_no=1",
            (KEY, OTHER_HEAD),
        )
        .unwrap();
    let caught_up = queue_owner(&db);
    observe_queue(
        &db,
        &caught_up,
        "main",
        QueueObservation::Live(candidate(OTHER_HEAD, MERGE, &pending)),
    );
    observe_queue(
        &db,
        &caught_up,
        "main",
        QueueObservation::Recent(candidate(HEAD, QUEUE, &finished)),
    );
    let latest = legacy_queue(&db);
    assert_eq!(latest.sha, MERGE);
    assert_eq!(latest.checks[0].state, CheckState::Pending);
    assert_eq!(queue_ref(&db), MERGE);
}

#[test]
fn the_byte_writer_caps_actual_utf8_and_json_escaping_instead_of_character_count() {
    // Quotation marks, a backslash, a control escape, and a four-byte character all affect actual wire size.
    let value = "\"\\\u{001f}😀";
    let encoded = serde_json::to_vec(value).unwrap();
    for (limit, permitted) in [(encoded.len(), true), (encoded.len() - 1, false)] {
        let mut writer = BoundedJson {
            bytes: Vec::new(),
            limit,
        };
        let result = serde_json::to_writer(&mut writer, value);
        assert_eq!(result.is_ok(), permitted);
        assert!(writer.bytes.len() <= limit);
        if permitted {
            assert_eq!(writer.bytes, encoded);
            assert!(writer.write_all(b" ").is_err());
        }
    }
    assert!(encoded.len() > value.chars().count());
}

fn unconfirmed_wake(db: &Db, id: i64, waiter: &str) {
    db.conn().execute(
        "INSERT INTO task_link_wakes (card_id,workspace,slug,incarnation,epoch,session,state,terminal_ts)
         SELECT ?2,s.workspace,s.slug,i.incarnation,i.epoch,s.session,'unconfirmed',?4
           FROM subjects s JOIN ticket_assignments i USING (workspace,slug)
          WHERE s.workspace=?1 AND s.slug=?3",
        (KEY, id, waiter, NOW),
    ).unwrap();
}

#[test]
fn failed_wakes_preserve_the_snapshot_without_disclosing_an_unfenced_ticket_watch_outcome() {
    const WATCH: i64 = 20;
    const TIMER: i64 = 21;
    let db = world();
    task(&db, "waiting", Some("Worker"), false, OLDER);
    task(&db, "visible-prerequisite", None, false, OLDER);
    task(&db, "watch-target", None, false, OLDER);
    let dep = task_deps::declare(
        &db,
        KEY,
        "waiting",
        "visible-prerequisite",
        "synthetic gate",
        "Worker",
        OLDER,
    )
    .unwrap();
    assert!(task_deps::resolve(&db, KEY, "waiting", "visible-prerequisite", "user", NOW).unwrap());
    unconfirmed_wake(&db, dep.card_id, "waiting");

    row(
        &db,
        WATCH,
        "waiting",
        "probe:ticket-closed",
        r#"{"ticket":"watch-target"}"#,
    );
    tickets::close(
        &db,
        KEY,
        "watch-target",
        "user",
        "invented close",
        NOW - 1.0,
    )
    .unwrap();
    assert!(blockers::clear(&db, KEY, WATCH, "overlord", "held", NOW).unwrap());
    unconfirmed_wake(&db, WATCH, "waiting");

    row(&db, TIMER, "waiting", "timeout", "10m");
    assert!(blockers::clear(&db, KEY, TIMER, "overlord", "elapsed", NOW).unwrap());
    unconfirmed_wake(&db, TIMER, "waiting");
    blockers::sync_wait_wake_failures(&db, KEY, NOW).unwrap();

    let visible = snapshot(&db, Visibility::OWNER);
    let annotations = visible["annotations"].as_array().unwrap();
    assert_eq!(annotations.len(), 2);
    assert!(
        annotations
            .iter()
            .all(|note| note["delivery"] == "unconfirmed" && note["direction"] == "none")
    );
    assert!(annotations.iter().any(|note| note["outcome"].is_null()));
    assert!(annotations.iter().any(|note| note["outcome"] == "elapsed"));
    assert!(pairs(&visible, false).is_empty());

    let alert: i64 = db
        .conn()
        .query_row(
            "SELECT id FROM blockers WHERE workspace=?1 AND name='wait-wake-failed'
               AND target=CAST(?2 AS TEXT)",
            (KEY, TIMER),
            |row| row.get(0),
        )
        .unwrap();
    let hide_alert = Visibility {
        record: &|_, id| id != alert,
        ..Visibility::OWNER
    };
    let hidden = snapshot(&db, hide_alert);
    assert_eq!(hidden["annotations"].as_array().unwrap().len(), 1);
    assert_eq!(hidden["annotations"][0]["delivery"], "unconfirmed");
    assert!(
        hidden["annotations"][0]["outcome"].is_null(),
        "a hidden alert cannot expose its failure receipt"
    );
    assert!(blockers::clear(&db, KEY, alert, "user", "cleared", NOW).unwrap());
    assert_eq!(
        snapshot(&db, Visibility::OWNER),
        hidden,
        "an acknowledged alert is no longer outstanding"
    );

    db.conn()
        .execute(
            "UPDATE subjects SET session=NULL WHERE workspace=?1 AND slug='waiting'",
            [KEY],
        )
        .unwrap();
    assert_eq!(snapshot(&db, Visibility::OWNER)["annotations"], json!([]));
}

#[test]
fn a_managed_manual_watch_clear_receipt_does_not_require_target_closure() {
    const WATCH: i64 = 20;
    let db = world();
    task(&db, "waiting", Some("Worker"), false, OLDER);
    task(&db, "watch-target", None, false, OLDER);
    row(
        &db,
        WATCH,
        "waiting",
        "probe:ticket-closed",
        r#"{"ticket":"watch-target"}"#,
    );
    db.conn()
        .execute(
            "UPDATE blockers SET tracked_probe_wake=1 WHERE id=?1",
            [WATCH],
        )
        .unwrap();

    let open = snapshot(&db, Visibility::OWNER);
    let known = keys(&open);
    assert_eq!(
        pairs(&open, false),
        BTreeSet::from([(known["watch-target"], known["waiting"])])
    );
    assert!(
        blockers::clear(
            &db,
            KEY,
            WATCH,
            "user",
            "cleared: private manual reason",
            NOW
        )
        .unwrap()
    );
    unconfirmed_wake(&db, WATCH, "waiting");

    let cleared = snapshot(&db, Visibility::OWNER);
    assert!(keys(&cleared).contains_key("watch-target"));
    assert!(pairs(&cleared, false).is_empty());
    assert_eq!(cleared["annotations"].as_array().unwrap().len(), 1);
    assert_eq!(cleared["annotations"][0]["task_key"], known["waiting"]);
    assert_eq!(cleared["annotations"][0]["delivery"], "unconfirmed");
    assert_eq!(cleared["annotations"][0]["outcome"], "cleared");
    assert_eq!(
        cleared["annotations"][0]["settled_at"],
        json!(overlord_core::time::iso(Some(NOW)))
    );
    assert!(!cleared.to_string().contains("private manual reason"));

    let hide_target = Visibility {
        task: &|slug| slug != "watch-target",
        ..Visibility::OWNER
    };
    assert_eq!(snapshot(&db, hide_target)["annotations"], json!([]));
}

#[test]
fn malformed_probe_counters_do_not_poison_other_waits_or_the_snapshot() {
    let db = world();
    task(&db, "waiting", None, false, OLDER);
    row(&db, 1, "waiting", "timeout", "10m");
    row(
        &db,
        2,
        "waiting",
        "probe:pr-merged",
        &json!({"pr":PR}).to_string(),
    );
    db.conn()
        .execute(
            "UPDATE blockers SET broken_runs='malformed' WHERE workspace=?1",
            [KEY],
        )
        .unwrap();
    let sample = snapshot(&db, Visibility::OWNER);
    assert_eq!(sample["blockages"].as_array().unwrap().len(), 1);
    assert_eq!(sample["blockages"][0]["case"], "timeout");
    assert_eq!(
        sample["relationships"][0]["bindings"][0]["read_ref"]["id"],
        "B1"
    );
    assert_eq!(sample["annotations"][0]["reason"], "unavailable_hold");
    assert_eq!(sample["coverage"], "partial");
}

#[test]
fn an_oversized_exact_routing_key_returns_the_typed_limit_not_unavailable() {
    let db = world();
    let valid = "x".repeat(1024);
    task(&db, &valid, None, false, OLDER);
    assert!(keys(&snapshot(&db, Visibility::OWNER)).contains_key(valid.as_str()));
    task(&db, &(valid + "x"), None, false, OLDER);
    let over = snapshot(&db, Visibility::OWNER);
    assert_eq!(over["kind"], "over_limit");
    assert!(over.get("tasks").is_none());
}

#[test]
fn facts_remain_on_one_deferred_snapshot_while_an_independent_writer_commits() {
    let dir = tempfile::tempdir().unwrap();
    let env = overlord_core::Env::empty();
    let path = dir.path().join("synthetic.db");
    let writer = Db::open(&path, &env).unwrap();
    init_workspace(
        &writer,
        KEY,
        "AtlasLead",
        OLDER,
        &WorkspaceFields::default(),
    )
    .unwrap();
    task(&writer, "read-before-close", None, false, OLDER);
    let reader = Db::open_read_only(&path, &env).unwrap();
    let bytes = read_snapshot(
        &reader,
        KEY,
        KEY_BYTES,
        || {
            // The workspace existence read has fixed the snapshot. No writer mutex or BEGIN IMMEDIATE blocks this commit.
            tickets::close(
                &writer,
                KEY,
                "read-before-close",
                "user",
                "invented close",
                NOW,
            )
            .unwrap();
            NOW
        },
        Visibility::OWNER,
    )
    .unwrap();
    let earlier: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(keys(&earlier).contains_key("read-before-close"));
    assert!(keys(&snapshot(&reader, Visibility::OWNER)).is_empty());
}

#[test]
fn exact_ticket_slug_and_direct_dependency_round_trip_tabs() {
    let db = world();
    let prerequisite = "tab\tbetween";
    task(&db, prerequisite, None, false, OLDER);
    task(&db, "waiting", None, false, OLDER);
    task_deps::declare(
        &db,
        KEY,
        "waiting",
        prerequisite,
        "invented gate",
        "Worker",
        OLDER,
    )
    .unwrap();
    let sample = snapshot(&db, Visibility::OWNER);
    let known = keys(&sample);
    assert_eq!(
        pairs(&sample, false),
        BTreeSet::from([(known[prerequisite], known["waiting"])])
    );
}

#[test]
fn an_unreadable_authorized_sample_is_not_empty_stale_or_over_limit() {
    let db = world();
    task(&db, "a", None, false, OLDER);
    let good = snapshot(&db, Visibility::OWNER);
    db.conn()
        .execute(
            "UPDATE subjects SET title=CAST(x'ff' AS TEXT) WHERE workspace=?1 AND slug='a'",
            [KEY],
        )
        .unwrap();
    assert!(matches!(
        read_snapshot(&db, KEY, KEY_BYTES, || NOW, Visibility::OWNER),
        Err(BuildError::Unavailable)
    ));
    db.conn()
        .execute(
            "UPDATE subjects SET title='Restored' WHERE workspace=?1 AND slug='a'",
            [KEY],
        )
        .unwrap();
    let fresh = snapshot(&db, Visibility::OWNER);
    assert_eq!(fresh["topology_revision"], good["topology_revision"]);
    assert_eq!(fresh["tasks"][0]["safe_title"], "Restored");
}
