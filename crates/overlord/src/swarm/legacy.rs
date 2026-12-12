//! What a release with scout and triager sessions left behind: their `sessions` rows (profile `scout`, `triager`).
//! overlordd retires them at boot, before the restore could start them as bare sessions: the profile words are read
//! as raw SQL, since no `Profile` names them any more.

use overlord_core::Error;

use super::Swarm;
use super::sessions_life::retire_home;

/// A legacy row: workspace, name, profile word, pane, brief.
type Row = (String, String, String, Option<String>, Option<String>);

/// Retire every legacy scout and triager row: close its home, delete its brief
/// (`retire_home`), then `forget` its pane in the hosting, whatever the close did (a stop that failed, or a step before
/// it, leaves the hosted entry that the boot's resume would relaunch), then delete the row. A step that fails is logged
/// and the row still goes: a row left would come back as a bare session. Answers `"<workspace> <name>"` per row
/// deleted; none on a second run.
pub async fn retire_legacy_roles(
    s: &Swarm,
    forget: &(dyn Fn(&str) + Send + Sync),
) -> Result<Vec<String>, Error> {
    let rows: Vec<Row> = {
        let db = s.db();
        let mut stmt = db.conn().prepare(
            "SELECT workspace, name, profile, pane, brief FROM sessions
              WHERE profile IN ('scout', 'triager') ORDER BY workspace, name",
        )?;
        stmt.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<rusqlite::Result<_>>()?
    };
    let mut retired = Vec::new();
    for (key, name, profile, pane, brief) in rows {
        match retire_home(s, &key, pane.as_deref(), brief.as_deref()).await {
            Ok(steps) => tracing::info!(
                "overlordd: retired the legacy {profile} {name} of {key}: {}",
                serde_json::Value::Object(steps)
            ),
            Err(e) => tracing::warn!(
                "overlordd: the legacy {profile} {name} of {key} retired in part: {}",
                e.message()
            ),
        }
        if let Some(pane) = pane.as_deref().filter(|p| !p.is_empty()) {
            forget(pane);
        }
        let deleted = s.db().conn().execute(
            "DELETE FROM sessions WHERE workspace=? AND name=?",
            [&key, &name],
        );
        match deleted {
            Ok(_) => retired.push(format!("{key} {name}")),
            Err(e) => tracing::warn!(
                "overlordd: the legacy {profile} {name} of {key}: its row not deleted: {e}"
            ),
        }
    }
    Ok(retired)
}
