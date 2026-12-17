//! The session rules a workspace writes over the worker's part (`overlord rule set`): its own text over
//! one rule of the repo's template, or a rule the template lacks. Each is a row of the workspace's layer over the
//! worker part (`swarm::parts`): the binary's template stays the source, and a row is a named delta `overlord rule list`
//! shows until a pull request folds it into the template and clears it.
//!
//! Under the light ticket model the session rules are the brief's alone: no session holds a pipeline role, so the role
//! prompts' rules (`delivery.*`, `builder.*`, …) are not the repo's, and the special roles' briefs carry no rule ids.
//! The Coordinator role is gone too (its vocabulary terms with it): a rule renders, and is checked, with
//! `coordinators` off only, where TS checked both ways.

use std::collections::BTreeMap;

use overlord_core::Error;
use overlord_core::prompt_doc::{has_tag_line, is_rule_id};
use overlord_core::prompt_layer::{Origin, Place, RuleLayer, apply, shipped_place};
use overlord_core::template::{Values, render};
use overlord_db::Db;

use crate::profile::Profile;
use crate::swarm::brief::{PromptFields, prompt_values};
use crate::swarm::parts::{Part, effective_doc, load_layer, repo_part, save_layer};
use crate::swarm::rules::{Amendment, rule_hash};
use crate::swarm::stack::{PartChange, check_part_change};
use crate::vocab::vocabulary;

/// One rule as the repo's template writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRule {
    pub file: String,
    pub body: String,
}

/// The file a repo rule, and an added one, lives in.
pub const BRIEF_FILE: &str = "worker.toml";

/// The part whose rules the workspace amends: the worker's (Settings → Roles → Worker).
pub const RULES_PROMPT: &str = "worker";

fn worker_part() -> Result<Part, Error> {
    repo_part(RULES_PROMPT).ok_or_else(|| Error::internal("the worker part is not shipped"))
}

/// Every rule a session can read, as the binary's template writes it: each rule's text, placeholders unrendered, its
/// examples left out.
pub fn repo_rules() -> Result<BTreeMap<String, RepoRule>, Error> {
    Ok(worker_part()?
        .shipped_doc()?
        .rules
        .into_iter()
        .map(|r| {
            (
                r.id,
                RepoRule {
                    file: BRIEF_FILE.to_owned(),
                    body: r.body,
                },
            )
        })
        .collect())
}

/// What a rule is rendered with in this workspace: the brief's values, the Coordinator role off, its session a stand-in
/// named `Session` and its main session `Lead`.
pub fn rule_values(db: &Db, key: &str) -> Result<Values, Error> {
    let vocab = vocabulary(db, key)?;
    Ok(prompt_values(&PromptFields {
        key,
        name: "Agent",
        main: "Lead",
        workspace_label: None,
        vocab: &vocab,
        profile: Profile::Worker,
        instance: None,
    }))
}

/// Each rule this workspace wrote the text of in the worker part, by id.
pub fn amendments(db: &Db, key: &str) -> Result<Vec<Amendment>, Error> {
    Ok(load_layer(db, key, RULES_PROMPT)?
        .rules
        .into_iter()
        .filter_map(|r| {
            Some(Amendment {
                added: r.origin == Origin::Workspace,
                base_hash: r.base_hash,
                set_ts: r.set_ts,
                told_hash: r.told_hash,
                text: r.text?,
                id: r.id,
            })
        })
        .collect())
}

/// One rule of the brief as this workspace has it: the repo's, amended here, or added here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleState {
    pub id: String,
    /// The file the rule lives in: the repo rule's, [`BRIEF_FILE`] for an added one.
    pub file: String,
    /// The repo's template of the rule; `None` for a rule this workspace added.
    pub repo: Option<String>,
    /// This workspace's amendment, the template a session reads over the repo's.
    pub amendment: Option<String>,
    /// The repo's text changed since the amendment was set over it.
    pub base_moved: bool,
}

impl RuleState {
    pub fn added(&self) -> bool {
        self.repo.is_none()
    }

    pub fn amended(&self) -> bool {
        self.amendment.is_some()
    }

    /// The template a session reads: the amendment, else the repo's.
    pub fn template(&self) -> &str {
        self.amendment
            .as_deref()
            .or(self.repo.as_deref())
            .unwrap_or_default()
    }

    /// [`Self::template`] rendered with `values` ([`rule_values`]): the text a session reads.
    pub fn rendered(&self, values: &Values) -> Result<String, Error> {
        render(self.template(), values, &format!("rule `{}`", self.id))
    }
}

/// Every rule of the brief, the repo's and the ones this workspace added, in the order a session reads them; then an
/// amendment no session reads (its rule switched off), by id.
pub fn rule_states(db: &Db, key: &str) -> Result<Vec<RuleState>, Error> {
    let worker = worker_part()?;
    let mut ids: Vec<String> = effective_doc(db, key, &worker)?
        .rules
        .into_iter()
        .map(|r| r.id)
        .collect();
    let list = amendments(db, key)?;
    for a in &list {
        if !ids.contains(&a.id) {
            ids.push(a.id.clone());
        }
    }
    let mut repo = repo_rules()?;
    let mut own: BTreeMap<String, Amendment> =
        list.into_iter().map(|a| (a.id.clone(), a)).collect();
    Ok(ids
        .into_iter()
        .map(|id| {
            let known = repo.remove(&id);
            let a = own.remove(&id);
            let base_moved = match (a.as_ref().and_then(|a| a.base_hash.as_ref()), &known) {
                (Some(base), Some(k)) => *base != rule_hash(&k.body),
                _ => false,
            };
            RuleState {
                file: known
                    .as_ref()
                    .map_or_else(|| BRIEF_FILE.to_owned(), |k| k.file.clone()),
                repo: known.map(|k| k.body),
                amendment: a.map(|a| a.text),
                base_moved,
                id,
            }
        })
        .collect())
}

/// One amendment to set.
#[derive(Debug, Clone, Copy)]
pub struct SetRule<'a> {
    pub id: &'a str,
    pub text: &'a str,
    pub added: bool,
    pub now: f64,
    /// Who sets it, as the part's revision records it.
    pub by: &'a str,
}

/// Set one amendment: over a rule of the repo (`added` false), or a new one read after the repo's rules, before the
/// brief's footer (`added` true). Refuses an unknown id without `added`, `added` for a repo id, a bad id, empty or tagged
/// text, text the template engine cannot render (an unknown placeholder is refused here, naming the ones the brief
/// fills, rather than at the next brief write), and an id another part of a stack reading the worker's already gives a
/// rule.
pub fn set_rule(db: &Db, key: &str, r: &SetRule<'_>) -> Result<Amendment, Error> {
    if !is_rule_id(r.id) {
        return Err(Error::refused(format!(
            "`{}` is no rule id: lowercase words, dots for a role's rules",
            r.id
        )));
    }
    if overlord_core::json::js_trim(r.text).is_empty() {
        return Err(Error::refused("a rule needs text"));
    }
    if has_tag_line(r.text) {
        return Err(Error::refused(
            "a rule's text carries no <rule> or <example> tags: the brief adds them",
        ));
    }
    let repo = repo_rules()?;
    let known = repo.get(r.id);
    if let (true, Some(known)) = (r.added, known) {
        return Err(Error::refused(format!(
            "`{}` is a repo rule ({}): drop --new to amend it",
            r.id, known.file
        )));
    }
    if !r.added && known.is_none() {
        return Err(Error::refused(format!(
            "`{}` is no repo rule; pass --new to add one. Known: {}",
            r.id,
            repo.keys().cloned().collect::<Vec<_>>().join(", ")
        )));
    }
    let file = known.map_or(BRIEF_FILE, |k| k.file.as_str());
    render(
        r.text,
        &rule_values(db, key)?,
        &format!("rule `{}` ({file})", r.id),
    )?;
    let worker = worker_part()?;
    let shipped = worker.shipped_doc()?;
    let mut layer = load_layer(db, key, RULES_PROMPT)?;
    let base_hash = known.map(|k| rule_hash(&k.body));
    let origin = if r.added {
        Origin::Workspace
    } else {
        Origin::Repo
    };
    if let Some(row) = layer.rules.iter_mut().find(|row| row.id == r.id) {
        row.origin = origin;
        row.text = Some(r.text.to_owned());
        row.base_hash = base_hash;
        row.told_hash = None;
        row.set_ts = r.now;
    } else {
        layer.rules.push(RuleLayer {
            id: r.id.to_owned(),
            origin,
            text: Some(r.text.to_owned()),
            active: true,
            examples: None,
            when: None,
            place: Place::Shipped,
            base_after: shipped_place(&shipped, r.id),
            base_hash,
            told_hash: None,
            set_ts: r.now,
        });
        layer.rules.sort_by(|a, b| a.id.cmp(&b.id));
    }
    check_part_change(
        db,
        key,
        RULES_PROMPT,
        PartChange::Ruled(&apply(&shipped, &layer)),
    )?;
    save_layer(db, key, RULES_PROMPT, &layer, r.by, None, r.now)?;
    amendments(db, key)?
        .into_iter()
        .find(|a| a.id == r.id)
        .ok_or_else(|| Error::refused(format!("`{}` did not land", r.id)))
}

/// Drop one amendment: the repo's text shows again, and a rule the workspace added is gone. Whether there was one.
pub fn clear_rule(db: &Db, key: &str, id: &str, by: &str, now: f64) -> Result<bool, Error> {
    let mut layer = load_layer(db, key, RULES_PROMPT)?;
    let Some(at) = layer
        .rules
        .iter()
        .position(|r| r.id == id && r.text.is_some())
    else {
        return Ok(false);
    };
    let keep = layer.rules.get_mut(at).is_some_and(|row| {
        row.text = None;
        row.base_hash = None;
        row.told_hash = None;
        row.origin == Origin::Repo
            && (!row.active
                || row.examples.is_some()
                || row.when.is_some()
                || row.place != Place::Shipped)
    });
    if !keep {
        layer.rules.remove(at);
    }
    save_layer(db, key, RULES_PROMPT, &layer, by, None, now)?;
    Ok(true)
}

/// Record that the workspace was told of the repo text `hash` under its amendment of `id`.
pub fn mark_told(db: &Db, key: &str, id: &str, hash: &str) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE part_rules SET told_hash=? WHERE workspace=? AND part=? AND id=?",
        rusqlite::params![hash, key, RULES_PROMPT, id],
    )?;
    Ok(())
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    //! The TS rule-store test, the brief's cases (no role prompt under the light ticket model).

    use overlord_db::{Db, testdb};

    use super::{SetRule, amendments, clear_rule, repo_rules, set_rule};
    use crate::profile::Profile;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use crate::swarm::brief::PromptFields;
    use crate::swarm::launch::render_brief;
    use crate::swarm::parts::revisions;
    use crate::swarm::rules::rule_spans;
    use crate::vocab::Vocabulary;

    const KEY: &str = "/test/rules";
    const T0: f64 = 1_800_000_000.0;

    fn world() -> Db {
        let db = testdb();
        init_workspace(
            &db,
            KEY,
            "RubyGorge",
            T0,
            &WorkspaceFields {
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        db
    }

    fn brief(db: &Db) -> Result<String, overlord_core::Error> {
        let vocab = Vocabulary::default();
        render_brief(
            db,
            KEY,
            Profile::Worker,
            &PromptFields {
                key: KEY,
                name: "QuietWolf",
                main: "RubyGorge",
                workspace_label: None,
                vocab: &vocab,
                profile: Profile::Worker,
                instance: None,
            },
        )
    }

    fn render(db: &Db) -> String {
        brief(db).unwrap()
    }

    fn body_of(text: &str, id: &str) -> String {
        rule_spans(text)
            .unwrap()
            .into_iter()
            .find(|s| s.id == id)
            .map_or_else(String::new, |s| s.body)
    }

    fn set(db: &Db, id: &str, text: &str, added: bool) -> Result<(), overlord_core::Error> {
        set_rule(
            db,
            KEY,
            &SetRule {
                id,
                text,
                added,
                now: T0,
                by: "RubyGorge",
            },
        )
        .map(|_| ())
    }

    fn refusal(db: &Db, id: &str, text: &str, added: bool) -> String {
        set(db, id, text, added).unwrap_err().message().to_owned()
    }

    #[test]
    fn an_amendment_replaces_one_rule_and_leaves_the_others() {
        let db = world();
        let before = body_of(&render(&db), "ship");
        set(&db, "merge", "Only the lead merges.", false).unwrap();
        assert_eq!(body_of(&render(&db), "merge"), "Only the lead merges.");
        assert_eq!(body_of(&render(&db), "ship"), before);
        assert!(amendments(&db, KEY).unwrap()[0].base_hash.is_some());
    }

    #[test]
    fn an_added_rule_goes_after_the_repos_rules_before_the_footer() {
        let db = world();
        set(&db, "hotfix", "A hotfix skips the queue.", true).unwrap();
        let ids: Vec<String> = rule_spans(&render(&db))
            .unwrap()
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(ids.last().map(String::as_str), Some("hotfix"));
        assert!(
            render(&db).ends_with(
                "</rule>\n\nA task reaches you as a prompt: start it. None yet: end your turn.\n"
            ),
            "the footer closes the brief"
        );
    }

    #[test]
    fn clear_goes_back_to_the_repos_text() {
        let db = world();
        let plain = render(&db);
        set(&db, "merge", "x", false).unwrap();
        assert_ne!(render(&db), plain);
        assert!(clear_rule(&db, KEY, "merge", "RubyGorge", T0).unwrap());
        assert_eq!(render(&db), plain);
        assert!(!clear_rule(&db, KEY, "merge", "RubyGorge", T0).unwrap());
        let by: Vec<(i64, String)> = revisions(&db, KEY, "worker")
            .unwrap()
            .into_iter()
            .map(|r| (r.rev, r.by))
            .collect();
        assert_eq!(
            by,
            [(1, "RubyGorge".to_owned()), (2, "RubyGorge".to_owned())]
        );
    }

    /// `ask` carries the vocabulary terms: copied raw, it renders as the repo's.
    #[test]
    fn the_raw_repo_text_renders_like_the_repo_rule() {
        let db = world();
        let repo = repo_rules().unwrap();
        let before = body_of(&render(&db), "ask");
        set(&db, "ask", &repo["ask"].body, false).unwrap();
        assert_eq!(body_of(&render(&db), "ask"), before);
        assert!(repo["ask"].body.contains("{{ MAIN }}"));
        assert!(!before.contains("{{"));
    }

    #[test]
    fn an_added_rule_renders_every_placeholder_the_brief_fills() {
        let db = world();
        set(
            &db,
            "hotfix",
            "{{ W }} tells the {{ t_main_session }} ({{ MAIN }}) in {{ KEY }}; {% raw %}{{ t_main_session }}{% endraw %} is quoted.",
            true,
        )
        .unwrap();
        assert_eq!(
            body_of(&render(&db), "hotfix"),
            format!(
                "QuietWolf tells the main session (RubyGorge) in {KEY}; {{{{ t_main_session }}}} is quoted."
            )
        );
    }

    #[test]
    fn an_amendment_that_slipped_past_set_keeps_the_brief_from_rendering() {
        let db = world();
        db.conn()
            .execute(
                "INSERT INTO part_rules (workspace, part, id, origin, text, set_ts) VALUES (?, 'worker', 'merge', 'repo', ?, ?)",
                rusqlite::params![KEY, "Ask the {{ t_quen }}.", T0],
            )
            .unwrap();
        assert!(
            brief(&db)
                .unwrap_err()
                .message()
                .contains("`t_quen` is undefined")
        );
    }

    #[test]
    fn set_refuses_an_unknown_id_without_new_listing_the_known_ones() {
        let db = world();
        assert!(refusal(&db, "nope", "x", false).contains("pass --new to add one. Known: "));
    }

    #[test]
    fn set_refuses_new_for_a_repo_rule_a_bad_id_and_empty_or_tagged_text() {
        let db = world();
        assert!(refusal(&db, "merge", "x", true).contains("is a repo rule"));
        assert!(refusal(&db, "Merge", "x", false).contains("is no rule id"));
        assert!(refusal(&db, "merge", " ", false).contains("a rule needs text"));
        assert!(
            refusal(&db, "x", "<rule id=\"y\">\nz\n</rule>", true)
                .contains("carries no <rule> or <example> tags")
        );
    }

    #[test]
    fn set_refuses_text_the_brief_cannot_render() {
        let db = world();
        let e = refusal(&db, "merge", "the {{ t_quen }} merges", false);
        assert!(e.contains("`t_quen` is undefined"), "{e}");
        assert!(e.contains("t_main_session"), "{e}");
        assert!(
            refusal(&db, "merge", "{% if coordinators %}open", false)
                .contains("rule `merge` (worker.toml) does not render")
        );
        assert_eq!(amendments(&db, KEY).unwrap(), Vec::new());
    }

    #[test]
    fn code_braces_are_text() {
        let db = world();
        let text = r#"Run `jq '{"a": .b}'`, `echo ${HOME}` and `format!("{x}")`."#;
        set(&db, "merge", text, false).unwrap();
        assert_eq!(body_of(&render(&db), "merge"), text);
    }

    /// A rule id names one rule of a session's prompt: one the merge procedure already gives a rule is refused for the
    /// worker, which reads both.
    #[test]
    fn set_refuses_an_id_another_part_of_the_workers_stack_already_has() {
        let db = world();
        let e = refusal(&db, "slot-order", "Mine.", true);
        assert!(
            e.contains("rule `slot-order` is in part `merge` and in part `worker`"),
            "{e}"
        );
        assert_eq!(amendments(&db, KEY).unwrap(), Vec::new());
    }

    #[test]
    fn the_repo_rules_are_the_briefs() {
        let rules = repo_rules().unwrap();
        assert_eq!(rules["merge"].file, "worker.toml");
        assert_eq!(rules["memory"].file, "worker.toml");
        assert!(
            !rules.contains_key("gate"),
            "a rule of a shared part (Delivery basics) is not the worker's to amend"
        );
    }
}
