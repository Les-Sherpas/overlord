//! Questions: the one way a session asks the user anything (`question`, [`crate::cli::question`]). A caller passes a
//! template and its fields, never HTML; the question is an ask of kind `question` holding the [`Question`] as JSON
//! (`store::asks::raise_question`), drawn in the Questions panel only. A question asked before questions left the chat
//! keeps its chat lens (template [`LENS_TEMPLATE`], its body [`render_html`], a read-only render). The web draws the card
//! natively from the [`Question`]; the user's answer is checked against it ([`answer_text`]) before it settles, then
//! reaches the asker as `[ask <id>]`.
//!
//! The templates: `go` (an irreversible action: what a yes sets going and how it is undone), `choice` (2 to 5 options,
//! one recommended), `multi` (2 to 8 independent decisions), `value` (a text, number or date only the user has),
//! `draft` (a text to send as the user: editable, Send or Hold) and `done` (a step only the user can do, with its
//! command, and a Done button).

use std::collections::BTreeSet;
use std::fmt::Write as _;

use overlord_core::Error;
use overlord_core::json::js_trim;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

use super::rules::{MAX_NOTE, MAX_TITLE, is_lens_id, js_len};
use super::templates::{escape, inline};

/// The lens template of a question's lens row kept from before questions left the chat; `lens set` refuses it as no
/// template, and an id such a row holds.
pub const LENS_TEMPLATE: &str = "question";

const MAX_CONTEXT_LINES: usize = 6;
const MAX_LINE: usize = 300;
const MAX_LABEL: usize = 60;
const MAX_WHY: usize = 200;
const MAX_DRAFT: usize = 8_000;
const MAX_COMMAND: usize = 2_000;
const MAX_ATTACHMENTS: usize = 10;

/// A question as its caller set it and the card draws it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Question {
    /// Its identity: kebab-case, the id `[ask <id>]` names; the same id again revises the open card.
    pub id: String,
    /// The question itself, one line.
    pub title: String,
    /// The facts the user needs, one line each, inline Markdown.
    pub context: Vec<String>,
    /// What the asker recommends and why.
    #[schema(required = true)]
    pub recommendation: Option<String>,
    #[serde(flatten)]
    pub kind: QuestionKind,
}

/// What a question asks, by template.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "template", rename_all = "snake_case")]
pub enum QuestionKind {
    /// An irreversible or external action: Go or Not now.
    Go {
        /// What a yes sets going.
        sets_going: String,
        /// How it is undone, or that it cannot be.
        reversal: String,
    },
    /// One of 2 to 5 options, one recommended.
    Choice {
        options: Vec<QuestionOption>,
        /// The id of the option the card preselects.
        recommended: String,
    },
    /// 2 to 8 independent decisions in one card.
    Multi { decisions: Vec<QuestionDecision> },
    /// A text, number or date only the user has.
    Value {
        label: String,
        input: QuestionInput,
        /// What the field holds before the user types.
        #[schema(required = true)]
        default: Option<String>,
    },
    /// A text to send as the user: editable, then Send or Hold.
    Draft {
        /// Where it goes and as whom.
        to: String,
        text: String,
        attachments: Vec<QuestionAttachment>,
    },
    /// A step only the user can do: its command, and a Done button.
    Done { command: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct QuestionOption {
    pub id: String,
    pub label: String,
    /// Why one would pick it.
    #[schema(required = true)]
    pub why: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct QuestionDecision {
    pub id: String,
    pub title: String,
    pub options: Vec<QuestionOption>,
    pub recommended: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct QuestionAttachment {
    pub name: String,
    /// An https link to it; none for a name alone.
    #[schema(required = true)]
    pub url: Option<String>,
}

/// The field a `value` question draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum QuestionInput {
    Text,
    Number,
    Date,
}

impl QuestionInput {
    pub fn parse(text: &str) -> Result<QuestionInput, Error> {
        match text {
            "text" => Ok(QuestionInput::Text),
            "number" => Ok(QuestionInput::Number),
            "date" => Ok(QuestionInput::Date),
            other => Err(Error::refused(format!(
                "`input` is `{other}`: text, number or date"
            ))),
        }
    }

    /// Why `value` does not fit this field, or none.
    fn problem(self, value: &str) -> Option<String> {
        match self {
            QuestionInput::Text => None,
            QuestionInput::Number => value
                .trim()
                .parse::<f64>()
                .is_err()
                .then(|| format!("`{value}` is no number")),
            QuestionInput::Date => value
                .trim()
                .parse::<jiff::civil::Date>()
                .is_err()
                .then(|| format!("`{value}` is no date: YYYY-MM-DD")),
        }
    }
}

/// The template names, as `question` takes them.
pub const TEMPLATES: [&str; 6] = ["go", "choice", "multi", "value", "draft", "done"];

impl QuestionKind {
    pub const fn template(&self) -> &'static str {
        match self {
            QuestionKind::Go { .. } => "go",
            QuestionKind::Choice { .. } => "choice",
            QuestionKind::Multi { .. } => "multi",
            QuestionKind::Value { .. } => "value",
            QuestionKind::Draft { .. } => "draft",
            QuestionKind::Done { .. } => "done",
        }
    }
}

/// `text` as one trimmed line of 1 to `max` units, or what is wrong with it naming `what`.
fn line(text: &str, max: usize, what: &str) -> Result<String, String> {
    let t = js_trim(text);
    if t.is_empty() {
        return Err(format!("{what} is empty"));
    }
    if t.contains('\n') {
        return Err(format!("{what} is more than one line"));
    }
    if js_len(t) > max {
        return Err(format!("{what} is over {max} characters: shorten it"));
    }
    Ok(t.to_owned())
}

/// A line of inline Markdown the card draws: [`line`], with every link an https one.
fn markdown_line(text: &str, max: usize, what: &str) -> Result<String, String> {
    let t = line(text, max, what)?;
    inline(&t).map_err(|e| format!("{what}: {e}"))?;
    Ok(t)
}

fn options_problem(
    options: &mut [QuestionOption],
    recommended: &mut String,
    at: &str,
) -> Result<(), String> {
    if !(2..=5).contains(&options.len()) {
        return Err(format!("{at}has {} options: give 2 to 5", options.len()));
    }
    let mut seen = BTreeSet::new();
    for (n, o) in options.iter_mut().enumerate() {
        let n = n + 1;
        if !is_lens_id(&o.id) {
            return Err(format!(
                "{at}option {n}'s id `{}` is not kebab-case: lowercase words joined by dashes",
                o.id
            ));
        }
        if !seen.insert(o.id.clone()) {
            return Err(format!("{at}option id `{}` is named twice", o.id));
        }
        o.label = line(&o.label, MAX_LABEL, &format!("{at}option {n}'s label"))?;
        o.why = o
            .why
            .as_deref()
            .map(|w| markdown_line(w, MAX_WHY, &format!("{at}option {n}'s why")))
            .transpose()?;
    }
    *recommended = js_trim(recommended).to_owned();
    if !seen.contains(recommended.as_str()) {
        return Err(format!(
            "{at}`recommended` is `{recommended}`, no option's id: name the option you recommend"
        ));
    }
    Ok(())
}

impl Question {
    /// The question trimmed and checked: what is wrong with it, naming the fix, else the question to keep.
    pub fn checked(mut self) -> Result<Question, Error> {
        self.check().map_err(Error::refused)?;
        Ok(self)
    }

    fn check(&mut self) -> Result<(), String> {
        if !is_lens_id(&self.id) {
            return Err(format!(
                "the id `{}` is not kebab-case: lowercase words joined by dashes, at most 64 characters, named after the decision",
                self.id
            ));
        }
        self.title = line(&self.title, MAX_TITLE, "the title")?;
        if self.context.len() > MAX_CONTEXT_LINES {
            return Err(format!(
                "`context` has {} lines: give the {MAX_CONTEXT_LINES} that matter",
                self.context.len()
            ));
        }
        for (n, c) in self.context.iter_mut().enumerate() {
            *c = markdown_line(c, MAX_LINE, &format!("context line {}", n + 1))?;
        }
        self.recommendation = self
            .recommendation
            .as_deref()
            .map(|r| markdown_line(r, MAX_LINE, "`recommendation`"))
            .transpose()?;
        match &mut self.kind {
            QuestionKind::Go {
                sets_going,
                reversal,
            } => {
                *sets_going = markdown_line(sets_going, MAX_LINE, "`sets_going`")?;
                *reversal = markdown_line(reversal, MAX_LINE, "`reversal`")?;
            }
            QuestionKind::Choice {
                options,
                recommended,
            } => options_problem(options, recommended, "")?,
            QuestionKind::Multi { decisions } => {
                if !(2..=8).contains(&decisions.len()) {
                    return Err(format!(
                        "`decisions` has {}: give 2 to 8 (one decision is a `choice`)",
                        decisions.len()
                    ));
                }
                let mut seen = BTreeSet::new();
                for (n, d) in decisions.iter_mut().enumerate() {
                    let n = n + 1;
                    if !is_lens_id(&d.id) {
                        return Err(format!("decision {n}'s id `{}` is not kebab-case", d.id));
                    }
                    if !seen.insert(d.id.clone()) {
                        return Err(format!("decision id `{}` is named twice", d.id));
                    }
                    if d.id == "note" {
                        return Err(
                            "a decision's id is never `note`, the answer's note: rename it"
                                .to_owned(),
                        );
                    }
                    d.title = markdown_line(&d.title, MAX_TITLE, &format!("decision {n}'s title"))?;
                    options_problem(
                        &mut d.options,
                        &mut d.recommended,
                        &format!("decision {n} "),
                    )?;
                }
            }
            QuestionKind::Value {
                label,
                input,
                default,
            } => {
                *label = line(label, MAX_TITLE, "`label`")?;
                if let Some(d) = default.as_deref().map(js_trim) {
                    if let Some(why) = input.problem(d) {
                        return Err(format!("`default`: {why}"));
                    }
                    *default = (!d.is_empty()).then(|| d.to_owned());
                }
            }
            QuestionKind::Draft {
                to,
                text,
                attachments,
            } => {
                *to = line(to, MAX_LINE, "`to`")?;
                if js_trim(text).is_empty() {
                    return Err("`text` is empty: give the draft to send".to_owned());
                }
                if js_len(text) > MAX_DRAFT {
                    return Err(format!("`text` is over {MAX_DRAFT} characters"));
                }
                if attachments.len() > MAX_ATTACHMENTS {
                    return Err(format!(
                        "{} attachments: at most {MAX_ATTACHMENTS}",
                        attachments.len()
                    ));
                }
                for a in attachments.iter_mut() {
                    a.name = line(&a.name, MAX_LINE, "an attachment's name")?;
                    if a.url.as_deref().is_some_and(|u| {
                        !u.starts_with("https://") || u.chars().any(char::is_whitespace)
                    }) {
                        return Err(format!(
                            "attachment `{}`: its link is no https link",
                            a.name
                        ));
                    }
                }
            }
            QuestionKind::Done { command } => {
                let c = js_trim(command);
                if c.is_empty() {
                    return Err(
                        "`command` is empty: give the command or step the user runs".to_owned()
                    );
                }
                if js_len(c) > MAX_COMMAND {
                    return Err(format!("`command` is over {MAX_COMMAND} characters"));
                }
                *command = c.to_owned();
            }
        }
        Ok(())
    }
}

/// An attachment as `question` takes it: `name`, or `name https://link`.
pub fn attachment_of(text: &str) -> QuestionAttachment {
    let t = js_trim(text);
    match t.rsplit_once(char::is_whitespace) {
        Some((name, url)) if url.starts_with("https://") => QuestionAttachment {
            name: js_trim(name).to_owned(),
            url: Some(url.to_owned()),
        },
        _ => QuestionAttachment {
            name: t.to_owned(),
            url: None,
        },
    }
}

/// Inline Markdown, checked when the question was kept: a line that no longer renders shows escaped.
fn md(text: &str) -> String {
    inline(text).unwrap_or_else(|_| escape(text))
}

/// The question as read-only HTML on the design-system kit's classes: its lens body, for any reader that does not draw
/// the card (no control; the card's buttons are the web's).
pub fn render_html(q: &Question) -> String {
    let mut html = format!(
        "<section class=\"ov-section\"><h2 class=\"ov-heading\">{}</h2>",
        escape(&q.title)
    );
    let rows = |items: &mut String, lines: &[String]| {
        if lines.is_empty() {
            return;
        }
        items.push_str("<ul class=\"ov-list\">");
        for l in lines {
            let _ = write!(
                items,
                "<li class=\"ov-row\"><span class=\"ov-row-title ov-row-prose\">{l}</span></li>"
            );
        }
        items.push_str("</ul>");
    };
    let context: Vec<String> = q.context.iter().map(|c| md(c)).collect();
    rows(&mut html, &context);
    let option_rows = |options: &[QuestionOption], recommended: &str| -> Vec<String> {
        options
            .iter()
            .map(|o| {
                let mut row = escape(&o.label);
                if o.id == recommended {
                    row.push_str(
                        " <span class=\"ov-badge\" data-tone=\"accent\">Recommended</span>",
                    );
                }
                if let Some(why) = &o.why {
                    let _ = write!(row, " — {}", md(why));
                }
                row
            })
            .collect()
    };
    match &q.kind {
        QuestionKind::Go {
            sets_going,
            reversal,
        } => {
            let _ = write!(
                html,
                "<p><span class=\"ov-label\">A yes sets going</span> {}</p><p><span class=\"ov-label\">Undo</span> {}</p>",
                md(sets_going),
                md(reversal)
            );
        }
        QuestionKind::Choice {
            options,
            recommended,
        } => rows(&mut html, &option_rows(options, recommended)),
        QuestionKind::Multi { decisions } => {
            for d in decisions {
                let _ = write!(html, "<p><strong>{}</strong></p>", md(&d.title));
                rows(&mut html, &option_rows(&d.options, &d.recommended));
            }
        }
        QuestionKind::Value { label, default, .. } => {
            let _ = write!(html, "<p><span class=\"ov-label\">{}</span>", escape(label));
            if let Some(d) = default {
                let _ = write!(html, " {}", escape(d));
            }
            html.push_str("</p>");
        }
        QuestionKind::Draft {
            to,
            text,
            attachments,
        } => {
            let _ = write!(
                html,
                "<p><span class=\"ov-label\">To</span> {}</p><pre>{}</pre>",
                escape(to),
                escape(text)
            );
            let names: Vec<String> = attachments
                .iter()
                .map(|a| match &a.url {
                    Some(url) => format!(
                        "<a class=\"ov-link\" href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">{}</a>",
                        escape(url),
                        escape(&a.name)
                    ),
                    None => escape(&a.name),
                })
                .collect();
            rows(&mut html, &names);
        }
        QuestionKind::Done { command } => {
            let _ = write!(html, "<pre><code>{}</code></pre>", escape(command));
        }
    }
    if let Some(r) = &q.recommendation {
        let _ = write!(
            html,
            "<p><span class=\"ov-badge\" data-tone=\"accent\">Recommended</span> {}</p>",
            md(r)
        );
    }
    html.push_str("</section>");
    html
}

/// A field of the answer as text; none when absent or null, refused when it is no string.
fn field<'a>(data: &'a Map<String, Value>, name: &str) -> Result<Option<&'a str>, Error> {
    match data.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(other) => Err(Error::refused(format!(
            "the answer's `{name}` is no text: {other}"
        ))),
    }
}

fn label_of<'a>(options: &'a [QuestionOption], id: &str) -> Option<&'a str> {
    options
        .iter()
        .find(|o| o.id == id)
        .map(|o| o.label.as_str())
}

/// The message the asker gets for the user's answer `data` to `q` (`None`: dismissed): `[ask <id>]`, what the user
/// chose in words, then the data as JSON. Refused, the ask left open, for data that does not answer `q`: an unknown
/// option or action, a missing decision, a value that does not fit its field, a note over [`MAX_NOTE`].
pub fn answer_text(q: &Question, data: Option<&Map<String, Value>>) -> Result<String, Error> {
    let marker = crate::store::asks::answer_marker(&q.id);
    let Some(data) = data else {
        return Ok(format!(
            "{marker} the user dismissed your question \"{}\" without answering it. Don't ask it again unless something changed.",
            q.title
        ));
    };
    let note = field(data, "note")?.map(js_trim).filter(|n| !n.is_empty());
    if note.is_some_and(|n| js_len(n) > MAX_NOTE) {
        return Err(Error::refused(format!(
            "the note is over {MAX_NOTE} characters"
        )));
    }
    let action = match &q.kind {
        QuestionKind::Multi { .. } => None,
        _ => field(data, "action")?,
    };
    let wrong = |what: String| {
        Err(Error::refused(format!(
            "that answer does not fit `{}`: {what}",
            q.id
        )))
    };
    let mut lines = Vec::new();
    match &q.kind {
        QuestionKind::Go { sets_going, .. } => match action {
            Some("go") => lines.push(format!("Go: {sets_going}")),
            Some("hold") => lines.push("Not now.".to_owned()),
            other => return wrong(format!("`action` is {other:?}, not go or hold")),
        },
        QuestionKind::Choice { options, .. } => {
            let choice = field(data, "choice")?.unwrap_or_default();
            let Some(label) = label_of(options, choice) else {
                return wrong(format!("`choice` `{choice}` is no option"));
            };
            lines.push(format!("Chose: {label} (`{choice}`)"));
        }
        QuestionKind::Multi { decisions } => {
            for d in decisions {
                let pick = field(data, &d.id)?.unwrap_or_default();
                let Some(label) = label_of(&d.options, pick) else {
                    return wrong(format!("decision `{}` has no option `{pick}`", d.id));
                };
                lines.push(format!("{} → {label} (`{pick}`)", d.title));
            }
            if let Some(extra) = data
                .keys()
                .find(|k| *k != "note" && !decisions.iter().any(|d| &d.id == *k))
            {
                return wrong(format!("`{extra}` is no decision"));
            }
        }
        QuestionKind::Value { label, input, .. } => {
            let value = js_trim(field(data, "value")?.unwrap_or_default());
            if value.is_empty() {
                return wrong("`value` is empty".to_owned());
            }
            if let Some(why) = input.problem(value) {
                return wrong(why);
            }
            lines.push(format!("{label}: {value}"));
        }
        QuestionKind::Draft { text, to, .. } => match action {
            Some("send") => {
                let sent = field(data, "text")?.unwrap_or(text);
                if js_trim(sent).is_empty() {
                    return wrong("`text` is empty".to_owned());
                }
                if js_len(sent) > MAX_DRAFT {
                    return wrong(format!("`text` is over {MAX_DRAFT} characters"));
                }
                let edited = if sent == text { "as drafted" } else { "edited" };
                lines.push(format!(
                    "Send to {to}, {edited}. Send exactly this text:\n{sent}"
                ));
            }
            Some("hold") => lines.push("Hold: do not send it.".to_owned()),
            other => return wrong(format!("`action` is {other:?}, not send or hold")),
        },
        QuestionKind::Done { .. } => match action {
            Some("done") => lines.push("Done.".to_owned()),
            other => return wrong(format!("`action` is {other:?}, not done")),
        },
    }
    if let Some(n) = note {
        lines.push(format!("Note: {n}"));
    }
    let pretty = serde_json::to_string_pretty(&Value::Object(data.clone()))
        .unwrap_or_else(|_| "{}".to_owned());
    Ok(format!(
        "{marker} the user answered \"{}\":\n{}\n\n```json\n{pretty}\n```",
        q.title,
        lines.join("\n")
    ))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::needless_pass_by_value
)]
mod tests {
    use super::*;
    use serde_json::json;

    fn question(kind: Value) -> Result<Question, Error> {
        let mut v = json!({"id": "release-13-2", "title": "Release 13.2.0?", "context": ["PR #257 is open"], "recommendation": null});
        if let (Some(o), Value::Object(k)) = (v.as_object_mut(), kind) {
            o.extend(k);
        }
        serde_json::from_value::<Question>(v).unwrap().checked()
    }

    fn data(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    #[test]
    fn every_template_reads_back_from_its_wire_json() {
        let cases = [
            json!({"template": "go", "sets_going": "the release", "reversal": "none"}),
            json!({"template": "choice", "options": [{"id": "a", "label": "A", "why": null}, {"id": "b", "label": "B", "why": "cheaper"}], "recommended": "a"}),
            json!({"template": "multi", "decisions": [
                {"id": "x", "title": "X?", "options": [{"id": "a", "label": "A", "why": null}, {"id": "b", "label": "B", "why": null}], "recommended": "a"},
                {"id": "y", "title": "Y?", "options": [{"id": "a", "label": "A", "why": null}, {"id": "b", "label": "B", "why": null}], "recommended": "b"}]}),
            json!({"template": "value", "label": "Budget", "input": "number", "default": "12"}),
            json!({"template": "draft", "to": "#releases", "text": "Shipped.", "attachments": [{"name": "a.png", "url": "https://x.test/a.png"}]}),
            json!({"template": "done", "command": "op signin"}),
        ];
        for (case, name) in cases.into_iter().zip(TEMPLATES) {
            let q = question(case).unwrap();
            assert_eq!(q.kind.template(), name);
            let wire = serde_json::to_value(&q).unwrap();
            assert_eq!(wire["template"], json!(name));
            assert_eq!(serde_json::from_value::<Question>(wire).unwrap(), q);
            assert!(render_html(&q).contains("Release 13.2.0?"));
        }
    }

    #[test]
    fn a_question_that_does_not_fit_its_template_is_refused_naming_the_fix() {
        let refused = |kind: Value| question(kind).unwrap_err().message().to_owned();
        assert!(refused(json!({"template": "choice", "options": [{"id": "a", "label": "A", "why": null}], "recommended": "a"})).contains("2 to 5"));
        assert!(refused(json!({"template": "choice", "options": [{"id": "a", "label": "A", "why": null}, {"id": "b", "label": "B", "why": null}], "recommended": "c"})).contains("recommended"));
        assert!(
            refused(json!({"template": "go", "sets_going": " ", "reversal": "none"}))
                .contains("sets_going")
        );
        assert!(
            refused(
                json!({"template": "value", "label": "When", "input": "date", "default": "soon"})
            )
            .contains("YYYY-MM-DD")
        );
        assert!(
            refused(json!({"template": "draft", "to": "x", "text": "", "attachments": []}))
                .contains("`text`")
        );
        assert!(refused(json!({"template": "draft", "to": "x", "text": "t", "attachments": [{"name": "a", "url": "http://x"}]})).contains("https"));
        let bad_id = serde_json::from_value::<Question>(json!({"id": "Bad Id", "title": "t", "context": [], "recommendation": null, "template": "done", "command": "x"})).unwrap().checked();
        assert!(bad_id.unwrap_err().message().contains("kebab"));
    }

    #[test]
    fn an_answer_is_worded_for_the_asker_and_one_that_does_not_fit_is_refused() {
        let go =
            question(json!({"template": "go", "sets_going": "the release", "reversal": "none"}))
                .unwrap();
        let text = answer_text(
            &go,
            Some(&data(json!({"action": "go", "note": "after lunch"}))),
        )
        .unwrap();
        assert!(text.starts_with("[ask release-13-2] the user answered \"Release 13.2.0?\":\nGo: the release\nNote: after lunch"), "{text}");
        assert!(answer_text(&go, Some(&data(json!({"action": "maybe"})))).is_err());
        assert!(answer_text(&go, None).unwrap().contains("dismissed"));

        let value = question(
            json!({"template": "value", "label": "Budget", "input": "number", "default": null}),
        )
        .unwrap();
        assert!(answer_text(&value, Some(&data(json!({"value": "ten"})))).is_err());
        assert!(
            answer_text(&value, Some(&data(json!({"value": "10.5"}))))
                .unwrap()
                .contains("Budget: 10.5")
        );

        let multi = question(json!({"template": "multi", "decisions": [
            {"id": "x", "title": "X?", "options": [{"id": "a", "label": "A", "why": null}, {"id": "b", "label": "B", "why": null}], "recommended": "a"},
            {"id": "y", "title": "Y?", "options": [{"id": "a", "label": "A", "why": null}, {"id": "b", "label": "B", "why": null}], "recommended": "b"}]})).unwrap();
        assert!(
            answer_text(&multi, Some(&data(json!({"x": "a"})))).is_err(),
            "every decision is answered"
        );
        assert!(
            answer_text(&multi, Some(&data(json!({"x": "a", "y": "b", "z": "a"})))).is_err(),
            "no unknown decision"
        );
        let both = answer_text(&multi, Some(&data(json!({"x": "a", "y": "b"})))).unwrap();
        assert!(both.contains("X? → A (`a`)\nY? → B (`b`)"), "{both}");

        let draft = question(
            json!({"template": "draft", "to": "#releases", "text": "Shipped.", "attachments": []}),
        )
        .unwrap();
        let sent = answer_text(
            &draft,
            Some(&data(json!({"action": "send", "text": "Shipped 13.2."}))),
        )
        .unwrap();
        assert!(
            sent.contains("edited. Send exactly this text:\nShipped 13.2."),
            "{sent}"
        );
        let long_note = "n".repeat(MAX_NOTE + 1);
        assert!(
            answer_text(
                &draft,
                Some(&data(json!({"action": "hold", "note": long_note})))
            )
            .is_err()
        );
    }

    #[test]
    fn an_attachment_is_a_name_with_an_optional_https_link() {
        assert_eq!(
            attachment_of("shot.png https://x.test/shot.png"),
            QuestionAttachment {
                name: "shot.png".into(),
                url: Some("https://x.test/shot.png".into())
            }
        );
        assert_eq!(
            attachment_of("notes.md"),
            QuestionAttachment {
                name: "notes.md".into(),
                url: None
            }
        );
    }
}
