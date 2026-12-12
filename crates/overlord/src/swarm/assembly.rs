//! What a role's sessions read of overlord's prompt, built as their prompt file is (`launch::render_session_prompt`)
//! with a stand-in session: the whole text, and the same text cut into its pieces (the fixed section, each part's
//! header, rules, footer or prose text), each labelled with where it comes from. The Prompts API shows it per role,
//! and diffs it before and after an edit (`swarm::part_edit`).
//!
//! Overlord also writes texts no setting edits: in the prompt file the fixed section and the peers text a rule places
//! with `{{ PEERS_START }}` ([`Generated`]); outside it, its MCP server's instructions and verb tools for the role
//! (`cli::tools`, [`tool_role`]), which omp shows the model ahead of the prompt file.

use std::collections::BTreeSet;

use overlord_core::Error;
use overlord_core::prompt_doc::PromptDoc;
use overlord_core::prompt_layer::Origin;
use overlord_core::template::{Values, known_placeholders, render};
use overlord_db::Db;

use crate::cli::tools::Role as ToolRole;
use crate::profile::Profile;
use crate::store::sessions::main_name;
use crate::store::workspaces::{read_workspace, workspace_label};
use crate::swarm::brief::{PromptFields, prompt_values};
use crate::swarm::launch::{fixed_for, render_brief, render_session_prompt};
use crate::swarm::parts::{Kind, effective_doc, effective_prose, part};
use crate::swarm::stack::{RenderedPart, role_stack};
use crate::vocab::{Vocabulary, vocabulary};

/// The name a role's prompt is rendered for when no session of it is meant: the main session renders as itself.
pub const STAND_IN: &str = "Session";

/// The placeholder whose value is overlord's peers text (`swarm::peers`).
pub const PEERS_PLACEHOLDER: &str = "PEERS_START";

/// A text of the prompt file overlord writes for a role's sessions: read-only, no setting edits it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Generated {
    /// The fixed section, first in the prompt file: how to read it, and the brief's version.
    Fixed,
    /// The peers text, which a rule places with `{{ PEERS_START }}`.
    Peers,
}

/// Whether `template` places overlord's peers text: a rule that does is generated, read-only.
pub fn places_peers(template: &str) -> bool {
    !known_placeholders(template, &BTreeSet::from([PEERS_PLACEHOLDER.to_owned()])).is_empty()
}

/// The tools' role of `role`'s sessions: the lead is the main session.
pub fn tool_role(role: Profile) -> ToolRole {
    ToolRole::of(Some((role, role == Profile::Lead)))
}

/// A block of a part: the text around its rules, or a prose part's whole text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Block {
    Header,
    Footer,
    Body,
}

/// Where a piece of a role's prompt comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The fixed section, overlord's own text: no setting edits it.
    Fixed,
    Block {
        part: String,
        block: Block,
    },
    Rule {
        part: String,
        id: String,
        origin: Origin,
    },
}

/// One piece of a role's prompt, filled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub source: Source,
    pub text: String,
    /// The text overlord writes here; `None`: the piece is a setting's.
    pub generated: Option<Generated>,
}

/// A role's prompt: the whole text its sessions' prompt file holds, and its pieces in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assembly {
    pub text: String,
    pub pieces: Vec<Piece>,
}

/// The stand-in session a role's prompt is rendered for in one workspace, and what its values are built from.
struct StandIn {
    name: String,
    main: String,
    label: String,
    vocab: Vocabulary,
}

impl StandIn {
    fn load(db: &Db, key: &str, role: Profile) -> Result<StandIn, Error> {
        let main = main_name(db, key)?;
        let workspace = read_workspace(db, key)?;
        Ok(StandIn {
            name: if role == Profile::Lead {
                main.clone()
            } else {
                STAND_IN.to_owned()
            },
            label: workspace_label(key, workspace.name.as_deref()),
            vocab: vocabulary(db, key)?,
            main,
        })
    }

    fn fields<'a>(&'a self, key: &'a str, role: Profile) -> PromptFields<'a> {
        PromptFields {
            key,
            name: &self.name,
            main: &self.main,
            workspace_label: Some(&self.label),
            vocab: &self.vocab,
            profile: role,
            instance: None,
        }
    }
}

/// The prompt file a session of `role` in workspace `key` would read now, for the stand-in session.
pub fn role_text(db: &Db, key: &str, role: Profile) -> Result<String, Error> {
    let s = StandIn::load(db, key, role)?;
    let brief = render_brief(db, key, role, &s.fields(key, role))?;
    render_session_prompt(
        db,
        key,
        &s.name,
        role == Profile::Lead,
        Some(role),
        Some(&brief),
    )
}

/// The values `role`'s prompt renders with in workspace `key`, for the stand-in session.
pub fn role_values(db: &Db, key: &str, role: Profile) -> Result<Values, Error> {
    Ok(prompt_values(
        &StandIn::load(db, key, role)?.fields(key, role),
    ))
}

/// `role`'s prompt in workspace `key`, whole and in pieces.
pub fn assembly(db: &Db, key: &str, role: Profile) -> Result<Assembly, Error> {
    let values = role_values(db, key, role)?;
    let stack = role_stack(db, key, role)?;
    let mut titles = Vec::new();
    let mut pieces = Vec::new();
    for inc in &stack {
        let p = part(db, key, &inc.part)?;
        titles.push(RenderedPart {
            id: p.id.clone(),
            title: p.title.clone(),
            own: p.own_of(role),
            prose: p.kind == Kind::Prose,
            text: None,
        });
        let what = format!("the {} prompt", p.title);
        let block = |block: Block, text: String| Piece {
            source: Source::Block {
                part: p.id.clone(),
                block,
            },
            text,
            generated: None,
        };
        match p.kind {
            Kind::Prose => {
                let text = render(&effective_prose(db, key, &p)?, &values, &what)?;
                pieces.push(block(Block::Body, text.trim().to_owned()));
            }
            Kind::Ruled => {
                let mut doc = effective_doc(db, key, &p)?;
                doc.rules.retain(|r| !inc.disabled_rules.contains(&r.id));
                if !doc.header.is_empty() {
                    pieces.push(block(Block::Header, render(&doc.header, &values, &what)?));
                }
                let shipped = p.shipped_doc()?;
                for rule in &doc.rules {
                    let one = PromptDoc {
                        header: String::new(),
                        rules: vec![rule.clone()],
                        footer: String::new(),
                    };
                    let template = one.template(&values)?;
                    if template.is_empty() {
                        continue;
                    }
                    let text = render(&template, &values, &what)?;
                    pieces.push(Piece {
                        source: Source::Rule {
                            part: p.id.clone(),
                            id: rule.id.clone(),
                            origin: if shipped.rules.iter().any(|s| s.id == rule.id) {
                                Origin::Repo
                            } else {
                                Origin::Workspace
                            },
                        },
                        text: text.trim_end().to_owned(),
                        generated: places_peers(&rule.body).then_some(Generated::Peers),
                    });
                }
                if !doc.footer.is_empty() {
                    pieces.push(block(Block::Footer, render(&doc.footer, &values, &what)?));
                }
            }
        }
    }
    let fixed = fixed_for(db, key, role == Profile::Lead, &titles)?;
    pieces.insert(
        0,
        Piece {
            source: Source::Fixed,
            text: fixed.trim_end().to_owned(),
            generated: Some(Generated::Fixed),
        },
    );
    Ok(Assembly {
        text: role_text(db, key, role)?,
        pieces,
    })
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

    use super::{Generated, Source, assembly, places_peers};
    use crate::profile::Profile;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    const KEY: &str = "/w";

    fn world() -> Db {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", 0.0, &WorkspaceFields::default()).unwrap();
        db
    }

    /// Every piece of a role's prompt is in its prompt file's text, in order: the pieces are that text cut, never a
    /// second rendering of it.
    #[test]
    fn each_roles_pieces_are_its_prompt_text_in_order() {
        let db = world();
        for role in Profile::ALL {
            let a = assembly(&db, KEY, role).unwrap();
            assert_eq!(a.pieces[0].source, Source::Fixed, "{role}");
            let mut from = 0;
            for piece in &a.pieces {
                let at = a.text[from..]
                    .find(piece.text.as_str())
                    .unwrap_or_else(|| panic!("{role}: {:?} not in order", piece.source));
                from += at + piece.text.len();
            }
            let pieces: String = a.pieces.iter().map(|p| p.text.as_str()).collect();
            let text: String = a.text.split_whitespace().collect();
            let joined: String = pieces.split_whitespace().collect();
            assert_eq!(joined, text, "{role}: the pieces hold the whole text");
        }
    }

    /// The peers text is overlord's wherever a template places it, and only there: a mention quoted on purpose or the
    /// bare word is not.
    #[test]
    fn a_template_places_the_peers_text_only_through_its_placeholder() {
        for (template, places) in [
            ("{{ PEERS_START }}", true),
            ("1. {{PEERS_START}}\n2. Call slots.", true),
            ("{% raw %}{{ PEERS_START }}{% endraw %}", false),
            ("PEERS_START names the rule", false),
            ("{{ MAIN }} decides.", false),
        ] {
            assert_eq!(places_peers(template), places, "{template}");
        }
    }

    /// Every role but the lead reads the peers text once, in one rule; every role reads the fixed section first; no
    /// other piece is overlord's.
    #[test]
    fn each_role_marks_its_fixed_section_and_its_peers_rule_generated() {
        let db = world();
        for role in Profile::ALL {
            let a = assembly(&db, KEY, role).unwrap();
            let generated: Vec<_> = a.pieces.iter().filter_map(|p| p.generated).collect();
            let want = if role == Profile::Lead {
                vec![Generated::Fixed]
            } else {
                vec![Generated::Fixed, Generated::Peers]
            };
            assert_eq!(generated, want, "{role}");
            assert_eq!(a.pieces[0].generated, Some(Generated::Fixed), "{role}");
            for p in a
                .pieces
                .iter()
                .filter(|p| p.generated == Some(Generated::Peers))
            {
                assert!(
                    matches!(&p.source, Source::Rule { id, .. } if id == "peers"),
                    "{role}"
                );
                assert!(p.text.contains("Never take another name."), "{role}");
            }
        }
    }
}
