//! The boot loop's `prompt-overrides` pass: every round, from the first one after the restore, the host alert of the
//! prompt overrides the parser refuses ([`super::store::unreadable`]): each one named with the refusal and its line, the
//! shipped default running in its place. The overrides are the host's, so the one alert ([`ALERT_KEY`]) shows on every
//! workspace's panel. It is rewritten as the set changes and cleared once every override reads again or is reverted;
//! `overlord prompt set|unset` keeps it at once, so a fix clears it without waiting for the round.

use overlord_core::Error;
use overlord_db::Db;

use super::store::{Unreadable, unreadable};
use crate::clip::clip_chars;
use crate::daemon::boot::Pass;
use crate::rpc::backend::BoxFuture;
use crate::store::host_alerts::{self, WHY_MAX};
use crate::swarm::Swarm;

/// The host alert of the unreadable prompt overrides.
pub const ALERT_KEY: &str = "prompt-overrides";

const LEAD: &str = "The shipped default runs in place of each until you fix the override or revert it to default (Settings → Roles for a part of a role's prompt, Task prompts or Voice for the others):";

/// The alert naming `list` as (`what`, `why`); none when it is empty. Each refusal is cut to its share of
/// [`WHY_MAX`], so the alert always fits and names every override; the why ends on the command that shows them.
pub fn unreadable_alert(list: &[Unreadable]) -> Option<(String, String)> {
    let (what, cmd) = match list {
        [] => return None,
        [one] => (
            format!("Prompt override unreadable: {}", one.title),
            format!("overlord prompt show --id {}", one.id),
        ),
        _ => (
            format!("{} prompt overrides unreadable", list.len()),
            "overlord prompt list".to_owned(),
        ),
    };
    let tail = format!(" Run `{cmd}` to read them.");
    let heads: Vec<(String, &str)> = list
        .iter()
        .map(|u| {
            (
                format!(" {} (`{}`): ", u.title, u.id),
                u.error.lines().next().unwrap_or_default(),
            )
        })
        .collect();
    // Each item is its head, its clipped refusal and a closing `;` or `.`.
    let fixed = LEAD.chars().count()
        + tail.chars().count()
        + heads
            .iter()
            .map(|(head, _)| head.chars().count() + 1)
            .sum::<usize>();
    let share = WHY_MAX.saturating_sub(fixed) / heads.len();
    let mut why = LEAD.to_owned();
    for (n, (head, error)) in heads.iter().enumerate() {
        why.push_str(head);
        why.push_str(&clip_chars(error, share));
        why.push(if n + 1 == heads.len() { '.' } else { ';' });
    }
    why.push_str(&tail);
    Some((what, why))
}

/// Hold the host alert at what the overrides now are.
pub fn keep_unreadable_alert(db: &Db, now: f64) -> Result<(), Error> {
    let want = unreadable_alert(&unreadable(db)?);
    host_alerts::keep(
        db,
        ALERT_KEY,
        want.as_ref()
            .map(|(what, why)| (what.as_str(), why.as_str())),
        now,
    )
}

/// The `prompt-overrides` pass.
#[derive(Debug, Default)]
pub struct PromptOverridesPass;

impl Pass for PromptOverridesPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move { keep_unreadable_alert(&s.db(), s.now()) })
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use overlord_db::{Db, testdb};
    use rusqlite::params;

    use super::{ALERT_KEY, keep_unreadable_alert, unreadable_alert};
    use crate::profile::Profile;
    use crate::prompts::store::Unreadable;
    use crate::prompts::{self, def};
    use crate::store::host_alerts::{self, HostAlert, WHY_MAX};
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use crate::swarm::launch::render_session_prompt;
    use crate::swarm::parts::{effective_doc, repo_part};
    use overlord_core::prompt_doc::PromptDoc;

    const KEY: &str = "/test/unreadable";
    const T0: f64 = 1_800_000_000.0;

    /// An override written as an older overlordd could: straight into the table, past `prompts::set`'s check.
    fn store_raw(db: &Db, id: &str, text: &str) {
        db.conn()
            .execute(
                "INSERT INTO prompt_overrides (id, text, default_sha, set_ts) VALUES (?, ?, 's', 0)
                 ON CONFLICT(id) DO UPDATE SET text=excluded.text",
                params![id, text],
            )
            .unwrap();
    }

    /// A common override whose rule carries a stray `</rule>` on its line 5.
    const STRAY_CLOSE: &str = "[[rule]]\nid = \"only\"\ntext = '''\nRead this.\n</rule>\n'''\n";

    fn alert(db: &Db, now: f64) -> Option<HostAlert> {
        host_alerts::get(db, ALERT_KEY, now).unwrap()
    }

    fn workspace(db: &Db) {
        init_workspace(db, KEY, "Ada", 0.0, &WorkspaceFields::default()).unwrap();
    }

    fn worker_prompt(db: &Db) -> String {
        render_session_prompt(db, KEY, "Agent", false, Some(Profile::Worker), None).unwrap()
    }

    #[test]
    fn a_corrupt_override_renders_the_default_and_raises_one_alert_that_a_revert_clears() {
        let db = testdb();
        workspace(&db);
        let clean = worker_prompt(&db);
        store_raw(&db, "common", STRAY_CLOSE);

        assert_eq!(
            worker_prompt(&db),
            clean,
            "the session reads the shipped default"
        );
        let state = prompts::state_of(&db, KEY, "common").unwrap();
        assert_eq!(
            state.text, STRAY_CLOSE,
            "Settings edits the override itself"
        );
        assert!(
            state
                .unreadable
                .as_deref()
                .is_some_and(|e| e.starts_with("line 5: ")),
            "{:?}",
            state.unreadable
        );

        keep_unreadable_alert(&db, T0).unwrap();
        keep_unreadable_alert(&db, T0 + 60.0).unwrap();
        let raised = alert(&db, T0 + 60.0).expect("raised");
        assert_eq!(raised.since, T0, "one episode, however many rounds");
        assert_eq!(raised.what, "Prompt override unreadable: Common prompt");
        assert!(
            raised.why.contains("Common prompt (`common`): line 5: "),
            "{}",
            raised.why
        );
        assert!(
            raised.why.contains("shipped default runs"),
            "{}",
            raised.why
        );
        assert!(
            raised
                .why
                .ends_with("Run `overlord prompt show --id common` to read them."),
            "{}",
            raised.why
        );

        prompts::set(&db, KEY, "common", def("common").unwrap().default, T0).unwrap();
        keep_unreadable_alert(&db, T0 + 120.0).unwrap();
        assert_eq!(
            alert(&db, T0 + 120.0),
            None,
            "a reverted override clears it"
        );
    }

    #[test]
    fn an_override_fixed_in_place_clears_the_alert_and_one_broken_again_raises_it_again() {
        let db = testdb();
        workspace(&db);
        store_raw(
            &db,
            "worker",
            "<example kind=\"pass\">a bare example line</example>\n",
        );
        keep_unreadable_alert(&db, T0).unwrap();
        assert!(alert(&db, T0).is_some());

        let fixed = format!("{}\n# kept as written\n", def("worker").unwrap().default);
        prompts::set(&db, KEY, "worker", &fixed, T0).unwrap();
        assert_eq!(
            effective_doc(&db, KEY, &repo_part("worker").unwrap()).unwrap(),
            PromptDoc::parse(&fixed).unwrap(),
            "the fixed text runs"
        );
        keep_unreadable_alert(&db, T0 + 60.0).unwrap();
        assert_eq!(alert(&db, T0 + 60.0), None);

        store_raw(&db, "merge", STRAY_CLOSE);
        keep_unreadable_alert(&db, T0 + 120.0).unwrap();
        let raised = alert(&db, T0 + 120.0).expect("raised again");
        assert_eq!(raised.what, "Prompt override unreadable: Merge procedure");
        assert_eq!(raised.since, T0 + 120.0, "a new episode");
    }

    #[test]
    fn a_readable_override_and_a_prose_prompt_raise_nothing() {
        let db = testdb();
        workspace(&db);
        store_raw(&db, "lead-personality", "</rule> is just prose here.");
        prompts::set(&db, KEY, "footprint-rank", "Short. Direct.", T0).unwrap();
        keep_unreadable_alert(&db, T0).unwrap();
        assert_eq!(prompts::store::unreadable(&db).unwrap(), vec![]);
        assert_eq!(alert(&db, T0), None);
    }

    #[test]
    fn an_alert_of_many_long_refusals_names_each_and_fits() {
        let long = "x".repeat(2 * WHY_MAX);
        let list: Vec<Unreadable> = prompts::DEFS
            .iter()
            .filter(|d| d.ruled)
            .map(|d| Unreadable {
                id: d.id,
                title: d.title,
                error: format!("line 1: {long}\nsecond line dropped"),
            })
            .collect();
        let (what, why) = unreadable_alert(&list).unwrap();
        assert_eq!(what, format!("{} prompt overrides unreadable", list.len()));
        assert!(why.chars().count() <= WHY_MAX, "{}", why.chars().count());
        for u in &list {
            assert!(
                why.contains(&format!("(`{}`): line 1: x", u.id)),
                "{}",
                u.id
            );
        }
        assert!(!why.contains("second line"));
        assert!(why.ends_with("Run `overlord prompt list` to read them."));
        assert!(unreadable_alert(&[]).is_none());
    }
}
