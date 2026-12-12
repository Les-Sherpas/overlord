//! The prompts a session starts on: the fixed section on how to read them, then the parts of its role's stack
//! (`swarm::stack`): the common prompt, the shared parts its role reads (merge procedure, peers, delivery basics,
//! delegate to omp), then its profile's (the worker's, a standing profile's, the main session's Lead System then Lead
//! Personality); the one value set they all render with, their render through [`overlord_core::prompt_doc`], their
//! write into the one prompt file the agent appends, and the refusal of an unrendered notice body. The templates are
//! embedded (`crates/overlord/templates/`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use overlord_core::Error;
use overlord_core::template::{TemplateValue, Values, known_placeholders};

use crate::profile::Profile;
use crate::swarm::panes::kebab;
use crate::swarm::peers::{PeersStart, peers_start};
use crate::vocab::{Say, TermId, Vocabulary, word, word_values};

/// The worker profile's template (`templates/worker.toml`).
pub const BRIEF_TEMPLATE: &str = include_str!("../../templates/worker.toml");

/// The documentalist profile's template (`templates/documentalist.toml`).
pub const DOCUMENTALIST_TEMPLATE: &str = include_str!("../../templates/documentalist.toml");

/// The common prompt's template (`templates/common.toml`): what is true of every session.
pub const COMMON_TEMPLATE: &str = include_str!("../../templates/common.toml");

/// The main session's mechanics (`templates/lead-system.toml`): its role, what it may do, its turn, Keep in mind.
pub const LEAD_SYSTEM_TEMPLATE: &str = include_str!("../../templates/lead-system.toml");

/// The main session's voice (`templates/lead-personality.md`): tone, character and background, no rules; prose, the one
/// prompt of a stack that is a plain template rather than a ruled one.
pub const LEAD_PERSONALITY_TEMPLATE: &str = include_str!("../../templates/lead-personality.md");

/// The merge procedure (`templates/merge.toml`): who orders, calls and merges a pull request, and a ticket session's
/// steps. Every session but the main one and a documentalist reads it after the common prompt.
pub const MERGE_TEMPLATE: &str = include_str!("../../templates/merge.toml");

/// The peers rule (`templates/peers.toml`): its one rule places `{{ PEERS_START }}`. Every session but the main one
/// reads it.
pub const PEERS_TEMPLATE: &str = include_str!("../../templates/peers.toml");

/// What every pull request is held to (`templates/delivery-basics.toml`): `gate`, `pr-titles`,
/// `speed-over-history`. Read by the worker, who delivers, and the reviewer and orchestrator, who hold it to them.
pub const DELIVERY_BASICS_TEMPLATE: &str = include_str!("../../templates/delivery-basics.toml");

/// What Overlord leaves to omp (`templates/delegate-to-omp.toml`): read by the main session and the worker.
pub const DELEGATE_TO_OMP_TEMPLATE: &str = include_str!("../../templates/delegate-to-omp.toml");

/// A profile's template.
pub const fn profile_brief_template(profile: Profile) -> &'static str {
    match profile {
        Profile::Lead => LEAD_SYSTEM_TEMPLATE,
        Profile::Worker => BRIEF_TEMPLATE,
        Profile::Documentalist => DOCUMENTALIST_TEMPLATE,
        Profile::Reviewer => include_str!("../../templates/reviewer.toml"),
        Profile::Orchestrator => include_str!("../../templates/orchestrator.toml"),
        Profile::Sweeper => include_str!("../../templates/sweeper.toml"),
    }
}

/// What every prompt of a session's stack is rendered with, whatever its role: one value set, so a prompt one role
/// reads renders for every other.
#[derive(Debug, Clone, Copy)]
pub struct PromptFields<'a> {
    pub key: &'a str,
    /// The session's own name.
    pub name: &'a str,
    /// The main session's name.
    pub main: &'a str,
    pub workspace_label: Option<&'a str>,
    pub vocab: &'a Vocabulary,
    /// Its profile: a ticket session's peers rule also says how its tickets reach it.
    pub profile: Profile,
    /// A reviewer's pool slot; none for the others.
    pub instance: Option<&'a str>,
}

/// The values every prompt of a session's stack reads: the workspace's words (with `USER` and `user_named`), `KEY`,
/// `WORKSPACE` (its name, else its key), `W` and its alias `S` (the session's name), `w` (kebab-case), `MAIN`,
/// `PEERS_START` (the peers rule) and `SOURCE` (a reviewer's slot, else empty).
pub fn prompt_values(f: &PromptFields<'_>) -> Values {
    let workspace = f.workspace_label.filter(|l| !l.is_empty()).unwrap_or(f.key);
    let ticket = word(f.vocab, TermId::Ticket, Say::ONE);
    let peers = peers_start(&PeersStart {
        name: f.name,
        main: f.main,
        first: f.profile.is_ticket_session().then_some(ticket.as_str()),
    });
    let mut values = word_values(f.vocab);
    for (name, value) in [
        ("KEY", f.key.to_owned()),
        ("WORKSPACE", workspace.to_owned()),
        ("W", f.name.to_owned()),
        ("S", f.name.to_owned()),
        ("w", kebab(f.name)),
        ("MAIN", f.main.to_owned()),
        ("PEERS_START", peers),
        ("SOURCE", f.instance.unwrap_or("").to_owned()),
    ] {
        values.insert(name.to_owned(), TemplateValue::Text(value));
    }
    values
}

/// What the fixed section says of one session's prompt.
#[derive(Debug, Clone, Copy)]
pub struct FixedSection<'a> {
    /// The titles of the parts of its role's stack, in order (`swarm::stack`).
    pub layers: &'a [&'a str],
    /// Who a real conflict between two rules goes to: the main session's name, or the user for the main session.
    pub conflict_to: &'a str,
    /// The workspace's brief version (`brief_notice::brief_version`).
    pub version: i64,
}

/// The section every session reads first, before the common prompt: how its prompt is built, what a rule and an example
/// are, which rule wins, and the brief's version. Overlord's own text: no setting edits or removes it. Its last line
/// opens `Brief v<N>: ` so a version bump alone owes no re-read (`rules::rule_map` drops that line).
pub fn fixed_section(f: &FixedSection<'_>) -> String {
    format!(
        "How to read this prompt. omp's instructions come first; what follows is overlord's, in layers, in this order: \
         {layers}. A layer may open with a header and close with a footer around its rules. A rule is one \
         <rule id=\"…\"> block, named by its id (\"rule `gate`\") in notices and other rules, and binds as written. \
         An <example kind=\"pass\"> shows its rule followed and an <example kind=\"fail\"> shows it broken: examples \
         illustrate and add no obligation. Where a rule of your role and a rule of the Common prompt differ, your \
         role's is the more specific; a real conflict goes to {conflict_to}.\n\
         Brief v{version}: when a rule changes, overlord sends a re-read notice naming the changed ids, and `overlord \
         brief` prints this whole prompt as it now stands.\n",
        layers = f.layers.join(", "),
        conflict_to = f.conflict_to,
        version = f.version,
    )
}

/// `<brief_dir>/sessions/<kebab(name)>.md`: the one file a session's agent appends to its system prompt.
pub fn session_prompt_path(brief_dir: &Path, name: &str) -> PathBuf {
    brief_dir
        .join("sessions")
        .join(format!("{}.md", kebab(name)))
}

/// Write `text` to `path` through `.<name>.<pid>` beside it and a rename.
pub(crate) fn write_atomic(path: &Path, text: &str) -> Result<(), Error> {
    let name = path
        .file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned());
    let tmp = path.with_file_name(format!(".{name}.{}", std::process::id()));
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Refuse a notice body that still carries a workspace placeholder: a body is data and is never rendered, so
/// `{{ t_main_session }}` would reach its reader as written. The refusal names the word each one stands for in this workspace;
/// a mention quoted on purpose sits in `{% raw %}…{% endraw %}`.
pub fn refuse_unrendered(
    body: &str,
    key: &str,
    vocab: &Vocabulary,
    what: &str,
) -> Result<(), Error> {
    let values = prompt_values(&PromptFields {
        key,
        name: "",
        main: "",
        workspace_label: None,
        vocab,
        profile: Profile::Worker,
        instance: None,
    });
    let names: BTreeSet<String> = values.keys().cloned().collect();
    let left = known_placeholders(body, &names);
    if left.is_empty() {
        return Ok(());
    }
    let word = |n: &str| match values.get(n) {
        Some(TemplateValue::Text(v)) if !v.is_empty() && !v.contains('\n') => format!(" ({v})"),
        _ => String::new(),
    };
    let listed: Vec<String> = left
        .iter()
        .map(|n| format!("{{{{ {n} }}}}{}", word(n)))
        .collect();
    Err(Error::refused(format!(
        "{what} carries {}: a notice body is never rendered, so write the word itself, or quote a placeholder on purpose \
         in {{% raw %}}…{{% endraw %}}",
        listed.join(", ")
    )))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    //! The unrendered body's refusal, the one value set, the fixed section and the shipped Lead Personality.

    use overlord_core::template::TemplateValue;

    use super::{FixedSection, PromptFields, fixed_section, prompt_values, refuse_unrendered};
    use crate::profile::Profile;
    use crate::swarm::rules::rule_map;
    use crate::vocab::Vocabulary;

    fn fields<'a>(
        name: &'a str,
        main: &'a str,
        vocab: &'a Vocabulary,
        profile: Profile,
    ) -> PromptFields<'a> {
        PromptFields {
            key: "/w",
            name,
            main,
            workspace_label: None,
            vocab,
            profile,
            instance: None,
        }
    }

    const KEY: &str = "/perso/templates";

    fn refusal(body: &str, what: &str) -> String {
        let e = refuse_unrendered(body, KEY, &Vocabulary::default(), what).unwrap_err();
        assert!(e.is_refusal(), "{e:?}");
        e.message().to_owned()
    }

    #[test]
    fn a_body_carrying_a_placeholder_is_refused_naming_its_word() {
        assert_eq!(
            refusal("say {{ t_main_session }} and {{ KEY }}", "the message body"),
            format!(
                "the message body carries {{{{ KEY }}}} ({KEY}), {{{{ t_main_session }}}} (main session): a notice body is never \
                 rendered, so write the word itself, or quote a placeholder on purpose in {{% raw %}}…{{% endraw %}}"
            )
        );
        assert!(
            refusal("Ask the {{ t_main_session }} in {{ KEY }}.", "the dispatch body").starts_with(
                &format!(
                    "the dispatch body carries {{{{ KEY }}}} ({KEY}), {{{{ t_main_session }}}} (main session)"
                )
            )
        );
        assert!(refusal("You are {{S}}.", "the message body").contains("{{ S }}:"));
        // A multi-line value, or an empty one, is named without a word.
        assert!(
            refusal("{{ PEERS_START }} and {{ MAIN }}", "the body")
                .starts_with("the body carries {{ MAIN }}, {{ PEERS_START }}: ")
        );
    }

    #[test]
    fn code_other_braces_unknown_names_and_raw_blocks_pass() {
        for body in [
            r#"jq '{"a": .b}' and `${HOME}` and format!("{x}")"#,
            "Vue's {{ count }} is not ours.",
            "{{ nope }}",
            "The bug: {% raw %}{{ t_main_session }}{% endraw %} reached the brief unrendered.",
            "A stray {% that Jinja cannot parse",
        ] {
            refuse_unrendered(body, KEY, &Vocabulary::default(), "the body").unwrap();
        }
    }

    /// Every role reads the same names; only what fills them differs: a ticket session's peers rule says how its
    /// tickets reach it, a reviewer's `SOURCE` is its slot.
    #[test]
    fn every_role_gets_the_same_names_and_s_is_w() {
        let vocab = Vocabulary::default();
        let names = |profile: Profile| -> Vec<String> {
            prompt_values(&fields("QuietWolf", "RubyGorge", &vocab, profile))
                .into_keys()
                .collect()
        };
        for profile in Profile::ALL {
            assert_eq!(names(profile), names(Profile::Worker), "{profile}");
        }
        let worker = prompt_values(&PromptFields {
            workspace_label: Some(""),
            ..fields("QuietWolf", "RubyGorge", &vocab, Profile::Worker)
        });
        let text = |values: &overlord_core::template::Values, n: &str| match values.get(n) {
            Some(TemplateValue::Text(t)) => t.clone(),
            other => panic!("{n}: {other:?}"),
        };
        assert_eq!(text(&worker, "WORKSPACE"), "/w");
        assert_eq!(text(&worker, "MAIN"), "RubyGorge");
        assert_eq!(text(&worker, "W"), "QuietWolf");
        assert_eq!(text(&worker, "S"), "QuietWolf");
        assert_eq!(text(&worker, "w"), "quiet-wolf");
        assert_eq!(text(&worker, "SOURCE"), "");
        assert!(text(&worker, "PEERS_START").ends_with(
            "Each task reaches you as a prompt from Overlord opening `[<slug>] <title>`; messages from RubyGorge are about\n   it."
        ));
        let reviewer = prompt_values(&PromptFields {
            instance: Some("2"),
            workspace_label: Some("Perso"),
            ..fields("TidyOtter", "RubyGorge", &vocab, Profile::Reviewer)
        });
        assert_eq!(text(&reviewer, "SOURCE"), "2");
        assert_eq!(text(&reviewer, "WORKSPACE"), "Perso");
        assert!(
            text(&reviewer, "PEERS_START").ends_with("You are TidyOtter. Never take another name.")
        );
    }

    #[test]
    fn the_fixed_section_names_the_layers_in_order_and_who_settles_a_conflict() {
        let text = fixed_section(&FixedSection {
            layers: &["Common prompt", "Merge procedure", "Worker"],
            conflict_to: "RubyGorge",
            version: 7,
        });
        assert!(
            text.contains("in this order: Common prompt, Merge procedure, Worker."),
            "{text}"
        );
        assert!(
            text.contains("a real conflict goes to RubyGorge."),
            "{text}"
        );
        assert!(
            text.ends_with("prints this whole prompt as it now stands.\n"),
            "{text}"
        );
        let version = text.lines().last().unwrap();
        assert!(version.starts_with("Brief v7: "), "{version}");
    }

    /// A version bump changes the fixed section's last line alone, and owes no re-read.
    #[test]
    fn a_version_bump_in_the_fixed_section_is_no_rule_change() {
        let at = |version| {
            let fixed = fixed_section(&FixedSection {
                layers: &["Common prompt"],
                conflict_to: "Ada",
                version,
            });
            rule_map(&format!("{fixed}\n<rule id=\"a\">\nA.\n</rule>\n"), "brief").unwrap()
        };
        assert_eq!(at(1), at(2));
    }

    #[test]
    fn the_lead_personality_ships_no_rule_no_tool_and_no_mechanic() {
        let personality = super::LEAD_PERSONALITY_TEMPLATE;
        for mechanic in [
            "<rule",
            "mcp__",
            "`",
            "dispatch",
            "pin_",
            "merge",
            "write agent",
            "ABSOLUTE",
        ] {
            assert!(
                !personality.contains(mechanic),
                "the personality carries {mechanic:?}: it belongs in the Lead System"
            );
        }
    }

    #[test]
    fn no_shipped_prompt_names_the_old_soul() {
        for def in crate::prompts::DEFS {
            for text in [def.id, def.title, def.summary, def.default] {
                assert!(!text.to_lowercase().contains("soul"), "{}: {text}", def.id);
            }
        }
    }
}
