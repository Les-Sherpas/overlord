//! A node that did not move to the central's release: the central tells the host workspace's main session, once per
//! node, target release and failure detail its links heard of ([`Links::take_upgrade_failures`]).

use overlord_core::Error;

use super::link::{Links, UpgradeFailure};
use crate::notice::OVERLORD;

/// The notice that tells the main session a node did not move to the central's release.
fn upgrade_failure_notice(failure: &UpgradeFailure) -> (String, String) {
    let upgrade = &failure.upgrade;
    let subject = format!("node {} did not move to {}", failure.name, upgrade.version);
    let body = format!(
        "It runs {} still and takes no session until it moves: {}\n\nIt tries again on its next connection to the central, or on the central's next release. `overlord node list` shows its state.",
        failure.running.as_deref().unwrap_or("its own release"),
        upgrade.detail.as_deref().unwrap_or("no detail"),
    );
    (subject, body)
}

/// Tell the host workspace's main session each failed move `links` heard of since the last pass.
pub(super) async fn tell_upgrade_failures(
    links: &Links,
    s: &crate::swarm::Swarm,
) -> Result<(), Error> {
    let failures = links.take_upgrade_failures();
    if failures.is_empty() {
        return Ok(());
    }
    let key = {
        let db = crate::locks::lock(&s.db);
        crate::store::workspaces::host_workspace(&db, &s.env, "OVERLORD_UPGRADE_WORKSPACE")?
    };
    if key.is_empty() {
        return Ok(());
    }
    for failure in &failures {
        let (subject, body) = upgrade_failure_notice(failure);
        let notice = crate::notice::Notice {
            tag: "node",
            subject: &subject,
            from: OVERLORD,
            body: &body,
        };
        if let Err(e) = crate::notice::tell_main(s.notify.as_ref(), &s.db, &key, &notice).await {
            tracing::warn!(
                "nodes: {subject}: the main session was not told: {}",
                e.message()
            );
        }
    }
    Ok(())
}
