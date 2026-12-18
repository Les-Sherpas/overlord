//! The default prompts overlord ships and the user's overrides of them (Settings → Roles for the parts of a role's
//! stack, its Task prompts and Voice for the prompts read at each use).
//!
//! A [`PromptDef`] is one prompt compiled into the binary: its id, what it is for, its shipped default text, and for a
//! template the placeholders it may read and those it must keep. The default is never modified: an edit is a row of
//! `prompt_overrides` ([`store`]), which from then on is the text that runs, and a revert deletes the row. The row
//! remembers the hash of the default it was written against, so a release that changes the default under an old
//! override shows as "default changed since you overrode it".
//!
//! Every reader of a prompt asks [`effective`] (override, else default): the briefs when they are written, the other
//! prompts at each run. The to-do prompts (reply drafting, scout scan, calendar order) are Vigie's.

pub mod store;
pub mod unreadable_pin;
pub mod voice;

use overlord_core::Error;
use overlord_core::template::{
    TemplateValue, Values, known_placeholders, render, unknown_placeholders,
};
use serde::Serialize;

use crate::profile::{LEAD_PERSONALITY_PROMPT_ID, Profile};
use crate::swarm::brief::{
    BRIEF_TEMPLATE, COMMON_TEMPLATE, DELEGATE_TO_OMP_TEMPLATE, DELIVERY_BASICS_TEMPLATE,
    DOCUMENTALIST_TEMPLATE, LEAD_PERSONALITY_TEMPLATE, LEAD_SYSTEM_TEMPLATE, MERGE_TEMPLATE,
    PEERS_TEMPLATE, PromptFields, profile_brief_template, prompt_values,
};
use crate::vocab::{Vocabulary, word_values};
use overlord_core::prompt_doc::{PromptDoc, RuleCount, render_prompt};

pub use store::{PromptState, State, effective, list, set, state_of, unset};

/// The longest text an override may be, in bytes.
pub const TEXT_MAX: usize = 64 * 1024;

/// What the text of a prompt is: plain words, or a template the words of the workspace and the run's values fill in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Text,
    Template,
}

/// How long until a change reaches what runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Reach {
    /// The next time the prompt is read: the next draft, scan or run.
    Live,
    /// Every reader's prompt file is rewritten (`overlord reinject`), and each running reader is told to re-read it:
    /// at once, or an idle ticket session at its next dispatch.
    Briefs,
}

/// One placeholder a template reads, and what fills it.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Placeholder {
    pub name: &'static str,
    pub what: &'static str,
}

const fn ph(name: &'static str, what: &'static str) -> Placeholder {
    Placeholder { name, what }
}

/// One prompt the binary ships.
#[derive(Debug, Clone, Copy)]
pub struct PromptDef {
    pub id: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
    /// For a prompt read at each use ([`Reach::Live`]): what reads it and when, one sentence. Empty for a part of a
    /// role's stack, whose readers are the roles whose stack holds it (Settings → Roles).
    pub used_by: &'static str,
    pub kind: Kind,
    pub default: &'static str,
    /// The values this template reads besides the workspace's words, each with what fills it.
    pub placeholders: &'static [Placeholder],
    /// The placeholders an override must keep: without them the prompt loses what it is for.
    pub required: &'static [&'static str],
    /// Whether the workspace's words (`t_main_session`, `a_ticket`, …) are placeholders too.
    pub words: bool,
    pub reach: Reach,
    /// What a template renders with when checked: every value it may read, stood in for.
    sample: fn() -> Values,
    /// A ruled prompt of a session's stack: TOML read into a `PromptDoc` (`overlord_core::prompt_doc`), its texts templates.
    pub ruled: bool,
}

fn no_values() -> Values {
    Values::new()
}

fn text(pairs: &[(&str, &str)]) -> Values {
    pairs
        .iter()
        .map(|(n, v)| ((*n).to_owned(), TemplateValue::Text((*v).to_owned())))
        .collect()
}

/// What every prompt of a session's stack renders with when checked: the one value set (`brief::prompt_values`).
fn sample_stack() -> Values {
    prompt_values(&PromptFields {
        key: "/sample",
        name: "Session",
        main: "Main",
        workspace_label: None,
        vocab: &Vocabulary::default(),
        profile: Profile::Reviewer,
        instance: Some("1"),
    })
}

fn sample_watcher() -> Values {
    text(&[
        ("PREVIOUS", "{}"),
        (
            "TURNS",
            "12 assistant: Started the watchers.\n13 tool: update tickets",
        ),
        ("NOW", "2026-12-01T12:00:00Z"),
    ])
}

fn sample_titles() -> Values {
    text(&[
        ("OPEN", "<<<MESSAGES-0a1b2c"),
        ("CLOSE", "MESSAGES-0a1b2c>>>"),
        ("TITLE_MAX", "48"),
        (
            "MESSAGES",
            "{\"id\":\"1\",\"who\":\"user\",\"text\":\"Can we have a table of contents here?\"}",
        ),
    ])
}

/// The placeholders of every prompt of a session's stack: one set for every role (`brief::prompt_values`).
const STACK_PLACEHOLDERS: &[Placeholder] = &[
    ph("KEY", "the workspace's key"),
    ph("WORKSPACE", "the workspace's name, else its key"),
    ph("W", "the session's name"),
    ph("S", "the session's name (the same as `W`)"),
    ph("w", "the session's name, kebab-case"),
    ph("MAIN", "the main session's name"),
    ph(
        "PEERS_START",
        "how the session reaches its overlord verbs and the other sessions: its `mcp__overlord_` tools, `write agent://<pid>`, the notices it gets, its name and, for a ticket session, how its tickets reach it",
    ),
    ph(
        "SOURCE",
        "a reviewer's pool slot, empty for every other session",
    ),
];

const PROFILE_REQUIRED: &[&str] = &["KEY", "MAIN"];

/// Every prompt the binary ships, in the order Settings lists them.
pub const DEFS: &[PromptDef] = &[
    PromptDef {
        id: "common",
        title: "Common prompt",
        summary: "Who the session is, its workspace, the main session and how to reach it, and when to read the Voice.",
        kind: Kind::Template,
        default: COMMON_TEMPLATE,
        placeholders: STACK_PLACEHOLDERS,
        required: &["W", "MAIN"],
        words: true,
        reach: Reach::Briefs,
        used_by: "",
        sample: sample_stack,
        ruled: true,
    },
    PromptDef {
        id: "merge",
        title: "Merge procedure",
        summary: "Who orders a merge slot, who calls it, and the steps from the order to the merge.",
        kind: Kind::Template,
        default: MERGE_TEMPLATE,
        placeholders: STACK_PLACEHOLDERS,
        required: &[],
        words: true,
        reach: Reach::Briefs,
        used_by: "",
        sample: sample_stack,
        ruled: true,
    },
    PromptDef {
        id: "peers",
        title: "Peers",
        summary: "How a session reaches its overlord verbs and the other sessions, whom it may message, how notices reach it, its name and, for a ticket session, how its tickets reach it. Overlord writes it; every session but the main one reads it.",
        kind: Kind::Template,
        default: PEERS_TEMPLATE,
        placeholders: STACK_PLACEHOLDERS,
        required: &["PEERS_START"],
        words: true,
        reach: Reach::Briefs,
        used_by: "",
        sample: sample_stack,
        ruled: true,
    },
    PromptDef {
        id: "delivery-basics",
        title: "Delivery basics",
        summary: "What every pull request is held to: the local gate, the Conventional Commit title, and code over history. The worker follows it; the reviewer and the orchestrator hold pull requests to it.",
        kind: Kind::Template,
        default: DELIVERY_BASICS_TEMPLATE,
        placeholders: STACK_PLACEHOLDERS,
        required: &[],
        words: true,
        reach: Reach::Briefs,
        used_by: "",
        sample: sample_stack,
        ruled: true,
    },
    PromptDef {
        id: "delegate-to-omp",
        title: "Delegate to omp",
        summary: "What Overlord leaves to omp and builds only where omp cannot. Read by the main session and the worker.",
        kind: Kind::Template,
        default: DELEGATE_TO_OMP_TEMPLATE,
        placeholders: STACK_PLACEHOLDERS,
        required: &[],
        words: true,
        reach: Reach::Briefs,
        used_by: "",
        sample: sample_stack,
        ruled: true,
    },
    PromptDef {
        id: "lead-system",
        title: "Lead System",
        summary: "The main session's mechanics: its role, what it delegates and never does, who types into whom, its quiet rule, its turn, scaling and what goes to Keep in mind. Rules and tools only; its voice is the Lead Personality.",
        kind: Kind::Template,
        default: LEAD_SYSTEM_TEMPLATE,
        placeholders: STACK_PLACEHOLDERS,
        required: &["MAIN"],
        words: true,
        reach: Reach::Briefs,
        used_by: "",
        sample: sample_stack,
        ruled: true,
    },
    PromptDef {
        id: LEAD_PERSONALITY_PROMPT_ID,
        title: "Lead Personality",
        summary: "The main session's voice: its tone, character, background and style of prose. No rules, no tools, no do and don't lists: those belong in the Lead System.",
        kind: Kind::Template,
        default: LEAD_PERSONALITY_TEMPLATE,
        placeholders: STACK_PLACEHOLDERS,
        required: &[],
        words: true,
        reach: Reach::Briefs,
        used_by: "",
        sample: sample_stack,
        ruled: false,
    },
    PromptDef {
        id: "worker",
        title: "Worker",
        summary: "A worker session's own rules: its tickets, its worktree, how it merges and what it never does.",
        kind: Kind::Template,
        default: BRIEF_TEMPLATE,
        placeholders: STACK_PLACEHOLDERS,
        required: &["MAIN"],
        words: true,
        reach: Reach::Briefs,
        used_by: "",
        sample: sample_stack,
        ruled: true,
    },
    PromptDef {
        id: "documentalist",
        title: "Documentalist",
        summary: "A documentalist session's rules: find the truth rather than please the user, which skills to use on any doubt, how it iterates on an artifact, and why it never commits, pushes or merges.",
        kind: Kind::Template,
        default: DOCUMENTALIST_TEMPLATE,
        placeholders: STACK_PLACEHOLDERS,
        required: &["MAIN"],
        words: true,
        reach: Reach::Briefs,
        used_by: "",
        sample: sample_stack,
        ruled: true,
    },
    PromptDef {
        id: "reviewer",
        title: "Reviewer",
        summary: "How a pool reviewer reviews a pull request and records its verdict.",
        kind: Kind::Template,
        default: profile_brief_template(Profile::Reviewer),
        placeholders: STACK_PLACEHOLDERS,
        required: PROFILE_REQUIRED,
        words: true,
        reach: Reach::Briefs,
        used_by: "",
        sample: sample_stack,
        ruled: true,
    },
    PromptDef {
        id: "orchestrator",
        title: "Orchestrator",
        summary: "How the merge orchestrator keeps the merge queue, calls slots in their turn and forms merge trains from them.",
        kind: Kind::Template,
        default: profile_brief_template(Profile::Orchestrator),
        placeholders: STACK_PLACEHOLDERS,
        required: PROFILE_REQUIRED,
        words: true,
        reach: Reach::Briefs,
        used_by: "",
        sample: sample_stack,
        ruled: true,
    },
    PromptDef {
        id: voice::PROMPT_ID,
        title: "Voice",
        summary: "How the user writes: tone, language, formality, sign-off, what never to say. The `voice` tool prints it after a few fixed rules.",
        used_by: "Read by the `voice` tool, which every session calls before it speaks, writes or drafts in the user's name, and sent to Vigie with each reply draft, follow-up draft and follow-up acknowledgement it writes.",
        kind: Kind::Text,
        default: voice::DEFAULT,
        placeholders: &[],
        required: &[],
        words: false,
        reach: Reach::Live,
        sample: no_values,
        ruled: false,
    },
    PromptDef {
        id: "footprint-rank",
        title: "Command footprint",
        summary: "The prompt that ranks a repository's commands by the CPU and RAM they take. The reply's tab-separated line format is read back: keep it.",
        used_by: "Read by the processing queue's footprint analysis, when a repository's command-defining files changed since they were last ranked.",
        kind: Kind::Text,
        default: crate::footprint::scan::PROMPT,
        placeholders: &[],
        required: &[],
        words: false,
        reach: Reach::Live,
        sample: no_values,
        ruled: false,
    },
    PromptDef {
        id: "watcher-state",
        title: "Watcher state",
        summary: "The stored state, the new turns, and the fields of the ticket state the watcher answers.",
        used_by: "Read by each ticket's watcher while a session is on the ticket, at every run (every 30 s by default: Sessions › Watchers: seconds between runs).",
        kind: Kind::Template,
        default: include_str!("../../templates/watcher-state.md"),
        placeholders: &[
            ph(
                "PREVIOUS",
                "the state stored before this run, as JSON (`{}` the first time)",
            ),
            ph(
                "TURNS",
                "the conversation's turns since the last run, one per line",
            ),
            ph("NOW", "the current ISO 8601 instant"),
        ],
        required: &["TURNS", "PREVIOUS"],
        words: false,
        reach: Reach::Live,
        sample: sample_watcher,
        ruled: false,
    },
    PromptDef {
        id: "chat-titles",
        title: "Chat navigator titles",
        summary: "The prompt that titles a batch of a chat's messages: a few words each, written once and kept. The reply's JSON object, id to title, is read back: keep it.",
        used_by: "Read when the chat navigator beside a chat lists messages it has no title for yet, 25 messages per model call.",
        kind: Kind::Template,
        default: include_str!("../../templates/chat-titles.md"),
        placeholders: &[
            ph("OPEN", "the marker that opens the batch (random each run)"),
            ph("CLOSE", "the marker that closes the batch"),
            ph("TITLE_MAX", "the longest title, in characters"),
            ph("MESSAGES", "the batch, one JSON line per message"),
        ],
        required: &["OPEN", "CLOSE", "MESSAGES"],
        words: false,
        reach: Reach::Live,
        sample: sample_titles,
        ruled: false,
    },
];

/// The prompt `id` names.
pub fn def(id: &str) -> Result<&'static PromptDef, Error> {
    DEFS.iter().find(|d| d.id == id).ok_or_else(|| {
        let ids: Vec<&str> = DEFS.iter().map(|d| d.id).collect();
        Error::refused(format!(
            "no prompt {id:?}: the prompts are {}",
            ids.join(", ")
        ))
    })
}

impl PromptDef {
    /// The words of the workspace a template may read, as `{{ name }}`: none for a prompt that reads no words.
    pub fn words_list(&self) -> Vec<String> {
        if self.words {
            word_values(&Vocabulary::default()).into_keys().collect()
        } else {
            Vec::new()
        }
    }

    /// `text`, a text of this prompt, rendered with `values`: a ruled prompt through its `PromptDoc`, any other as a
    /// plain template.
    pub fn render(&self, text: &str, values: &Values) -> Result<String, Error> {
        let what = format!("the {} prompt", self.title);
        if self.ruled {
            render_prompt(text, values, &what)
        } else {
            render(text, values, &what)
        }
    }

    /// How many rules `text` holds, for a ruled prompt whose text reads; none for any other.
    pub fn rule_count(&self, text: &str) -> Option<RuleCount> {
        self.ruled
            .then(|| PromptDoc::parse(text).ok())
            .flatten()
            .map(|doc| doc.rule_count())
    }

    /// Whether `text` may stand for this prompt: not empty, not too long, a ruled prompt's TOML reading into its doc,
    /// and for a template every required placeholder kept and nothing it cannot fill in. Refuses with the reason.
    pub fn check(&self, text: &str) -> Result<(), Error> {
        if text.trim().is_empty() {
            return Err(Error::refused(format!(
                "the {} prompt cannot be empty: revert it to give the default back",
                self.title
            )));
        }
        if text.len() > TEXT_MAX {
            return Err(Error::refused(format!(
                "the {} prompt is {} bytes: the longest override is {TEXT_MAX}",
                self.title,
                text.len()
            )));
        }
        if self.ruled {
            PromptDoc::parse(text).map_err(|e| {
                Error::refused(format!("the {} prompt does not parse: {e}", self.title))
            })?;
        }
        if self.kind == Kind::Template {
            let required: std::collections::BTreeSet<String> =
                self.required.iter().map(|n| (*n).to_owned()).collect();
            let kept = known_placeholders(text, &required);
            let dropped: Vec<&str> = self
                .required
                .iter()
                .copied()
                .filter(|n| !kept.iter().any(|k| k == n))
                .collect();
            if !dropped.is_empty() {
                let names: Vec<String> = dropped.iter().map(|n| format!("{{{{ {n} }}}}")).collect();
                return Err(Error::refused(format!(
                    "the {} prompt must keep {}",
                    self.title,
                    names.join(", ")
                )));
            }
            let mut values = (self.sample)();
            if self.words {
                values.extend(word_values(&Vocabulary::default()));
            }
            self.render(text, &values)?;
            // The render above takes one branch of each `{% if %}` and leaves out a rule whose `when` does not hold: a
            // name read there is refused here, or it would fail only once a run reads it.
            let known: std::collections::BTreeSet<String> = values.keys().cloned().collect();
            let unknown = unknown_placeholders(text, &known);
            if !unknown.is_empty() {
                let names: Vec<String> = unknown.iter().map(|n| format!("{{{{ {n} }}}}")).collect();
                return Err(Error::refused(format!(
                    "the {} prompt reads {}, which nothing fills in",
                    self.title,
                    names.join(", ")
                )));
            }
        }
        Ok(())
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
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::LazyLock;

    use overlord_core::Env;
    use overlord_core::template::{TemplateValue, Values, render, unknown_placeholders};
    use regex::Regex;

    use super::{DEFS, Kind, PromptDef, STACK_PLACEHOLDERS};
    use crate::cli::tools::{Role, Tool, catalogue};
    use crate::profile::Profile;
    use crate::swarm::peers::{PeersStart, peers_start};
    use crate::swarm::stack::shipped_stack;
    use crate::vocab::{Vocabulary, word_values};
    use overlord_core::prompt_doc::PromptDoc;

    /// What a template of this prompt renders with when checked: its sample values and, when it reads them, the
    /// workspace's words.
    fn check_values(def: &PromptDef) -> Values {
        let mut values = (def.sample)();
        if def.words {
            values.extend(word_values(&Vocabulary::default()));
        }
        values
    }

    fn templates() -> impl Iterator<Item = &'static PromptDef> {
        super::DEFS.iter().filter(|d| d.kind == Kind::Template)
    }

    /// `def`'s default with `line` added at its end: in a ruled prompt, at the end of its last rule's text.
    fn with_line(def: &PromptDef, line: &str) -> String {
        if !def.ruled {
            return format!("{}\n{line}", def.default);
        }
        let mut doc = PromptDoc::parse(def.default).unwrap();
        let last = doc.rules.last_mut().unwrap();
        last.body = format!("{}\n{line}", last.body);
        doc.to_toml().unwrap()
    }

    fn words() -> BTreeSet<String> {
        word_values(&Vocabulary::default()).into_keys().collect()
    }

    fn read_by(default: &str) -> BTreeSet<String> {
        unknown_placeholders(default, &BTreeSet::new())
            .into_iter()
            .collect()
    }

    #[test]
    fn every_template_renders_with_its_values_and_leaves_no_placeholder_syntax_behind() {
        let leftovers = ["{{", "{%", "{#", "${", "%KEY%", "%MAIN%", "%W%"];
        for def in templates() {
            let rendered = def
                .render(def.default, &check_values(def))
                .unwrap_or_else(|e| {
                    panic!("the {} default does not render: {}", def.id, e.message())
                });
            for syntax in leftovers {
                assert!(
                    !rendered.contains(syntax),
                    "the {} default renders with {syntax:?} left in it",
                    def.id
                );
            }
        }
    }

    #[test]
    fn a_template_reads_only_declared_placeholders_and_declares_exactly_what_the_code_fills_in() {
        for def in templates() {
            let words = if def.words { words() } else { BTreeSet::new() };
            let declared: BTreeSet<String> =
                def.placeholders.iter().map(|p| p.name.to_owned()).collect();
            let read = read_by(def.default);
            let undeclared: Vec<&String> = read
                .iter()
                .filter(|n| !declared.contains(*n) && !words.contains(*n))
                .collect();
            assert!(
                undeclared.is_empty(),
                "the {} default reads {undeclared:?}, which it does not declare",
                def.id
            );
            // The briefs carry the common placeholders as well, so their sample values hold more than the template
            // declares: a declared name must be filled, and the rest is the common prompt's.
            let filled: BTreeSet<String> = (def.sample)()
                .into_keys()
                .filter(|n| !words.contains(n) && declared.contains(n))
                .collect();
            assert_eq!(
                filled, declared,
                "the {} prompt declares other placeholders than its values hold",
                def.id
            );
            // Every prompt of a session's stack declares the one value set, which no single default reads whole; any other
            // template reads all it declares.
            if !std::ptr::eq(def.placeholders, STACK_PLACEHOLDERS) {
                let unread: BTreeSet<String> = declared.difference(&read).cloned().collect();
                assert!(
                    unread.is_empty(),
                    "the {} default leaves these declared placeholders unread: {unread:?}",
                    def.id
                );
            }
        }
    }

    #[test]
    fn every_template_says_the_users_name_when_given_and_asks_for_it_when_not() {
        for def in templates().filter(|d| d.words) {
            let mut named = (def.sample)();
            named.extend(word_values(
                &Vocabulary::default().with_user(Some("Ada".into())),
            ));
            let text = def.render(def.default, &named).unwrap();
            assert!(!text.contains("{{") && !text.contains("{%"), "{}", def.id);
            assert!(!text.contains("the user's name is not set"), "{}", def.id);
            let mut unnamed = (def.sample)();
            unnamed.extend(word_values(&Vocabulary::default()));
            let text = def.render(def.default, &unnamed).unwrap();
            assert!(!text.contains("Ada"), "{}", def.id);
        }
        let lead_def = super::def("lead-system").unwrap();
        let mut named = (lead_def.sample)();
        named.extend(word_values(
            &Vocabulary::default().with_user(Some("Ada".into())),
        ));
        let lead = lead_def
            .render(super::LEAD_SYSTEM_TEMPLATE, &named)
            .unwrap();
        assert!(lead.contains("the one session Ada talks to"));
        assert!(!lead.contains("id=\"user-name\""));
        let mut unnamed = (lead_def.sample)();
        unnamed.extend(word_values(&Vocabulary::default()));
        let lead = lead_def
            .render(super::LEAD_SYSTEM_TEMPLATE, &unnamed)
            .unwrap();
        assert!(lead.contains("id=\"user-name\""));
        assert!(lead.contains("the one session the user talks to"));
    }

    #[test]
    fn no_shipped_template_names_its_author_or_his_accounts() {
        for def in templates() {
            let lower = def.default.to_lowercase();
            for banned in ["loup", "ephasme", "spare-cycles", "les-sherpas", "/users/"] {
                assert!(
                    !lower.contains(banned),
                    "the {} default names {banned}",
                    def.id
                );
            }
        }
    }

    #[test]
    fn no_shipped_template_sends_scratch_files_to_a_fixed_tmp_path() {
        let scratch_rule_warning = "never a fixed `/tmp/...` path";
        for def in templates() {
            assert!(
                !def.default
                    .replace(scratch_rule_warning, "")
                    .contains("/tmp"),
                "the {} default names a fixed /tmp path; scratch files go under `$TMPDIR` (common rule `scratch`)",
                def.id
            );
        }
    }

    #[test]
    fn a_value_that_looks_like_a_placeholder_is_written_as_it_is_never_expanded() {
        let tricky = "{{ NOW }} {% if PREVIOUS %}x{% endif %} {# c #} ${HOME}";
        for def in templates().filter(|d| !d.words) {
            let mut values: Values = check_values(def);
            for value in values.values_mut() {
                if matches!(value, TemplateValue::Text(_)) {
                    *value = TemplateValue::Text(tricky.to_owned());
                }
            }
            let rendered = def.render(def.default, &values).unwrap();
            let read_count = read_by(def.default)
                .iter()
                .map(|n| def.default.matches(&format!("{{{{ {n} }}}}")).count())
                .sum::<usize>();
            assert_eq!(
                rendered.matches(tricky).count(),
                read_count,
                "the {} default re-expanded or lost a value holding placeholder syntax",
                def.id
            );
        }
    }

    #[test]
    fn a_name_nothing_fills_in_refuses_instead_of_reaching_a_prompt_as_written() {
        for def in templates() {
            let text = with_line(def, "{{ nothing_fills_this_in }}");
            let refused = def.check(&text).unwrap_err().message().to_owned();
            assert!(
                refused.contains("nothing_fills_this_in"),
                "the {} prompt accepted an unknown placeholder: {refused}",
                def.id
            );
        }
    }

    /// The documentalist's first principle: it finds the truth rather than pleasing the user, and on any doubt it uses the
    /// `research` and `cite-or-refuse` skills. The test fails when the template drops either instruction or demotes the
    /// rule from first place.
    #[test]
    fn the_documentalist_prompt_puts_the_truth_first_and_tells_it_to_use_research_and_cite_or_refuse()
     {
        let default = super::def("documentalist").unwrap().default;
        let first = &PromptDoc::parse(default).unwrap().rules[0];
        assert_eq!(first.id, "truth", "the truth is the first principle");
        assert!(
            first
                .body
                .starts_with("ABSOLUTE RULE: your goal is to find the truth, NOT to please"),
            "{}",
            first.body
        );
        let text = default.split_whitespace().collect::<Vec<_>>().join(" ");
        for needed in [
            "use the `research` skill",
            "the `cite-or-refuse` skill",
            "On any doubt about a fact, a claim, a source, a number or a version",
            "Before each report, document or lavish page, ask yourself honestly whether those two skills would change what you write",
            "when the answer is yes or when you are unsure",
            "what you could not verify is marked unverified, never smoothed over",
            "Disagree with {{ USER }} when the evidence does",
            "do not soften a finding to fit what they hoped",
            "Never invent anything, and never fill a gap with a plausible guess",
        ] {
            assert!(
                text.contains(needed),
                "the documentalist prompt lost {needed:?}"
            );
        }
    }

    /// Skills come from sources the user may remove (Settings → Skills), so no prompt may need one: a paragraph that names a
    /// skill says it is optional, or gives what to do without it.
    #[test]
    fn a_prompt_names_a_skill_only_as_something_the_session_may_lack() {
        let named = regex::Regex::new(
            r"/[a-z][a-z0-9-]+ skill|skill://|`[a-z][a-z0-9-]+` skill|the [a-z][a-z0-9-]+ skill",
        )
        .unwrap();
        let optional = ["when you have", "otherwise", "optional", "else your own"];
        for def in templates() {
            for paragraph in def.default.split("\n\n") {
                let paragraph = paragraph.split_whitespace().collect::<Vec<_>>().join(" ");
                assert!(
                    !named.is_match(&paragraph) || optional.iter().any(|w| paragraph.contains(w)),
                    "the {} prompt names a skill without saying it is optional (one of {optional:?}): {paragraph}",
                    def.id
                );
            }
        }
    }

    static TOOLISH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[a-z]+(?:_[a-z]+)+$").unwrap());
    static WORDS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[a-z]+(?:_[a-z]+)*$").unwrap());
    static ARGUMENT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^([a-zA-Z][a-zA-Z0-9_-]*)(?:: .+)?$").unwrap());

    /// The roles whose tools a shipped prompt may name: the roles whose shipped stack reads it
    /// (`swarm::stack::shipped_stack`), and every role for a prompt no stack holds (the Voice, the task prompts).
    fn readers(id: &str) -> Vec<Role> {
        let roles: Vec<Role> = Profile::ALL
            .into_iter()
            .filter(|p| shipped_stack(*p).iter().any(|i| i.part == id))
            .map(|p| Role::of(Some((p, p == Profile::Lead))))
            .collect();
        if roles.is_empty() {
            Role::ALL.to_vec()
        } else {
            roles
        }
    }

    /// One tool a text names: the name, and the arguments a parenthesis right after it names.
    #[derive(Debug, PartialEq, Eq)]
    struct Named {
        tool: String,
        arguments: Vec<String>,
    }

    /// The `(open, close)` index pairs of `text`'s backticks: an unpaired one closes nothing and is dropped.
    fn backticks(text: &str) -> Vec<(usize, usize)> {
        let ticks: Vec<usize> = text.match_indices('`').map(|(i, _)| i).collect();
        ticks
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[a, b]| (*a, *b))
            .collect()
    }

    /// The tools `text` names: a backticked `mcp__overlord_<name>`, a backticked `<group>_<rest>` whose first word
    /// is a tool group (`merge_order`: `merge`), or a backticked one-word tool (`retire`) that a parenthesis follows. A
    /// parenthesis right after it names arguments: a backticked word that opens it or follows `, ` or `; `, alone or as
    /// `name: value` (`` `merge_update` (`slot`, `ready: true`) ``).
    fn named(text: &str, groups: &BTreeSet<String>, words: &BTreeSet<String>) -> Vec<Named> {
        let spans = backticks(text);
        let mut out = Vec::new();
        for &(open, close) in &spans {
            let inner = &text[open + 1..close];
            let (tool, explicit) = match inner.strip_prefix("mcp__overlord_") {
                Some(rest) => (rest, WORDS.is_match(rest)),
                None => (inner, false),
            };
            let grouped = TOOLISH.is_match(tool)
                && tool
                    .split('_')
                    .next()
                    .is_some_and(|first| groups.contains(first));
            let word = words.contains(tool) && text[close + 1..].starts_with(" (");
            if !explicit && !grouped && !word {
                continue;
            }
            let mut arguments = Vec::new();
            if let Some(after) = text[close + 1..].strip_prefix(" (") {
                let start = close + 3;
                let mut depth = 1;
                let end = after
                    .char_indices()
                    .find_map(|(i, c)| {
                        match c {
                            '(' => depth += 1,
                            ')' => depth -= 1,
                            _ => {}
                        }
                        (depth == 0).then_some(start + i)
                    })
                    .unwrap_or(text.len());
                for &(a_open, a_close) in spans.iter().filter(|(o, c)| *o >= start && *c < end) {
                    let before = &text[start..a_open];
                    if !(before.is_empty() || before.ends_with(", ") || before.ends_with("; ")) {
                        continue;
                    }
                    if let Some(c) = ARGUMENT.captures(&text[a_open + 1..a_close]) {
                        arguments.push(c[1].to_owned());
                    }
                }
            }
            out.push(Named {
                tool: tool.to_owned(),
                arguments,
            });
        }
        out
    }

    /// The first words of the tools' names (`merge` of `merge_order`), and the one-word tool names (`retire`).
    fn tool_words(tools: &[Tool]) -> (BTreeSet<String>, BTreeSet<String>) {
        let groups = tools
            .iter()
            .filter_map(|t| t.name.split_once('_').map(|(g, _)| g.to_owned()))
            .collect();
        let words = tools
            .iter()
            .filter(|t| !t.name.contains('_'))
            .map(|t| t.name.clone())
            .collect();
        (groups, words)
    }

    /// What is wrong with the tools `text` names for `roles` (`what` names the text): one line per fault, saying
    /// what exists instead.
    fn faults(what: &str, text: &str, roles: &[Role], tools: &[Tool]) -> Vec<String> {
        let (groups, words) = tool_words(tools);
        let mut out = Vec::new();
        for n in named(text, &groups, &words) {
            let Some(tool) = tools.iter().find(|t| t.name == n.tool) else {
                out.push(format!(
                    "{what} names `{}`, which is no overlord tool",
                    n.tool
                ));
                continue;
            };
            if !roles.iter().any(|r| tool.roles.contains(r)) {
                let readers: Vec<&str> = roles.iter().map(|r| r.name()).collect();
                out.push(format!(
                    "{what} names `{}`, which its reader ({}) does not have",
                    n.tool,
                    readers.join(", ")
                ));
            }
            let schema = tool.schema();
            let properties = schema["properties"].as_object().unwrap();
            for a in n.arguments.iter().filter(|a| !properties.contains_key(*a)) {
                let known: Vec<&str> = properties.keys().map(String::as_str).collect();
                out.push(format!(
                    "{what} gives `{}` the argument `{a}`: its arguments are {}",
                    n.tool,
                    known.join(", ")
                ));
            }
        }
        out
    }

    /// The `overlord <verb…>` a text tells a session to run in a backtick where that verb is one of its tools: the
    /// shell form is refused ("a verb you have as a tool"), so the text must name the tool. An operator's own command
    /// (`overlord upgrade`, `overlord api get`, `overlord lavish`) is no session's verb and passes.
    fn shell_verbs(what: &str, text: &str, tools: &[Tool]) -> Vec<String> {
        let mut out = Vec::new();
        for (open, close) in backticks(text) {
            let span = &text[open + 1..close];
            let Some(words) = span.strip_prefix("overlord ") else {
                continue;
            };
            let words: Vec<&str> = words.split(' ').collect();
            let tool = (1..=words.len()).rev().find_map(|n| {
                let name = words.get(..n)?.join("_");
                tools.iter().any(|t| t.name == name).then_some(name)
            });
            if let Some(tool) = tool {
                out.push(format!(
                    "{what} tells a session to run `{span}` in a shell, where the guard refuses it: its tool is \
                     `{tool}`"
                ));
            }
        }
        out
    }

    fn tools() -> Vec<Tool> {
        catalogue(&crate::cli::registry(&Env::empty()).unwrap()).unwrap()
    }

    #[test]
    fn every_tool_a_prompt_names_exists_for_its_reader_with_the_arguments_it_names() {
        let tools = tools();
        let mut texts: BTreeMap<String, (String, Vec<Role>)> = BTreeMap::new();
        for d in DEFS {
            texts.insert(
                format!("prompt `{}`", d.id),
                (d.default.to_owned(), readers(d.id)),
            );
        }
        for role in Role::ALL {
            texts.insert(
                format!("the {} tools' instructions", role.name()),
                (role.instructions().to_owned(), vec![role]),
            );
        }
        for t in &tools {
            texts.insert(
                format!("tool `{}`'s description", t.name),
                (t.description.clone(), t.roles.to_vec()),
            );
        }
        texts.insert(
            "the peers rule".to_owned(),
            (
                peers_start(&PeersStart {
                    name: "Ann",
                    main: "Ada",
                    first: Some("ticket"),
                }),
                Role::ALL.into_iter().filter(|r| *r != Role::Main).collect(),
            ),
        );
        let (groups, words) = tool_words(&tools);
        let found: usize = texts
            .values()
            .map(|(text, _)| named(text, &groups, &words).len())
            .sum();
        assert!(
            found > 50,
            "the prompts name {found} tools: the scan reads nothing"
        );
        let faults: Vec<String> = texts
            .iter()
            .flat_map(|(what, (text, roles))| {
                faults(what, text, roles, &tools)
                    .into_iter()
                    .chain(shell_verbs(what, text, &tools))
            })
            .collect();
        assert!(faults.is_empty(), "{}", faults.join("\n"));
    }

    /// An operator's command is not a session's: `overlord upgrade`, `overlord api get`, `overlord lavish` are the user's
    /// or a local verb, and a session's own verbs are its tools, the shell form refused.
    #[test]
    fn an_operator_command_is_no_session_verb_and_a_session_verb_is_never_a_shell_command() {
        for text in [
            "`overlord upgrade` and `overlord api get /api/status` are the user's",
            "Run `just check`, never `git push`",
        ] {
            assert!(shell_verbs("the text", text, &tools()).is_empty(), "{text}");
        }
        for text in [
            "Run `overlord merge update --ready` on the slot",
            "then `overlord subject note` for it",
        ] {
            assert_eq!(shell_verbs("the text", text, &tools()).len(), 1, "{text}");
        }
    }

    #[test]
    fn a_prompt_naming_a_gone_tool_a_wrong_argument_or_another_role_s_tool_is_a_fault() {
        let tools = tools();
        let text = "Run `merge_grant`, then `merge_order` (`slug`, `eta-minutes` soon; `repo`: o/r), then \
                    `mcp__overlord_merge_call` (`slot`).";
        let found = faults("the text", text, &[Role::Builder], &tools);
        assert_eq!(found.len(), 3, "{found:?}");
        assert!(found[0].contains("`merge_grant`, which is no overlord tool"));
        assert!(
            found[1].contains("the argument `eta-minutes`") && found[1].contains("eta_minutes")
        );
        assert!(found[2].contains("`merge_call`, which its reader (builder) does not have"));
        assert!(
            faults("the text", text, &[Role::Orchestrator], &tools)
                .iter()
                .all(|f| !f.contains("merge_call"))
        );
        let word = faults(
            "the text",
            "`retire` (`slot`) the spare, then `dispatch` with no `to`.",
            &[Role::Main],
            &tools,
        );
        assert_eq!(word.len(), 1, "{word:?}");
        assert!(word[0].contains("gives `retire` the argument `slot`: its arguments are"));
        assert!(
            faults(
                "the text",
                "`subject_wait` (`slug`)",
                &[Role::Builder],
                &tools
            )[0]
            .contains("`subject_wait`, which is no overlord tool")
        );
    }

    /// A setting a shipped prompt names by id (`merge.admin`) is one the settings page has a row for.
    #[test]
    fn every_setting_a_prompt_names_exists() {
        let setting = Regex::new(r"^[a-z]+(?:\.[a-z][a-z0-9_-]*)+$").unwrap();
        let namespaces: Vec<&str> = crate::config::USER_DECIDES_PREFIXES
            .iter()
            .copied()
            .chain(["user.", "tickets.", "supervisor.", "browser."])
            .collect();
        let mut named = 0;
        for def in templates() {
            for (open, close) in backticks(def.default) {
                let inner = &def.default[open + 1..close];
                if !setting.is_match(inner) || !namespaces.iter().any(|n| inner.starts_with(n)) {
                    continue;
                }
                named += 1;
                assert!(
                    crate::config::layout::slot_of(inner).is_some(),
                    "the {} prompt names the setting `{inner}`, which no settings row holds",
                    def.id
                );
            }
        }
        assert!(
            named > 3,
            "the prompts name {named} settings: the scan reads nothing"
        );
    }

    /// The Lead System's `user-approvals` rule names every settings prefix a `config_set` of waits on the user's click
    /// for (`config::USER_DECIDES_PREFIXES`).
    #[test]
    fn the_lead_names_every_setting_prefix_the_user_decides() {
        let lead = PromptDoc::parse(super::LEAD_SYSTEM_TEMPLATE).unwrap();
        let rule = lead
            .rules
            .iter()
            .find(|r| r.id == "user-approvals")
            .unwrap();
        for prefix in crate::config::USER_DECIDES_PREFIXES {
            assert!(
                rule.body.contains(&format!("`{prefix}`")),
                "the Lead System's rule `user-approvals` does not name `{prefix}`, which waits on the user's click"
            );
        }
    }

    /// A shared part is read by the roles whose stacks hold it, and only by them: the merge procedure is the
    /// worker's, the reviewer's and the orchestrator's, never the main session's or the documentalist's.
    #[test]
    fn a_shared_part_s_readers_are_the_roles_whose_stack_holds_it() {
        assert_eq!(
            readers("merge"),
            [Role::Builder, Role::Reviewer, Role::Orchestrator]
        );
        assert_eq!(readers("delegate-to-omp"), [Role::Main, Role::Builder]);
        assert_eq!(readers("lead-personality"), [Role::Main]);
        assert_eq!(readers("voice"), Role::ALL);
    }

    /// A re-read notice names rules by id across a session's whole prompt file: no id is read twice in a shipped stack.
    #[test]
    fn every_shipped_stack_reads_each_rule_id_once() {
        for profile in crate::profile::Profile::ALL {
            let stack = crate::swarm::stack::shipped_stack(profile);
            let mut seen: BTreeMap<String, &str> = BTreeMap::new();
            for include in &stack {
                let part = include.part.as_str();
                let def = super::def(part).unwrap();
                if !def.ruled {
                    continue;
                }
                for rule in PromptDoc::parse(def.default).unwrap().rules {
                    if let Some(other) = seen.insert(rule.id.clone(), part) {
                        panic!(
                            "{profile}: rule `{}` is in both {other} and {part}",
                            rule.id
                        );
                    }
                }
            }
        }
    }

    /// The text a ruled default holds is exactly what a session reads, in its order: rendering adds the rule and example
    /// tags and blank lines between blocks, and drops or moves nothing.
    #[test]
    fn rendering_a_ruled_default_keeps_every_line_of_its_texts_in_order() {
        let lines = |text: &str| -> Vec<String> {
            text.split('\n')
                .filter(|l| !l.trim().is_empty())
                .map(str::to_owned)
                .collect()
        };
        for def in templates().filter(|d| d.ruled) {
            let values = check_values(def);
            let doc = PromptDoc::parse(def.default).unwrap();
            let mut texts = vec![doc.header.clone()];
            for rule in &doc.rules {
                texts.push(rule.body.clone());
                texts.extend(rule.examples.iter().map(|e| e.text.clone()));
            }
            texts.push(doc.footer.clone());
            let expected: Vec<String> = texts
                .iter()
                .flat_map(|t| lines(&render(t, &values, def.id).unwrap()))
                .collect();
            let read: Vec<String> = lines(&def.render(def.default, &values).unwrap())
                .into_iter()
                .filter(|l| !(l.starts_with("<rule id=\"") || l == "</rule>" || l == "</example>"))
                .map(|l| {
                    l.strip_prefix("<example kind=\"pass\">")
                        .or_else(|| l.strip_prefix("<example kind=\"fail\">"))
                        .map_or(l.clone(), |rest| {
                            rest.strip_suffix("</example>").unwrap_or(rest).to_owned()
                        })
                })
                .filter(|l| !l.is_empty())
                .collect();
            assert_eq!(read, expected, "the {} default", def.id);
        }
    }

    #[test]
    fn a_ruled_prompt_counts_its_rules_and_a_prose_one_has_no_count() {
        use overlord_core::prompt_doc::RuleCount;
        let count = |id: &str| {
            let def = super::def(id).unwrap();
            def.rule_count(def.default)
        };
        assert_eq!(
            count("worker"),
            Some(RuleCount {
                total: 14,
                with_example_pair: 1
            })
        );
        assert_eq!(count("common").map(|c| c.total), Some(3));
        assert_eq!(count("reviewer").map(|c| c.total), Some(6));
        assert_eq!(count("delivery-basics").map(|c| c.total), Some(3));
        assert_eq!(count("lead-personality"), None);
        assert_eq!(count("voice"), None);
        assert_eq!(super::def("worker").unwrap().rule_count("not toml ["), None);
    }

    #[test]
    fn a_ruled_prompts_override_that_toml_cannot_read_is_refused_with_its_line() {
        let refused = super::def("orchestrator")
            .unwrap()
            .check("You are {{ S }}, the old free-text orchestrator, {{ KEY }} {{ MAIN }} {{ PEERS_START }}.")
            .unwrap_err();
        assert!(
            refused
                .message()
                .starts_with("the Orchestrator prompt does not parse: ")
                && refused.message().contains("line 1"),
            "{}",
            refused.message()
        );
    }
}
