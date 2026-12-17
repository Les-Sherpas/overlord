//! `config get`'s prompt rows, all in the Roles section: one row per default prompt read at each use (`crate::prompts`,
//! `Reach::Live`), the Voice under its own heading and the one-shot task prompts under Task prompts. The row's `value` is the text that runs,
//! its `default` the shipped text, so the page's changed dot and reset work as on any row; an edit is written by
//! `overlord prompt set`, its reset by `overlord prompt unset`. The prompts a role's sessions read (`Reach::Briefs`)
//! are parts of the roles' stacks, which Settings → Roles edits through `/api/roles` and `/api/parts`: they have a row
//! here, under Overrides to fix, only while they carry an override the parser refuses (left by migration 87), so it can
//! be read and fixed or reverted.

use overlord_core::Error;
use overlord_db::Db;

use super::row::{Applies, Control, PromptInfo, PromptKind, PromptPlaceholder, Section, Setting};
use crate::prompts::{self, Kind, Reach};

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// The row id of a prompt.
pub fn row_id(id: &str) -> String {
    format!("prompt.{id}")
}

/// The Roles heading of the Voice's row.
pub const VOICE_PART: &str = "Voice";
/// The Roles heading of the one-shot prompts no session reads, Overlord's and Vigie's.
pub const TASK_PROMPTS_PART: &str = "Task prompts";
/// The Roles heading of a role part's override the parser refuses.
pub const OVERRIDES_PART: &str = "Overrides to fix";

/// The heading a prompt's row sits under in Roles: the Voice its own, every other prompt read at each use Task prompts,
/// a part of the roles' stacks Overrides to fix.
fn part_of(prompt: &prompts::PromptState) -> &'static str {
    match prompt.reach {
        Reach::Briefs => OVERRIDES_PART,
        Reach::Live if prompt.id == prompts::voice::PROMPT_ID => VOICE_PART,
        Reach::Live => TASK_PROMPTS_PART,
    }
}

pub fn prompt_rows(db: &Db, key: &str) -> Result<Vec<Setting>, Error> {
    prompts::list(db, key)?
        .into_iter()
        .filter(|p| p.reach == Reach::Live || p.unreadable.is_some())
        .map(|p| {
            let id = row_id(&p.id);
            // What uses it and when leads the note: the sentence a phone shows first.
            let used_by = match prompts::def(&p.id)?.used_by {
                "" => String::new(),
                used_by => format!("{used_by} "),
            };
            let reach = match p.reach {
                Reach::Live => "Read at each use: the next one runs it.",
                Reach::Briefs => {
                    "A part of the roles' prompts, edited under Roles; this row stays until the override it carried over is fixed or reverted."
                }
            };
            // A template that requires none says nothing of placeholders it must keep.
            let template = match (p.kind, p.required.is_empty()) {
                (Kind::Template, true) => " A template: its placeholders are filled in at each start.",
                (Kind::Template, false) => " A template: keep its required placeholders.",
                (Kind::Text, _) => "",
            };
            Ok(Setting {
                default: Some(p.default.clone()),
                note: format!("{used_by}{}{template} {reach}", p.summary),
                // An override the parser refuses says so first: the default runs in its place. The settings row schema is
                // Vigie's too (`tests::vigie_contract`), so the refusal travels in `warning`, not a field of its own.
                warning: match (&p.unreadable, p.default_changed) {
                    (Some(refusal), _) => Some(format!(
                        "this override does not parse ({refusal}): the shipped default runs until you fix it or revert it"
                    )),
                    (None, true) => Some(
                        "the shipped default changed since this override was written: compare them, then save again or revert"
                            .to_owned(),
                    ),
                    (None, false) => None,
                },
                prompt: Some(PromptInfo {
                    overridden: p.state == prompts::State::Overridden,
                    default_changed: p.default_changed,
                    kind: if p.kind == Kind::Template {
                        PromptKind::Template
                    } else {
                        PromptKind::Text
                    },
                    placeholders: p
                        .placeholders
                        .iter()
                        .map(|h| PromptPlaceholder {
                            name: h.name.clone(),
                            what: h.what.clone(),
                        })
                        .collect(),
                    words: p.words.clone(),
                    required: p.required.clone(),
                    set_ts: p.set_ts,
                }),
                set: Some(argv(&[
                    "prompt",
                    "set",
                    "--project",
                    key,
                    "--id",
                    &p.id,
                    &format!("--text={}", super::row::VALUE),
                ])),
                part: Some(part_of(&p).to_owned()),
                source: "overlord.db (prompt_overrides); the default ships in the binary".to_owned(),
                unset: Some(argv(&["prompt", "unset", "--project", key, "--id", &p.id])),
                value: Some(p.text),
                ..Setting::new(&id, Section::Roles, &p.title, Applies::Live, Control::Prompt)
            })
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use overlord_db::testdb;

    use super::prompt_rows;
    use crate::config::row::Section;
    use crate::prompts;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    const KEY: &str = "/w";

    #[test]
    fn the_voice_has_its_own_heading_in_roles_and_the_other_prompts_read_at_each_use_are_task_prompts()
     {
        let db = testdb();
        init_workspace(&db, KEY, "Ada", 0.0, &WorkspaceFields::default()).unwrap();
        let rows = prompt_rows(&db, KEY).unwrap();
        let placed: Vec<(&str, Section, Option<&str>)> = rows
            .iter()
            .map(|r| (r.id.as_str(), r.section, r.part.as_deref()))
            .collect();
        assert_eq!(
            placed,
            [
                ("prompt.voice", Section::Roles, Some("Voice")),
                (
                    "prompt.footprint-rank",
                    Section::Roles,
                    Some("Task prompts")
                ),
                ("prompt.watcher-state", Section::Roles, Some("Task prompts")),
                ("prompt.chat-titles", Section::Roles, Some("Task prompts")),
            ]
        );
        for row in &rows {
            assert!(
                row.note
                    .ends_with("Read at each use: the next one runs it."),
                "{}: {}",
                row.id,
                row.note
            );
        }
    }

    #[test]
    fn each_row_s_note_opens_with_what_uses_the_prompt_and_when() {
        let db = testdb();
        init_workspace(&db, KEY, "Ada", 0.0, &WorkspaceFields::default()).unwrap();
        for row in prompt_rows(&db, KEY).unwrap() {
            let id = row.id.strip_prefix("prompt.").unwrap();
            let used_by = prompts::def(id).unwrap().used_by;
            assert!(!used_by.is_empty(), "{id} says nothing of what uses it");
            assert!(
                row.note.starts_with(&format!("{used_by} ")),
                "{id}: {}",
                row.note
            );
        }
    }

    #[test]
    fn a_role_part_whose_override_the_parser_refuses_keeps_a_row_with_its_refusal_and_text() {
        let db = testdb();
        init_workspace(&db, KEY, "Ada", 0.0, &WorkspaceFields::default()).unwrap();
        let broken = "[[rule]]\nid = \"only\"\ntext = '''\nRead this.\n</rule>\n'''\n";
        db.conn()
            .execute(
                "INSERT INTO prompt_overrides (id, text, default_sha, set_ts) VALUES ('common', ?, 'stale', 0)",
                [broken],
            )
            .unwrap();
        let rows = prompt_rows(&db, KEY).unwrap();
        let row = rows.iter().find(|r| r.id == "prompt.common").unwrap();
        let warning = row.warning.as_deref().unwrap();
        assert!(
            warning.starts_with("this override does not parse (line 5: rule `only` holds"),
            "{warning}"
        );
        assert!(warning.ends_with("the shipped default runs until you fix it or revert it"));
        assert_eq!(
            (row.section, row.part.as_deref()),
            (Section::Roles, Some("Overrides to fix"))
        );
        assert!(row.note.contains("edited under Roles"), "{}", row.note);
        assert!(
            row.note.starts_with("Who the session is"),
            "a part of the roles' stacks has no used-by line: {}",
            row.note
        );
        assert_eq!(row.value.as_deref(), Some(broken));
        assert!(!rows.iter().any(|r| r.id == "prompt.merge"));
    }
}
