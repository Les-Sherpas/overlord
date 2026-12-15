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

use overlord_db::{Db, testdb};
use overlord_node_proto::{ExecMode, ExecModeResultBody};

use super::{ROW_PREFIX, row, rows, set, unset};
use crate::config::row::Control;
use crate::config::user_decides;
use crate::node::link::ExecModeAsk;
use crate::rpc::remote::fake_node::{FakeNode, link_fake_node, until};

const KEY: &str = "/test/workspace";
const LAPTOP: &str = "loup-laptop";

async fn laptop() -> (FakeNode, Arc<Mutex<Db>>) {
    let db = Arc::new(Mutex::new(testdb()));
    let node = link_fake_node(Arc::clone(&db), LAPTOP, &[]).await;
    (node, db)
}

/// `config set` of `id` as overlordd runs it: off the async workers, which the node's answer needs.
async fn write(
    node: &FakeNode,
    db: &Arc<Mutex<Db>>,
    id: &str,
    value: Option<&str>,
) -> Result<Option<crate::config::Setting>, overlord_core::Error> {
    let (links, db, id, value) = (
        Arc::clone(&node.links),
        Arc::clone(db),
        id.to_owned(),
        value.map(str::to_owned),
    );
    tokio::task::spawn_blocking(move || {
        let db = db.lock().unwrap();
        match value {
            Some(value) => set(&links, &db, KEY, &id, &value),
            None => unset(&links, &db, KEY, &id),
        }
    })
    .await
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_s_row_shows_its_mode_and_config_set_asks_the_node_for_another() {
    let (node, db) = laptop().await;
    let id = format!("{ROW_PREFIX}{LAPTOP}");
    let shown = rows(&node.links, &db.lock().unwrap(), KEY).unwrap();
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

    let written = write(&node, &db, &id, Some("unattended"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(*node.exec_mode.lock().unwrap(), ExecMode::Unattended);
    assert_eq!(written.value.as_deref(), Some("unattended"));
    assert_eq!(written.warning, None, "the node took it");

    let back = write(&node, &db, &id, None).await.unwrap().unwrap();
    assert_eq!(*node.exec_mode.lock().unwrap(), ExecMode::Approve);
    assert_eq!(back.value.as_deref(), Some("approve"));
    let links = Arc::clone(&node.links);
    until(|| links.node_named(LAPTOP).unwrap().exec_mode() == Some(ExecMode::Approve)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_value_that_is_no_mode_or_an_id_of_no_node_is_not_written() {
    let (node, db) = laptop().await;
    let refused = write(&node, &db, &format!("{ROW_PREFIX}{LAPTOP}"), Some("always"))
        .await
        .expect_err("an unknown mode is refused");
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
            write(&node, &db, id, Some("off")).await.unwrap().is_none(),
            "{id} is not a node's row"
        );
    }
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
