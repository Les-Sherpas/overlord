//! The boot loop's `prompt-overrides` pass: every round, from the first one after the restore, each workspace's one
//! Keep in mind note of the prompt overrides the parser refuses ([`super::store::unreadable`]), held at
//! [`Level::High`]: each one named with the refusal and its line, the shipped default running in its place. The note is
//! rewritten as the set changes and marked done once every override reads again or is reverted; `overlord prompt
//! set|unset` keeps it at once, so a fix clears it without waiting for the round.

use overlord_core::Error;
use overlord_core::json::slice_utf16;
use overlord_core::levels::Level;
use overlord_db::Db;

use super::store::{Unreadable, unreadable};
use crate::daemon::boot::Pass;
use crate::pins::{NOTE_MAX, PinInput, Store as Pins};
use crate::rpc::backend::BoxFuture;
use crate::store::workspaces::list_workspaces;
use crate::swarm::Swarm;

/// The one pin of a workspace's unreadable prompt overrides.
pub const PIN_SOURCE: &str = "prompt-overrides";

const LEAD: &str = "The shipped default runs in place of each until you fix the override or revert it to default (Settings → Roles for a part of a role's prompt, Task prompts or Voice for the others):";

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// `text` cut to `max` UTF-16 units, a closing `…` when cut.
fn clip(text: &str, max: usize) -> String {
    if units(text) <= max {
        return text.to_owned();
    }
    format!("{}…", slice_utf16(text, max.saturating_sub(1)))
}

/// The note naming `list`; none when it is empty. Each refusal is cut to its share of [`NOTE_MAX`], so the note always
/// fits and names every override.
pub fn unreadable_pin(list: &[Unreadable]) -> Option<PinInput> {
    let (title, cmd) = match list {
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
    let lines: Vec<(String, &str)> = list
        .iter()
        .map(|u| {
            (
                format!("- **{}** (`{}`): ", u.title, u.id),
                u.error.lines().next().unwrap_or_default(),
            )
        })
        .collect();
    let fixed = units(LEAD) + lines.iter().map(|(head, _)| units(head) + 1).sum::<usize>();
    let share = NOTE_MAX.saturating_sub(fixed) / lines.len();
    let mut text = LEAD.to_owned();
    for (head, error) in &lines {
        text.push('\n');
        text.push_str(head);
        text.push_str(&clip(error, share));
    }
    Some(PinInput {
        title,
        text,
        links: Vec::new(),
        cmd: Some(cmd),
        level: Level::High,
        until: None,
        expires_in: None,
        doc: None,
    })
}

/// Hold every workspace's note of the unreadable prompt overrides at what the overrides now are. The overrides are the
/// host's, so each workspace's note says the same.
pub fn keep_unreadable_pins(db: &Db, now: f64) -> Result<(), Error> {
    let want = unreadable_pin(&unreadable(db)?);
    for workspace in list_workspaces(db)? {
        Pins::new(db, &workspace.key).keep_source_pin(PIN_SOURCE, now, want.as_ref())?;
    }
    Ok(())
}

/// The `prompt-overrides` pass.
#[derive(Debug, Default)]
pub struct PromptOverridesPass;

impl Pass for PromptOverridesPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move { keep_unreadable_pins(&s.db(), s.now()) })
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
    use overlord_core::levels::Level;
    use overlord_db::{Db, testdb};
    use rusqlite::params;

    use super::{PIN_SOURCE, keep_unreadable_pins, unreadable_pin};
    use crate::pins::{NOTE_MAX, PinView, Store as Pins};
    use crate::profile::Profile;
    use crate::prompts::store::Unreadable;
    use crate::prompts::{self, def};
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use crate::swarm::launch::render_session_prompt;
    use crate::swarm::parts::{effective_doc, repo_part};
    use overlord_core::prompt_doc::PromptDoc;

    const KEY: &str = "/test/unreadable";
    const OTHER: &str = "/test/unreadable-too";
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

    fn open_notes(db: &Db, key: &str) -> Vec<PinView> {
        Pins::new(db, key)
            .list(false)
            .unwrap()
            .into_iter()
            .filter(|p| p.source.as_deref() == Some(PIN_SOURCE))
            .collect()
    }

    fn workspaces(db: &Db) {
        for key in [KEY, OTHER] {
            init_workspace(db, key, "Ada", 0.0, &WorkspaceFields::default()).unwrap();
        }
    }

    fn worker_prompt(db: &Db) -> String {
        render_session_prompt(db, KEY, "Agent", false, Some(Profile::Worker), None).unwrap()
    }

    #[test]
    fn a_corrupt_override_renders_the_default_and_raises_one_note_that_a_fix_clears() {
        let db = testdb();
        workspaces(&db);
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

        keep_unreadable_pins(&db, T0).unwrap();
        keep_unreadable_pins(&db, T0 + 60.0).unwrap();
        for key in [KEY, OTHER] {
            let notes = open_notes(&db, key);
            assert_eq!(notes.len(), 1, "{key}: one note, however many rounds");
            let note = &notes[0];
            assert_eq!(note.level, Level::High);
            assert_eq!(note.title, "Prompt override unreadable: Common prompt");
            assert!(
                note.text.contains("**Common prompt** (`common`): line 5: "),
                "{}",
                note.text
            );
            assert!(note.text.contains("shipped default runs"), "{}", note.text);
        }

        prompts::set(&db, KEY, "common", def("common").unwrap().default, T0).unwrap();
        keep_unreadable_pins(&db, T0 + 120.0).unwrap();
        for key in [KEY, OTHER] {
            assert_eq!(
                open_notes(&db, key).len(),
                0,
                "{key}: a reverted override clears its note"
            );
        }
    }

    #[test]
    fn an_override_fixed_in_place_clears_the_note_and_one_broken_again_raises_it_again() {
        let db = testdb();
        workspaces(&db);
        store_raw(
            &db,
            "worker",
            "<example kind=\"pass\">a bare example line</example>\n",
        );
        keep_unreadable_pins(&db, T0).unwrap();
        assert_eq!(open_notes(&db, KEY).len(), 1);

        let fixed = format!("{}\n# kept as written\n", def("worker").unwrap().default);
        prompts::set(&db, KEY, "worker", &fixed, T0).unwrap();
        assert_eq!(
            effective_doc(&db, KEY, &repo_part("worker").unwrap()).unwrap(),
            PromptDoc::parse(&fixed).unwrap(),
            "the fixed text runs"
        );
        keep_unreadable_pins(&db, T0 + 60.0).unwrap();
        assert_eq!(open_notes(&db, KEY).len(), 0);

        store_raw(&db, "merge", STRAY_CLOSE);
        keep_unreadable_pins(&db, T0 + 120.0).unwrap();
        let notes = open_notes(&db, KEY);
        assert_eq!(notes.len(), 1);
        assert_eq!(
            notes[0].title,
            "Prompt override unreadable: Merge procedure"
        );
    }

    #[test]
    fn a_readable_override_and_a_prose_prompt_raise_nothing() {
        let db = testdb();
        workspaces(&db);
        store_raw(&db, "lead-personality", "</rule> is just prose here.");
        prompts::set(&db, KEY, "footprint-rank", "Short. Direct.", T0).unwrap();
        keep_unreadable_pins(&db, T0).unwrap();
        assert_eq!(prompts::store::unreadable(&db).unwrap(), vec![]);
        assert_eq!(open_notes(&db, KEY).len(), 0);
    }

    #[test]
    fn a_note_of_many_long_refusals_names_each_and_fits() {
        let long = "x".repeat(2 * NOTE_MAX);
        let list: Vec<Unreadable> = prompts::DEFS
            .iter()
            .filter(|d| d.ruled)
            .map(|d| Unreadable {
                id: d.id,
                title: d.title,
                error: format!("line 1: {long}\nsecond line dropped"),
            })
            .collect();
        let pin = unreadable_pin(&list).unwrap();
        assert_eq!(
            pin.title,
            format!("{} prompt overrides unreadable", list.len())
        );
        assert!(
            pin.text.encode_utf16().count() <= NOTE_MAX,
            "{}",
            pin.text.len()
        );
        for u in &list {
            assert!(
                pin.text.contains(&format!("(`{}`): line 1: x", u.id)),
                "{}",
                u.id
            );
        }
        assert!(!pin.text.contains("second line"));
        assert!(unreadable_pin(&[]).is_none());
    }
}
