//! A ruled prompt of a session's stack as typed data: a header, rules, a footer. The shipped templates
//! (`crates/overlord/templates/*.toml`) and every override of them are TOML, read through serde (`toml`, the parser
//! Cargo uses) into [`PromptDoc`]:
//!
//! ```toml
//! [header]
//! text = '''
//! Free text read before the rules.
//! '''
//!
//! [[rule]]
//! id = "change-nothing"
//! text = '''
//! The rule's text.
//! '''
//!
//! [[rule.example]]
//! kind = "pass"
//! text = '''The rule followed.'''
//!
//! [[rule.example]]
//! kind = "fail"
//! text = '''The rule broken.'''
//!
//! [[rule]]
//! id = "user-name"
//! when = "user_unnamed"
//! text = '''
//! A rule read only while the flag holds.
//! '''
//!
//! [footer]
//! text = '''
//! Free text read after the rules.
//! '''
//! ```
//!
//! Header, footer and examples are optional; rules are read in file order. Every text is a Jinja template
//! (`crate::template`), its blank lines at either end dropped. TOML refuses what it cannot read (an unknown key,
//! a `when` or `kind` outside its set); [`PromptDoc::parse`] then refuses a bad or repeated rule id, an empty text, and a
//! text carrying a line the rendered prompt reserves for its tags. Every refusal names the line of the text it is at.
//!
//! [`PromptDoc::template`] turns a doc into the Jinja template the renderer fills: rules as `<rule id>` blocks with their
//! examples inside, header and footer as plain text, a rule whose `when` does not hold left out. Rendered prompts are
//! what overlord's rule maps (`overlord::swarm::rules`) are read from, so the rendered tags are the ones they parse.

use std::fmt::{self, Write as _};
use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use toml::Spanned;

use crate::Error;
use crate::template::{TemplateValue, Values, render};

static RULE_ID: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[a-z][a-z0-9-]*(?:\.[a-z][a-z0-9-]*)?$").unwrap_or_else(|_| unreachable!())
});

/// A rule id: `merge`, `delivery.merging`.
pub fn is_rule_id(id: &str) -> bool {
    RULE_ID.is_match(id)
}

/// One ruled prompt: its header, its rules in order, its footer. Header and footer are empty when the text has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptDoc {
    pub header: String,
    pub rules: Vec<Rule>,
    pub footer: String,
}

/// One rule: its id, the flag it is read under, its text and its examples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub id: String,
    pub when: Option<When>,
    pub body: String,
    pub examples: Vec<Example>,
}

/// The flag a rule is read under. A closed set: each one is a value every role's prompt values hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    /// `when = "user_unnamed"`: the user has not given their name yet (`user_named` is false).
    UserUnnamed,
}

impl When {
    /// Whether the flag holds for `values`. Refuses values without the flag they decide on.
    pub fn holds(self, values: &Values) -> Result<bool, Error> {
        match self {
            When::UserUnnamed => match values.get("user_named") {
                Some(TemplateValue::Flag(named)) => Ok(!named),
                _ => Err(Error::internal(
                    "a rule read `when = \"user_unnamed\"` needs the flag `user_named` among the prompt's values",
                )),
            },
        }
    }
}

/// One example of a rule: the rule followed (`pass`) or broken (`fail`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Example {
    pub kind: ExampleKind,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ExampleKind {
    Pass,
    Fail,
}

impl ExampleKind {
    pub const fn name(self) -> &'static str {
        match self {
            ExampleKind::Pass => "pass",
            ExampleKind::Fail => "fail",
        }
    }
}

/// How many rules a prompt has: none for a prose prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleCount {
    pub total: usize,
    /// Rules with at least one `pass` and one `fail` example.
    pub with_example_pair: usize,
}

/// The file's shape, as serde writes it ([`PromptDoc::to_toml`]).
#[derive(Debug, Serialize)]
struct PromptFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    header: Option<Block>,
    #[serde(rename = "rule", skip_serializing_if = "Vec::is_empty")]
    rules: Vec<RuleEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    footer: Option<Block>,
}

#[derive(Debug, Serialize)]
struct Block {
    text: String,
}

#[derive(Debug, Serialize)]
struct RuleEntry {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    when: Option<When>,
    text: String,
    #[serde(rename = "example", skip_serializing_if = "Vec::is_empty")]
    examples: Vec<Example>,
}

/// The file's shape, as serde reads it: each id and text with its place in the file, for a refusal's line.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PromptFileIn {
    #[serde(default)]
    header: Option<BlockIn>,
    #[serde(default, rename = "rule")]
    rules: Vec<RuleEntryIn>,
    #[serde(default)]
    footer: Option<BlockIn>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BlockIn {
    text: Spanned<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleEntryIn {
    id: Spanned<String>,
    #[serde(default)]
    when: Option<When>,
    text: Spanned<String>,
    #[serde(default, rename = "example")]
    examples: Vec<ExampleIn>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ExampleIn {
    kind: ExampleKind,
    text: Spanned<String>,
}

/// Why a text is no [`PromptDoc`]. `line` counts from 1, in the text parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptDocError {
    /// TOML's own refusal: a syntax error, an unknown key, a value outside its set; with its line when TOML gives one.
    Toml {
        line: Option<usize>,
        message: String,
    },
    BadRuleId {
        line: usize,
        id: String,
    },
    DuplicateRule {
        line: usize,
        id: String,
    },
    /// A rule, example, header or footer whose text is empty or blank (`where_` names it).
    EmptyText {
        line: usize,
        where_: String,
    },
    /// A text holding a line the rendered prompt reserves for its tags (`<rule …>`, `</rule>`, `<example …>`,
    /// `</example>`): the renderer adds them. `line` is the tag line's, when the text is written over several lines.
    TagLine {
        line: usize,
        where_: String,
    },
}

impl fmt::Display for PromptDocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PromptDocError::Toml {
                line: Some(line),
                message,
            } => write!(f, "line {line}: {}", message.trim_end()),
            PromptDocError::Toml {
                line: None,
                message,
            } => write!(f, "{}", message.trim_end()),
            PromptDocError::BadRuleId { line, id } => write!(
                f,
                "line {line}: `{id}` is no rule id: lowercase words joined by `-`, dots for a role's rules"
            ),
            PromptDocError::DuplicateRule { line, id } => {
                write!(
                    f,
                    "line {line}: rule `{id}` appears twice: give one another id"
                )
            }
            PromptDocError::EmptyText { line, where_ } => {
                write!(f, "line {line}: {where_} has no text")
            }
            PromptDocError::TagLine { line, where_ } => write!(
                f,
                "line {line}: {where_} holds a <rule> or <example> tag line: the prompt adds those around each rule and example"
            ),
        }
    }
}

impl From<PromptDocError> for Error {
    fn from(e: PromptDocError) -> Error {
        Error::refused(format!("prompt grammar: {e}"))
    }
}

/// `text` without its blank lines at either end.
fn trim_blank_lines(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let blank = |l: &&str| l.trim().is_empty();
    let start = lines.iter().position(|l| !blank(l)).unwrap_or(lines.len());
    let end = lines
        .iter()
        .rposition(|l| !blank(l))
        .map_or(start, |i| i + 1);
    lines.get(start..end).unwrap_or_default().join("\n")
}

/// The line, from 1, byte `offset` of `source` is on.
fn line_at(source: &str, offset: usize) -> usize {
    source.get(..offset).unwrap_or(source).matches('\n').count() + 1
}

/// The tag names the rendered prompt reserves a line for.
const TAG_NAMES: [&str; 2] = ["rule", "example"];

/// Whether `line` opens or closes a `<rule>` or `<example>` tag.
fn is_tag_line(line: &str) -> bool {
    let Some(rest) = line.trim_start_matches([' ', '\t']).strip_prefix('<') else {
        return false;
    };
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    TAG_NAMES.into_iter().any(|name| {
        rest.strip_prefix(name).is_some_and(|after| {
            after
                .chars()
                .next()
                .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        })
    })
}

/// Whether a line of `text` opens or closes a `<rule>` or `<example>` tag: a rule's text or an example is one body, the
/// renderer adds the tags.
pub fn has_tag_line(text: &str) -> bool {
    text.split('\n').any(is_tag_line)
}

/// Where one text of the file sits: the source parsed and the text value's byte range in it.
#[derive(Clone, Copy)]
struct At<'a> {
    source: &'a str,
    span: &'a Range<usize>,
}

impl At<'_> {
    fn line(self) -> usize {
        line_at(self.source, self.span.start)
    }

    /// The line of the value's first tag line as written in the file; its first line when the value spells its line
    /// breaks as escapes.
    fn tag_line(self) -> usize {
        let written = self.source.get(self.span.clone()).unwrap_or_default();
        written
            .split('\n')
            .position(is_tag_line)
            .map_or_else(|| self.line(), |i| self.line() + i)
    }
}

/// A text of the file, trimmed and checked: refused holding a tag line.
fn checked_text(
    text: &str,
    at: At<'_>,
    where_: impl Fn() -> String,
) -> Result<String, PromptDocError> {
    let text = trim_blank_lines(text);
    if has_tag_line(&text) {
        return Err(PromptDocError::TagLine {
            line: at.tag_line(),
            where_: where_(),
        });
    }
    Ok(text)
}

/// A text of the file, trimmed and checked: refused empty, or holding a tag line.
fn checked_body(
    text: &str,
    at: At<'_>,
    where_: impl Fn() -> String,
) -> Result<String, PromptDocError> {
    let text = checked_text(text, at, &where_)?;
    if text.is_empty() {
        return Err(PromptDocError::EmptyText {
            line: at.line(),
            where_: where_(),
        });
    }
    Ok(text)
}

impl PromptDoc {
    /// Read `text`, a prompt in the TOML shape of this module.
    pub fn parse(text: &str) -> Result<PromptDoc, PromptDocError> {
        let file: PromptFileIn = toml::from_str(text).map_err(|e| PromptDocError::Toml {
            line: e.span().map(|span| line_at(text, span.start)),
            message: e.message().to_owned(),
        })?;
        let at = |s: Spanned<String>| -> (String, Range<usize>) {
            let span = s.span();
            (s.into_inner(), span)
        };
        let block = |b: Option<BlockIn>, name: &str| -> Result<String, PromptDocError> {
            b.map_or_else(
                || Ok(String::new()),
                |b| {
                    let (value, span) = at(b.text);
                    checked_text(
                        &value,
                        At {
                            source: text,
                            span: &span,
                        },
                        || format!("the {name}"),
                    )
                },
            )
        };
        let header = block(file.header, "header")?;
        let footer = block(file.footer, "footer")?;
        let mut rules: Vec<Rule> = Vec::with_capacity(file.rules.len());
        for r in file.rules {
            let (id, id_span) = at(r.id);
            let line = line_at(text, id_span.start);
            if !is_rule_id(&id) {
                return Err(PromptDocError::BadRuleId { line, id });
            }
            if rules.iter().any(|known| known.id == id) {
                return Err(PromptDocError::DuplicateRule { line, id });
            }
            let (value, span) = at(r.text);
            let body = checked_body(
                &value,
                At {
                    source: text,
                    span: &span,
                },
                || format!("rule `{id}`"),
            )?;
            let examples = r
                .examples
                .into_iter()
                .map(|e| {
                    let (value, span) = at(e.text);
                    Ok(Example {
                        kind: e.kind,
                        text: checked_body(
                            &value,
                            At {
                                source: text,
                                span: &span,
                            },
                            || format!("an example of rule `{id}`"),
                        )?,
                    })
                })
                .collect::<Result<Vec<_>, PromptDocError>>()?;
            rules.push(Rule {
                id,
                when: r.when,
                body,
                examples,
            });
        }
        Ok(PromptDoc {
            header,
            rules,
            footer,
        })
    }

    /// This doc as TOML [`PromptDoc::parse`] reads back to it.
    pub fn to_toml(&self) -> Result<String, Error> {
        let block = |text: &str| {
            (!text.is_empty()).then(|| Block {
                text: text.to_owned(),
            })
        };
        let file = PromptFile {
            header: block(&self.header),
            rules: self
                .rules
                .iter()
                .map(|r| RuleEntry {
                    id: r.id.clone(),
                    when: r.when,
                    text: r.body.clone(),
                    examples: r.examples.clone(),
                })
                .collect(),
            footer: block(&self.footer),
        };
        toml::to_string(&file).map_err(Error::internal)
    }

    /// The Jinja template a session's prompt is rendered from: the header, then each rule whose `when` holds for
    /// `values` as a `<rule id>` block with its examples last, then the footer, one blank line between blocks.
    pub fn template(&self, values: &Values) -> Result<String, Error> {
        let mut blocks: Vec<String> = Vec::new();
        if !self.header.is_empty() {
            blocks.push(self.header.clone());
        }
        for rule in &self.rules {
            if let Some(when) = rule.when
                && !when.holds(values)?
            {
                continue;
            }
            let mut block = format!("<rule id=\"{}\">\n{}\n", rule.id, rule.body);
            for e in &rule.examples {
                let kind = e.kind.name();
                let sep = if e.text.contains('\n') { "\n" } else { "" };
                let _ = writeln!(
                    block,
                    "<example kind=\"{kind}\">{sep}{}{sep}</example>",
                    e.text
                );
            }
            block.push_str("</rule>");
            blocks.push(block);
        }
        if !self.footer.is_empty() {
            blocks.push(self.footer.clone());
        }
        if blocks.is_empty() {
            return Ok(String::new());
        }
        Ok(format!("{}\n", blocks.join("\n\n")))
    }

    pub fn rule_count(&self) -> RuleCount {
        let pair = |r: &&Rule| {
            [ExampleKind::Pass, ExampleKind::Fail]
                .iter()
                .all(|k| r.examples.iter().any(|e| e.kind == *k))
        };
        RuleCount {
            total: self.rules.len(),
            with_example_pair: self.rules.iter().filter(pair).count(),
        }
    }
}

/// `text`, a ruled prompt, rendered with `values`: what a session reads. `what` names the prompt in a refusal.
pub fn render_prompt(text: &str, values: &Values, what: &str) -> Result<String, Error> {
    let doc = PromptDoc::parse(text)
        .map_err(|e| Error::refused(format!("{what} does not parse: {e}")))?;
    render(&doc.template(values)?, values, what)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use crate::template::{TemplateValue, Values};

    use super::{
        Example, ExampleKind, PromptDoc, PromptDocError, Rule, RuleCount, When, has_tag_line,
        render_prompt,
    };

    fn values(user_named: bool) -> Values {
        [
            ("NAME".to_owned(), TemplateValue::Text("Ann".to_owned())),
            ("user_named".to_owned(), TemplateValue::Flag(user_named)),
        ]
        .into_iter()
        .collect()
    }

    const FULL: &str = r#"
[header]
text = '''
You are {{ NAME }}.
'''

[[rule]]
id = "change-nothing"
text = '''

You change nothing.
  Indented line kept.
'''

[[rule.example]]
kind = "pass"
text = '''Approve with a nit.'''

[[rule.example]]
kind = "fail"
text = '''
Push a fix
to save time.
'''

[[rule]]
id = "user-name"
when = "user_unnamed"
text = "Ask for the name."

[footer]
text = '''
Then stop.
'''
"#;

    #[test]
    fn a_full_prompt_reads_into_its_header_rules_examples_and_footer() {
        let doc = PromptDoc::parse(FULL).unwrap();
        assert_eq!(doc.header, "You are {{ NAME }}.");
        assert_eq!(doc.footer, "Then stop.");
        assert_eq!(
            doc.rules,
            vec![
                Rule {
                    id: "change-nothing".into(),
                    when: None,
                    body: "You change nothing.\n  Indented line kept.".into(),
                    examples: vec![
                        Example {
                            kind: ExampleKind::Pass,
                            text: "Approve with a nit.".into()
                        },
                        Example {
                            kind: ExampleKind::Fail,
                            text: "Push a fix\nto save time.".into()
                        },
                    ],
                },
                Rule {
                    id: "user-name".into(),
                    when: Some(When::UserUnnamed),
                    body: "Ask for the name.".into(),
                    examples: vec![],
                },
            ]
        );
        assert_eq!(
            doc.rule_count(),
            RuleCount {
                total: 2,
                with_example_pair: 1
            }
        );
    }

    #[test]
    fn a_doc_written_as_toml_reads_back_the_same() {
        let doc = PromptDoc::parse(FULL).unwrap();
        assert_eq!(PromptDoc::parse(&doc.to_toml().unwrap()).unwrap(), doc);
        let tricky = PromptDoc {
            header: "It's '''quoted''' and \\escaped \"\"\" here.".into(),
            rules: vec![],
            footer: String::new(),
        };
        assert_eq!(
            PromptDoc::parse(&tricky.to_toml().unwrap()).unwrap(),
            tricky
        );
    }

    #[test]
    fn a_rendered_prompt_puts_rules_in_tags_with_their_examples_last_and_header_and_footer_as_text()
    {
        assert_eq!(
            render_prompt(FULL, &values(false), "the prompt").unwrap(),
            "You are Ann.\n\n<rule id=\"change-nothing\">\nYou change nothing.\n  Indented line kept.\n<example \
             kind=\"pass\">Approve with a nit.</example>\n<example kind=\"fail\">\nPush a fix\nto save time.\n\
             </example>\n</rule>\n\n<rule id=\"user-name\">\nAsk for the name.\n</rule>\n\nThen stop.\n"
        );
    }

    #[test]
    fn a_rule_whose_flag_does_not_hold_is_left_out() {
        let named = render_prompt(FULL, &values(true), "the prompt").unwrap();
        assert!(!named.contains("user-name"), "{named}");
        assert!(named.ends_with("</rule>\n\nThen stop.\n"), "{named}");
    }

    #[test]
    fn what_toml_or_the_doc_cannot_hold_is_refused_saying_where() {
        let toml_refusal = |text: &str| match PromptDoc::parse(text).unwrap_err() {
            e @ PromptDocError::Toml { .. } => e.to_string(),
            other => panic!("{other:?}"),
        };
        assert!(toml_refusal("Plain prose, no TOML.").starts_with("line 1: "));
        assert!(
            toml_refusal("[[rule]]\nid = \"a\"\ntext = \"x\"\nwhen = \"sunny\"")
                .contains("user_unnamed")
        );
        assert!(toml_refusal("[[rule]]\nid = \"a\"\ntext = \"x\"\n[[rule.example]]\nkind = \"maybe\"\ntext = \"y\"")
            .contains("pass"));
        let unknown_key = toml_refusal("[[rule]]\nid = \"a\"\nbody = \"x\"");
        assert!(unknown_key.starts_with("line 3: "), "{unknown_key}");
        assert!(unknown_key.contains("body"), "{unknown_key}");
        let cases: &[(&str, PromptDocError)] = &[
            (
                "[[rule]]\nid = \"A b\"\ntext = \"x\"",
                PromptDocError::BadRuleId {
                    line: 2,
                    id: "A b".into(),
                },
            ),
            (
                "[[rule]]\nid = \"a\"\ntext = \"x\"\n[[rule]]\nid = \"a\"\ntext = \"y\"",
                PromptDocError::DuplicateRule {
                    line: 5,
                    id: "a".into(),
                },
            ),
            (
                "[[rule]]\nid = \"a\"\ntext = \"\\n  \\n\"",
                PromptDocError::EmptyText {
                    line: 3,
                    where_: "rule `a`".into(),
                },
            ),
            (
                "[[rule]]\nid = \"a\"\ntext = \"x\"\n[[rule.example]]\nkind = \"pass\"\ntext = \" \"",
                PromptDocError::EmptyText {
                    line: 6,
                    where_: "an example of rule `a`".into(),
                },
            ),
            (
                "[header]\ntext = \"<rule id=\\\"x\\\">\"",
                PromptDocError::TagLine {
                    line: 2,
                    where_: "the header".into(),
                },
            ),
            (
                "[[rule]]\nid = \"a\"\ntext = '''\nFine.\n</rule>\n'''",
                PromptDocError::TagLine {
                    line: 5,
                    where_: "rule `a`".into(),
                },
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(&PromptDoc::parse(text).unwrap_err(), expected, "{text}");
        }
    }

    #[test]
    fn a_refusal_names_the_prompt_and_the_line() {
        let refused = render_prompt(
            "[[rule]]\nid = \"a\"\ntext = \"\"",
            &values(true),
            "the Worker prompt",
        )
        .unwrap_err();
        assert_eq!(
            refused.message(),
            "the Worker prompt does not parse: line 3: rule `a` has no text"
        );
    }

    #[test]
    fn only_a_line_opening_a_rule_or_example_tag_is_a_tag_line() {
        for tagged in [
            "a\n<example kind=\"pass\">x</example>",
            "  </rule>",
            "<rule id=\"x\">",
        ] {
            assert!(has_tag_line(tagged), "{tagged}");
        }
        for plain in [
            "a <rule> mid-line",
            "<rules> are fine",
            "<name>`, <pid>",
            "<header>",
        ] {
            assert!(!has_tag_line(plain), "{plain}");
        }
    }
}
