#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

//! The per-node `nodes.exec.<node>` rows against an in-process fake node: the mode it reports, a write that asks the
//! node, an unset back to `approve`, what the row says while a change waits on the node's user or after the node kept
//! its mode, and that the rows are the user's to change.

use std::sync::{Arc, Mutex};

use overlord_core::Env;
use overlord_db::{Db, testdb};
use overlord_node_proto::{ExecMode, ExecModeResultBody};

use super::{NodeExecSettings, ROW_PREFIX, row};
use crate::config::row::Control;
use crate::config::settings::SlotSource as _;
use crate::config::{Setting, user_decides};
use crate::node::link::ExecModeAsk;
use crate::rpc::remote::fake_node::{FakeNode, link_fake_node, until};
use crate::vocab::Vocabulary;

const KEY: &str = "/test/workspace";
const LAPTOP: &str = "loup-laptop";

fn rows(slot: &NodeExecSettings, db: &Mutex<Db>) -> Vec<Setting> {
    slot.rows(
        &db.lock().unwrap(),
        &Env::empty(),
        KEY,
        &Vocabulary::default(),
    )
    .unwrap()
}

/// A write of `value` to `id` through the slot, as `config set` runs it: off the async workers.
async fn write(slot: &Arc<NodeExecSettings>, db: &Arc<Mutex<Db>>, id: &str, value: &str) {
    let (slot, db, id, value) = (
        Arc::clone(slot),
        Arc::clone(db),
        id.to_owned(),
        value.to_owned(),
    );
    tokio::task::spawn_blocking(move || {
        let db = db.lock().unwrap();
        let write = slot
            .writer(&db, &Env::empty(), KEY, &id, &value)
            .unwrap()
            .expect("the slot writes its own ids");
        write(&db, 0.0).unwrap();
    })
    .await
    .unwrap();
}

async fn laptop() -> (FakeNode, Arc<NodeExecSettings>, Arc<Mutex<Db>>) {
    let db = Arc::new(Mutex::new(testdb()));
    let node = link_fake_node(Arc::clone(&db), LAPTOP, &[]).await;
    let slot = Arc::new(NodeExecSettings {
        links: Arc::clone(&node.links),
    });
    (node, slot, db)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_s_row_shows_its_mode_and_config_set_asks_the_node_for_another() {
    let (node, slot, db) = laptop().await;
    let id = format!("{ROW_PREFIX}{LAPTOP}");
    let shown = rows(&slot, &db);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0].id, id);
    assert_eq!(shown[0].value.as_deref(), Some("approve"));
    assert_eq!(shown[0].default.as_deref(), Some("approve"));
    assert_eq!(
        shown[0].control,
        Control::Enum {
            values: vec!["approve".into(), "unattended".into(), "off".into()]
        }
    );
    assert!(
        shown[0].note.contains("always ask for Touch ID"),
        "{}",
        shown[0].note
    );
    assert_eq!(shown[0].warning, None);

    write(&slot, &db, &id, "unattended").await;
    assert_eq!(*node.exec_mode.lock().unwrap(), ExecMode::Unattended);
    let shown = rows(&slot, &db);
    assert_eq!(shown[0].value.as_deref(), Some("unattended"));
    assert_eq!(shown[0].warning, None, "the node took it");

    let unset = tokio::task::spawn_blocking({
        let (slot, db, row) = (Arc::clone(&slot), Arc::clone(&db), shown[0].clone());
        move || {
            slot.unset(&db.lock().unwrap(), &Env::empty(), KEY, &row)
                .unwrap()
        }
    })
    .await
    .unwrap();
    assert!(unset);
    assert_eq!(*node.exec_mode.lock().unwrap(), ExecMode::Approve);
    let links = Arc::clone(&node.links);
    until(|| links.node_named(LAPTOP).unwrap().exec_mode() == Some(ExecMode::Approve)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_value_that_is_no_mode_or_an_id_of_no_node_is_not_written() {
    let (node, slot, db) = laptop().await;
    let guard = db.lock().unwrap();
    let refused = slot
        .writer(
            &guard,
            &Env::empty(),
            KEY,
            &format!("{ROW_PREFIX}{LAPTOP}"),
            "always",
        )
        .err()
        .expect("an unknown mode is refused");
    assert!(
        refused
            .message()
            .contains("one of approve, unattended, off, not 'always'"),
        "{refused:?}"
    );
    for id in [
        "nodes.exec.elsewhere",
        "nodes.exec",
        "processes.run-seconds",
    ] {
        assert!(
            slot.writer(&guard, &Env::empty(), KEY, id, "off")
                .unwrap()
                .is_none(),
            "{id} is not this slot's"
        );
    }
    drop(guard);
    assert_eq!(*node.exec_mode.lock().unwrap(), ExecMode::Approve);
}

#[test]
fn the_row_says_when_a_change_waits_on_the_node_s_user_or_the_node_kept_its_mode() {
    let asked = |outcome| ExecModeAsk {
        mode: ExecMode::Unattended,
        outcome,
    };
    let warning = |online, ask: Option<&ExecModeAsk>| {
        row(KEY, LAPTOP, ExecMode::Approve, online, ask)
            .warning
            .unwrap_or_default()
    };
    assert!(
        warning(true, Some(&asked(None))).contains("applies once its user approves it there"),
        "{}",
        warning(true, Some(&asked(None)))
    );
    let kept = asked(Some(Ok(ExecModeResultBody {
        request: "m1".to_owned(),
        mode: ExecMode::Approve,
        not_set: Some(
            "the user denied this change on the node: nodes.exec stays approve".to_owned(),
        ),
    })));
    assert_eq!(
        warning(true, Some(&kept)),
        "loup-laptop kept approve: the user denied this change on the node: nodes.exec stays approve"
    );
    assert!(warning(false, None).contains("offline"));
    let done = ExecModeAsk {
        mode: ExecMode::Approve,
        outcome: None,
    };
    assert_eq!(
        warning(true, Some(&done)),
        "",
        "the node holds what was asked"
    );
}

#[test]
fn what_a_node_runs_unattended_is_the_user_s_to_decide() {
    assert!(user_decides("nodes.exec.loup-laptop"));
}
