//! A sentence overlordd writes for the panel, kept as its English template and its parameters beside the English text,
//! so a French panel can say the same sentence from its own template (`packages/core/src/i18n/said.ts`): the text the
//! CLI, the watchers and the sessions read stays the English one, [`Said::en`].
//!
//! A template names its holes `{name}`; a hole is filled from `params`, or from `parts` (a list of smaller sentences,
//! joined by `, `). Every `said!` template of a file is one shape: `committed_shapes_are_the_sources_own` lists them in
//! `packages/core/src/i18n/saidShapes.json`, and the web's catalogue test fails on a shape with no French.

use std::collections::BTreeMap;

use serde::Serialize;

/// A part of a sentence: a template and its plain parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct SaidPart {
    pub template: String,
    pub params: BTreeMap<String, String>,
}

/// A sentence: its English template, its parameters and its parts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct Said {
    pub template: String,
    pub params: BTreeMap<String, String>,
    pub parts: BTreeMap<String, Vec<SaidPart>>,
}

/// `{name}` holes of `template`, filled by `fill`; a hole it knows nothing of stays as written.
fn fill_holes(template: &str, fill: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(rest.get(..open).unwrap_or_default());
        let after = rest.get(open + 1..).unwrap_or_default();
        let Some(close) = after.find('}') else {
            out.push_str(rest.get(open..).unwrap_or_default());
            rest = "";
            break;
        };
        let name = after.get(..close).unwrap_or_default();
        if let Some(text) = fill(name) {
            out.push_str(&text);
        } else {
            out.push('{');
            out.push_str(name);
            out.push('}');
        }
        rest = after.get(close + 1..).unwrap_or_default();
    }
    out.push_str(rest);
    out
}

impl SaidPart {
    pub fn en(&self) -> String {
        fill_holes(&self.template, |name| self.params.get(name).cloned())
    }
}

impl Said {
    /// A sentence of `template` with its parameters.
    pub fn new(template: &'static str, params: &[(&str, String)]) -> Said {
        Said {
            template: template.to_owned(),
            params: params
                .iter()
                .map(|(name, value)| ((*name).to_owned(), value.clone()))
                .collect(),
            parts: BTreeMap::new(),
        }
    }

    /// The hole `name` filled by `parts`, each said by its own template and joined by `, `.
    #[must_use]
    pub fn parts(mut self, name: &str, parts: Vec<Said>) -> Said {
        self.parts.insert(
            name.to_owned(),
            parts.into_iter().map(Said::into_part).collect(),
        );
        self
    }

    /// This sentence as a part of a larger one: its own parts are said in place, as English.
    fn into_part(self) -> SaidPart {
        let mut params = self.params.clone();
        for (name, parts) in &self.parts {
            let text = parts
                .iter()
                .map(SaidPart::en)
                .collect::<Vec<_>>()
                .join(", ");
            params.insert(name.clone(), text);
        }
        SaidPart {
            template: self.template,
            params,
        }
    }

    /// The English sentence.
    pub fn en(&self) -> String {
        fill_holes(&self.template, |name| {
            self.params.get(name).cloned().or_else(|| {
                self.parts.get(name).map(|parts| {
                    parts
                        .iter()
                        .map(SaidPart::en)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
            })
        })
    }
}

/// `said!("Checks fail on {pr}: {session} fixes them.", pr = pr, session = session)`: a [`Said`] of that template.
macro_rules! said {
    ($template:literal $(, $name:ident = $value:expr)* $(,)?) => {
        $crate::swarm::said::Said::new($template, &[$((stringify!($name), ($value).to_string())),*])
    };
}
pub(crate) use said;

/// The `said!` templates of `source`, in order of appearance, deduplicated: what a sentence of that file can be.
#[cfg(test)]
pub fn templates_of(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = source;
    while let Some(at) = rest.find("said!(") {
        let after = rest.get(at + "said!(".len()..).unwrap_or_default();
        rest = after;
        let trimmed = after.trim_start();
        let Some(body) = trimmed.strip_prefix('"') else {
            continue;
        };
        let mut template = String::new();
        let mut chars = body.chars();
        while let Some(c) = chars.next() {
            match c {
                '"' => break,
                '\\' => match chars.next() {
                    // A trailing backslash joins the next line, its indentation dropped.
                    Some('\n') => {
                        let mut tail = chars.clone();
                        while tail.clone().next().is_some_and(char::is_whitespace) {
                            tail.next();
                        }
                        chars = tail;
                    }
                    Some('n') => template.push('\n'),
                    Some(other) => template.push(other),
                    None => break,
                },
                other => template.push(other),
            }
        }
        if !found.contains(&template) {
            found.push(template);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{Said, templates_of};

    #[test]
    fn a_sentence_fills_its_holes_from_params_then_parts_and_leaves_an_unknown_one_as_written() {
        let waits = vec![
            said!("{what} to merge", what = "o/r#7"),
            said!("{n} to go live", n = 2),
        ];
        let sentence = said!("{who} waits ({waits}) {nope}", who = "Ann").parts("waits", waits);
        assert_eq!(
            sentence.en(),
            "Ann waits (o/r#7 to merge, 2 to go live) {nope}"
        );
    }

    /// `packages/core/src/i18n/saidShapes.json` lists every sentence of the panel's facts built with `said!` (a task's
    /// waiting fact, a ticket alert's detail), one template each: `OVERLORD_SERVER_TEXTS_BLESS=1` (`just server-texts`)
    /// rewrites it; without it a drifted copy fails, and the web's catalogue test fails on a shape with no French.
    #[test]
    fn committed_shapes_are_the_sources_own() {
        let mut templates: Vec<String> = [
            include_str!("waiting_on.rs"),
            include_str!("reconcile.rs"),
            include_str!("../supervisor/stagnation.rs"),
        ]
        .iter()
        .flat_map(|source| templates_of(source.split("#[cfg(test)]").next().unwrap_or_default()))
        .collect();
        templates.sort();
        templates.dedup();
        let mut text = serde_json::to_string_pretty(&templates).unwrap();
        text.push('\n');
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../packages/core/src/i18n/saidShapes.json");
        if std::env::var("OVERLORD_SERVER_TEXTS_BLESS").as_deref() == Ok("1") {
            std::fs::write(&path, &text).unwrap();
        }
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            committed == text,
            "{} is not the sources' shapes: run `just server-texts`",
            path.display()
        );
    }

    #[test]
    fn the_templates_of_a_source_are_its_said_literals_with_continuations_joined() {
        let source = "x said!(\"A {a} b\", a = 1) said!(\n  \"long \\\n     line\", ) said!(\"A {a} b\") said!(x)";
        assert_eq!(templates_of(source), ["A {a} b", "long line"]);
        assert_eq!(Said::new("t", &[]).en(), "t");
    }
}
