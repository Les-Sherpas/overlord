//! `config get`'s Prompts section: one row per default system prompt (`crate::prompts`). The row's `value` is the text
//! that runs, its `default` the shipped text, so the page's changed dot and reset work as on any row; an edit is written
//! by `overlord prompt set`, its reset by `overlord prompt unset`.

use overlord_core::Error;
use overlord_db::Db;

use super::row::{Applies, Control, PromptInfo, PromptKind, PromptPlaceholder, Section, Setting};
use crate::profile::Profile;
use crate::prompts::{self, Kind, Reach, Reader};
use crate::vocab::{Say, Vocabulary, vocabulary, word};

fn argv(words: &[&str]) -> Vec<String> {
    words.iter().map(|w| (*w).to_owned()).collect()
}

/// The row id of a prompt.
pub fn row_id(id: &str) -> String {
    format!("prompt.{id}")
}

/// `a`, `a and b`, `a, b and c`.
fn and_list(items: &[String]) -> String {
    match items.split_last() {
        None => String::new(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

/// A kind of reader as the note names it: the one session a workspace has of it, else every session of it.
fn reader_word(vocab: &Vocabulary, profile: Profile) -> String {
    if profile.is_ticket_session() || profile.instance().is_some() {
        word(vocab, profile.term(), Say::MANY)
    } else {
        format!("the {}", word(vocab, profile.term(), Say::ONE))
    }
}

/// Who reads a prompt, one sentence per place it holds in their prompt files: `Read first by the main session and
/// sessions.`, `Read by reviewers and the orchestrator, after the Common prompt.`
fn readers_note(vocab: &Vocabulary, readers: &[Reader]) -> String {
    let mut groups: Vec<(&[String], Vec<String>)> = Vec::new();
    for r in readers {
        let name = reader_word(vocab, r.profile);
        match groups
            .iter_mut()
            .find(|(after, _)| *after == r.after.as_slice())
        {
            Some((_, names)) => names.push(name),
            None => groups.push((&r.after, vec![name])),
        }
    }
    let mut sentences = Vec::new();
    for (after, names) in groups {
        let who = and_list(&names);
        sentences.push(if after.is_empty() {
            format!("Read first by {who}.")
        } else {
            let titles: Vec<String> = after.iter().map(|t| format!("the {t}")).collect();
            format!("Read by {who}, after {}.", and_list(&titles))
        });
    }
    sentences.join(" ")
}

pub fn prompt_rows(db: &Db, key: &str) -> Result<Vec<Setting>, Error> {
    let vocab = vocabulary(db, key)?;
    prompts::list(db, key)?
        .into_iter()
        .map(|p| {
            let id = row_id(&p.id);
            let reach = match p.reach {
                Reach::Live => "Read at each use: the next one runs it.".to_owned(),
                Reach::Briefs => format!(
                    "{} Saving rewrites their prompts at once (`overlord reinject`) and tells each running one to re-read it, an idle {} at its next dispatch.",
                    readers_note(&vocab, &prompts::readers(db, key, &p.id)?),
                    word(&vocab, Profile::Worker.term(), Say::ONE),
                ),
            };
            // A template that requires none (the Lead Personality) says nothing of placeholders it must keep.
            let template = match (p.kind, p.required.is_empty()) {
                (Kind::Template, true) => " A template: its placeholders are filled in at each start.",
                (Kind::Template, false) => " A template: keep its required placeholders.",
                (Kind::Text, _) => "",
            };
            Ok(Setting {
                default: Some(p.default.clone()),
                note: format!("{}{template} {reach}", p.summary),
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
                source: if p.reach == Reach::Briefs {
                    "overlord.db (part_blocks, part_rules: this workspace's layer); the default ships in the binary"
                } else {
                    "overlord.db (prompt_overrides); the default ships in the binary"
                }
                .to_owned(),
                unset: Some(argv(&["prompt", "unset", "--project", key, "--id", &p.id])),
                value: Some(p.text),
                ..Setting::new(
                    &id,
                    Section::Prompts,
                    &p.title,
                    Applies::Live,
                    Control::Prompt,
                )
            })
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use overlord_db::testdb;

    use super::prompt_rows;
    use crate::profile::Profile;
    use crate::prompts::readers;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use crate::swarm::launch::render_session_prompt;

    const KEY: &str = "/w";

    fn note(rows: &[crate::config::row::Setting], id: &str) -> String {
        rows.iter()
            .find(|r| r.id == format!("prompt.{id}"))
            .unwrap_or_else(|| panic!("no row prompt.{id}"))
            .note
            .clone()
    }

    /// Who reads the Common prompt and the Merge procedure is what each kind of session's prompt file holds.
    #[test]
    fn the_readers_are_the_sessions_whose_prompt_file_holds_the_prompt() {
        let db = testdb();
        init_workspace(&db, KEY, "Ada", 0.0, &WorkspaceFields::default()).unwrap();
        for profile in Profile::ALL {
            let text = render_session_prompt(
                &db,
                KEY,
                "Sam",
                profile == Profile::Lead,
                Some(profile),
                None,
            )
            .unwrap();
            for (id, tag) in [
                ("common", "<rule id=\"session\">"),
                ("merge", "<rule id=\"slot-roles\">"),
            ] {
                assert_eq!(
                    readers(&db, KEY, id)
                        .unwrap()
                        .iter()
                        .any(|r| r.profile == profile),
                    text.contains(tag),
                    "{profile} and the {id} prompt"
                );
            }
        }
    }

    #[test]
    fn each_prompt_note_names_its_readers_and_what_they_read_before_it() {
        let db = testdb();
        init_workspace(&db, KEY, "Ada", 0.0, &WorkspaceFields::default()).unwrap();
        let rows = prompt_rows(&db, KEY).unwrap();
        for (id, readers) in [
            (
                "common",
                "Read first by the main session, sessions, documentalists, reviewers, the orchestrator and the sweeper.",
            ),
            (
                "delivery-basics",
                "Read by sessions, reviewers and the orchestrator, after the Common prompt, the Merge procedure and the Peers.",
            ),
            (
                "merge",
                "Read by sessions, reviewers, the orchestrator and the sweeper, after the Common prompt.",
            ),
            (
                "orchestrator",
                "Read by the orchestrator, after the Common prompt, the Merge procedure, the Peers and the Delivery basics.",
            ),
            (
                "documentalist",
                "Read by documentalists, after the Common prompt and the Peers.",
            ),
            (
                "lead-personality",
                "Read by the main session, after the Common prompt, the Delegate to omp and the Lead System.",
            ),
        ] {
            let note = note(&rows, id);
            assert!(note.contains(readers), "{id}: {note}");
            assert!(
                note.contains("tells each running one to re-read it"),
                "{id}: {note}"
            );
        }
        assert!(note(&rows, "voice").ends_with("Read at each use: the next one runs it."));
    }

    #[test]
    fn an_override_the_parser_refuses_warns_with_its_refusal_and_keeps_its_text_to_fix() {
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
        assert_eq!(row.value.as_deref(), Some(broken));
        let other = rows.iter().find(|r| r.id == "prompt.merge").unwrap();
        assert_eq!(other.warning, None);
    }
}
