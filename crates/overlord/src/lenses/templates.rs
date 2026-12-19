//! Ready-made lenses: a template renders a JSON object of fields into HTML on the design-system kit's classes, every
//! field escaped, so a caller passes `template` and `fields` instead of writing HTML. A lens with a template and a
//! refresh script renders each run's stdout (a JSON object of the same fields) through it. Add a template by adding a
//! row to [`TEMPLATES`].

use std::fmt::Write as _;

use overlord_core::Error;
use serde_json::{Map, Value};

type Fields = Map<String, Value>;

/// One template: its name, a line on what it shows, its fields (name, what it holds; `?` ends an optional one's name)
/// and its renderer, which answers why the fields do not fit.
#[derive(Debug, Clone, Copy)]
pub struct Template {
    pub name: &'static str,
    pub about: &'static str,
    pub fields: &'static [(&'static str, &'static str)],
    pub render: fn(&Fields) -> Result<String, String>,
}

/// Every template, by name.
pub const TEMPLATES: &[Template] = &[
    Template {
        name: "stat",
        about: "one number with its label, and an optional line under it",
        fields: &[
            ("value", "the number or short text shown large"),
            ("label", "what it counts"),
            ("note?", "one line under it"),
        ],
        render: render_stat,
    },
    Template {
        name: "list",
        about: "rows, each a title and an optional meta text on the right",
        fields: &[
            (
                "rows",
                "a list of {title, meta?, href?}; href an https link",
            ),
            ("empty?", "what shows when there is no row"),
        ],
        render: render_list,
    },
    Template {
        name: "card",
        about: "a short text in Markdown (paragraphs, **bold**, `code`, - lists, [label](https://…) links), an optional list under it and an optional note",
        fields: &[
            ("text", "the Markdown text"),
            ("items?", "a list of strings, one row each"),
            ("note?", "one muted line at the end"),
        ],
        render: render_card,
    },
    Template {
        name: "decision",
        about: "a question to the user with its context and your recommendation; pass the choices as the lens's `actions` (chat, main session)",
        fields: &[
            ("question", "the question, one line"),
            (
                "context?",
                "a list of strings: the facts the choice rests on",
            ),
            ("recommendation?", "what you advise and why, one line"),
        ],
        render: render_decision,
    },
    Template {
        name: "status",
        about: "a toned status with its lines and an optional link",
        fields: &[
            ("tone", "info, warn, danger or ok"),
            (
                "lines",
                "a list of strings, one line each, the first the headline",
            ),
            ("link?", "{label, href}; href an https link"),
        ],
        render: render_status,
    },
];

/// The template named `name`.
pub fn template(name: &str) -> Option<&'static Template> {
    TEMPLATES.iter().find(|t| t.name == name)
}

/// The template names, for a refusal.
pub fn names() -> String {
    TEMPLATES
        .iter()
        .map(|t| t.name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// `fields` rendered by template `name`. Refused naming the templates for an unknown name, and the template's fields
/// when they do not fit.
pub fn render(name: &str, fields: &Fields) -> Result<String, Error> {
    let Some(t) = template(name) else {
        return Err(Error::refused(format!(
            "no lens template `{name}`: the templates are {}",
            names()
        )));
    };
    (t.render)(fields).map_err(|why| {
        let wanted = t
            .fields
            .iter()
            .map(|(f, what)| format!("{f} ({what})"))
            .collect::<Vec<_>>()
            .join(", ");
        Error::refused(format!("template `{name}`: {why}; its fields: {wanted}"))
    })
}

/// `text` safe inside HTML text and attribute values.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// A field as text: a string as is, a number or a boolean as JSON writes it; none when absent or null.
fn text(fields: &Fields, name: &str) -> Result<Option<String>, String> {
    match fields.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(v @ (Value::Number(_) | Value::Bool(_))) => Ok(Some(v.to_string())),
        Some(_) => Err(format!("`{name}` is no text")),
    }
}

fn required(fields: &Fields, name: &str) -> Result<String, String> {
    text(fields, name)?.ok_or_else(|| format!("`{name}` is missing"))
}

fn render_stat(fields: &Fields) -> Result<String, String> {
    let value = required(fields, "value")?;
    let label = required(fields, "label")?;
    let mut html = format!(
        "<div class=\"ov-stat\"><span class=\"ov-stat-count\">{}</span> <span class=\"ov-label\">{}</span></div>",
        escape(&value),
        escape(&label)
    );
    if let Some(note) = text(fields, "note")? {
        let _ = write!(html, "<p class=\"ov-label\">{}</p>", escape(&note));
    }
    Ok(html)
}

fn render_list(fields: &Fields) -> Result<String, String> {
    let rows = match fields.get("rows") {
        Some(Value::Array(rows)) => rows,
        None => return Err("`rows` is missing".to_owned()),
        Some(_) => return Err("`rows` is no list".to_owned()),
    };
    if rows.is_empty() {
        let empty = text(fields, "empty")?.unwrap_or_else(|| "Nothing yet.".to_owned());
        return Ok(format!("<p class=\"ov-label\">{}</p>", escape(&empty)));
    }
    let mut html = String::from("<ul class=\"ov-list\">");
    for (at, row) in rows.iter().enumerate() {
        let Some(row) = row.as_object() else {
            return Err(format!("row {} is no object", at + 1));
        };
        let title = required(row, "title").map_err(|e| format!("row {}: {e}", at + 1))?;
        let title = match text(row, "href")? {
            Some(href) if href.starts_with("https://") => format!(
                "<a class=\"ov-link\" href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">{}</a>",
                escape(&href),
                escape(&title)
            ),
            Some(_) => return Err(format!("row {}: `href` is no https link", at + 1)),
            None => escape(&title),
        };
        let _ = write!(
            html,
            "<li class=\"ov-row\"><span class=\"ov-row-title\">{title}</span>"
        );
        if let Some(meta) = text(row, "meta")? {
            let _ = write!(html, "<span class=\"ov-row-meta\">{}</span>", escape(&meta));
        }
        html.push_str("</li>");
    }
    html.push_str("</ul>");
    Ok(html)
}

/// A field that is a list of strings (numbers and booleans as text); empty when absent.
fn strings(fields: &Fields, name: &str) -> Result<Vec<String>, String> {
    match fields.get(name) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(items)) => items
            .iter()
            .enumerate()
            .map(|(at, item)| match item {
                Value::String(s) => Ok(s.clone()),
                v @ (Value::Number(_) | Value::Bool(_)) => Ok(v.to_string()),
                _ => Err(format!("`{name}` item {} is no text", at + 1)),
            })
            .collect(),
        Some(_) => Err(format!("`{name}` is no list of texts")),
    }
}

/// `href` as a safe attribute value: an https link without whitespace.
fn https(href: &str) -> Option<String> {
    (href.starts_with("https://") && !href.chars().any(char::is_whitespace)).then(|| escape(href))
}

fn link(label: &str, href: &str) -> String {
    format!(
        "<a class=\"ov-link\" href=\"{href}\" target=\"_blank\" rel=\"noopener noreferrer\">{}</a>",
        escape(label)
    )
}

/// `raw` as inline HTML: `code`, **bold**, *italic* and [label](https://…); every other character escaped. A link that is no
/// https link is refused, never drawn.
fn inline(raw: &str) -> Result<String, String> {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        if c == '`'
            && let Some(end) = rest[1..].find('`').filter(|end| *end > 0)
        {
            let _ = write!(out, "<code>{}</code>", escape(&rest[1..=end]));
            rest = &rest[end + 2..];
        } else if let Some(after) = rest.strip_prefix("**")
            && let Some(end) = after.find("**").filter(|end| *end > 0)
        {
            let _ = write!(out, "<strong>{}</strong>", inline(&after[..end])?);
            rest = &after[end + 2..];
        } else if c == '*'
            && let Some(after) = rest.strip_prefix('*')
            && !after.starts_with(|n: char| n.is_whitespace() || n == '*')
            && let Some(end) = after
                .find('*')
                .filter(|end| *end > 0 && !after[..*end].ends_with(char::is_whitespace))
        {
            let _ = write!(out, "<em>{}</em>", inline(&after[..end])?);
            rest = &after[end + 1..];
        } else if c == '['
            && let Some(mid) = rest.find("](")
            && let Some(end) = rest[mid + 2..].find(')')
        {
            let label = &rest[1..mid];
            let href = &rest[mid + 2..mid + 2 + end];
            let Some(href) = https(href) else {
                return Err(format!("the link `{href}` is no https link"));
            };
            out.push_str(&link(label, &href));
            rest = &rest[mid + 3 + end..];
        } else {
            let mut buf = [0; 4];
            out.push_str(&escape(c.encode_utf8(&mut buf)));
            rest = &rest[c.len_utf8()..];
        }
    }
    Ok(out)
}

/// Prose rows: wrap to as many lines as they need, Markdown inline like `text`.
fn rows(items: &[String]) -> Result<String, String> {
    let mut html = String::from("<ul class=\"ov-list\">");
    for item in items {
        let item = inline(item)?;
        let _ = write!(
            html,
            "<li class=\"ov-row\"><span class=\"ov-row-title ov-row-prose\">{item}</span></li>"
        );
    }
    html.push_str("</ul>");
    Ok(html)
}

/// The Markdown subset as blocks: a paragraph per blank-line-separated block, a list for a block of `- ` or `* ` lines.
fn markdown(text: &str) -> Result<String, String> {
    let mut html = String::new();
    for block in text.split("\n\n") {
        let lines: Vec<&str> = block
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if lines.is_empty() {
            continue;
        }
        let bullets: Option<Vec<String>> = lines
            .iter()
            .map(|l| {
                l.strip_prefix("- ")
                    .or_else(|| l.strip_prefix("* "))
                    .map(|item| item.trim().to_owned())
            })
            .collect();
        match bullets {
            Some(items) => html.push_str(&rows(&items)?),
            None => {
                let _ = write!(html, "<p>{}</p>", inline(&lines.join(" "))?);
            }
        }
    }
    Ok(html)
}

fn render_card(fields: &Fields) -> Result<String, String> {
    let markup = required(fields, "text")?;
    let mut html = format!("<section class=\"ov-section\">{}", markdown(&markup)?);
    let items = strings(fields, "items")?;
    if !items.is_empty() {
        html.push_str(&rows(&items)?);
    }
    if let Some(note) = text(fields, "note")? {
        let _ = write!(html, "<p class=\"ov-label\">{}</p>", escape(&note));
    }
    html.push_str("</section>");
    Ok(html)
}

fn render_decision(fields: &Fields) -> Result<String, String> {
    let question = required(fields, "question")?;
    let mut html = format!(
        "<section class=\"ov-section\"><h2 class=\"ov-heading\">{}</h2>",
        escape(&question)
    );
    let context = strings(fields, "context")?;
    if !context.is_empty() {
        html.push_str(&rows(&context)?);
    }
    if let Some(advice) = text(fields, "recommendation")? {
        let _ = write!(
            html,
            "<p><span class=\"ov-badge\" data-tone=\"accent\">Recommended</span> {}</p>",
            escape(&advice)
        );
    }
    html.push_str("</section>");
    Ok(html)
}

fn render_status(fields: &Fields) -> Result<String, String> {
    let tone = match required(fields, "tone")?.as_str() {
        "info" => "info",
        "warn" => "warn",
        "danger" => "destructive",
        "ok" => "ok",
        other => return Err(format!("`tone` is `{other}`: info, warn, danger or ok")),
    };
    let lines = strings(fields, "lines")?;
    let Some((headline, others)) = lines.split_first() else {
        return Err("`lines` holds no line".to_owned());
    };
    let mut html = format!(
        "<section class=\"ov-section\"><p><span class=\"ov-badge\" data-tone=\"{tone}\">{}</span></p>",
        escape(headline)
    );
    for line in others {
        let _ = write!(html, "<p>{}</p>", escape(line));
    }
    match fields.get("link") {
        None | Some(Value::Null) => {}
        Some(Value::Object(link_fields)) => {
            let label = required(link_fields, "label").map_err(|e| format!("link: {e}"))?;
            let href = required(link_fields, "href").map_err(|e| format!("link: {e}"))?;
            let href = https(&href).ok_or("link: `href` is no https link")?;
            let _ = write!(html, "<p>{}</p>", link(&label, &href));
        }
        Some(_) => return Err("`link` is no object of {label, href}".to_owned()),
    }
    html.push_str("</section>");
    Ok(html)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fields(v: Value) -> Fields {
        let Value::Object(map) = v else {
            panic!("fields are an object")
        };
        map
    }

    #[test]
    fn a_stat_escapes_what_it_shows() {
        let html = render(
            "stat",
            &fields(json!({"value": 3, "label": "<b>deploys</b>"})),
        )
        .unwrap();
        assert_eq!(
            html,
            "<div class=\"ov-stat\"><span class=\"ov-stat-count\">3</span> <span class=\"ov-label\">&lt;b&gt;deploys&lt;/b&gt;</span></div>"
        );
    }

    #[test]
    fn a_list_draws_rows_links_and_its_empty_line() {
        let html = render(
            "list",
            &fields(json!({"rows": [{"title": "a\"b", "meta": "2h", "href": "https://x.test/1"}, {"title": "c"}]})),
        )
        .unwrap();
        assert!(html.contains("href=\"https://x.test/1\""), "{html}");
        assert!(
            html.contains("a&quot;b") && html.contains("<span class=\"ov-row-meta\">2h</span>"),
            "{html}"
        );
        assert_eq!(
            render("list", &fields(json!({"rows": [], "empty": "None"}))).unwrap(),
            "<p class=\"ov-label\">None</p>"
        );
    }

    #[test]
    fn unfit_fields_and_unknown_templates_are_refused_naming_the_fix() {
        let e = render("stat", &fields(json!({"value": 1}))).unwrap_err();
        assert!(
            e.message().contains("`label` is missing") && e.message().contains("its fields"),
            "{}",
            e.message()
        );
        let e = render(
            "list",
            &fields(json!({"rows": [{"title": "t", "href": "javascript:x"}]})),
        )
        .unwrap_err();
        assert!(e.message().contains("no https link"), "{}", e.message());
        let e = render("nope", &Fields::new()).unwrap_err();
        assert!(e.message().contains("stat, list"), "{}", e.message());
    }

    #[test]
    fn a_card_draws_markdown_lists_and_items_and_escapes_the_rest() {
        let html = render(
            "card",
            &fields(json!({
                "text": "Plan **ready**, run `ov <x>`.\n\n- one [docs](https://x.test/a?b=1&c=2)\n- two",
                "items": ["a<b"],
                "note": "5 min"
            })),
        )
        .unwrap();
        assert!(html.contains("<strong>ready</strong>"), "{html}");
        assert!(html.contains("<code>ov &lt;x&gt;</code>"), "{html}");
        assert!(
            html.contains("href=\"https://x.test/a?b=1&amp;c=2\""),
            "{html}"
        );
        assert!(
            html.contains(
                "<li class=\"ov-row\"><span class=\"ov-row-title ov-row-prose\">two</span></li>"
            ),
            "{html}"
        );
        assert!(
            html.contains("a&lt;b") && html.contains("<p class=\"ov-label\">5 min</p>"),
            "{html}"
        );
        let raw = render(
            "card",
            &fields(json!({"text": "<script>alert(1)</script>"})),
        )
        .unwrap();
        assert!(!raw.contains("<script>"), "{raw}");
    }

    #[test]
    fn card_items_and_text_render_bold_italic_and_code_in_wrapping_rows() {
        let html = render(
            "card",
            &fields(json!({
                "text": "A *slow* and **sure** `run`, 2 * 3 * 4",
                "items": ["B2 · **chosen**, *built*: `force` sim, a very long sentence that must wrap"]
            })),
        )
        .unwrap();
        assert!(
            html.contains(
                "<p>A <em>slow</em> and <strong>sure</strong> <code>run</code>, 2 * 3 * 4</p>"
            ),
            "{html}"
        );
        assert!(
            html.contains("<span class=\"ov-row-title ov-row-prose\">B2 · <strong>chosen</strong>, <em>built</em>: <code>force</code> sim,"),
            "{html}"
        );
    }

    #[test]
    fn a_decision_names_its_question_context_and_recommendation() {
        let html = render(
            "decision",
            &fields(json!({"question": "Ship \"v2\"?", "context": ["CI green"], "recommendation": "Ship it"})),
        )
        .unwrap();
        assert!(
            html.contains("<h2 class=\"ov-heading\">Ship &quot;v2&quot;?</h2>"),
            "{html}"
        );
        assert!(
            html.contains("CI green") && html.contains("Recommended</span> Ship it"),
            "{html}"
        );
    }

    #[test]
    fn a_status_has_a_tone_lines_and_a_safe_link() {
        let html = render(
            "status",
            &fields(json!({"tone": "danger", "lines": ["Down", "since 9:00"], "link": {"label": "Board", "href": "https://x.test"}})),
        )
        .unwrap();
        assert!(
            html.contains("data-tone=\"destructive\">Down</span>"),
            "{html}"
        );
        assert!(
            html.contains("<p>since 9:00</p>") && html.contains("href=\"https://x.test\""),
            "{html}"
        );
    }

    #[test]
    fn the_new_templates_refuse_unsafe_links_and_name_the_missing_field() {
        let refused = |template: &str, v: Value| {
            render(template, &fields(v))
                .unwrap_err()
                .message()
                .to_owned()
        };
        assert!(refused("card", json!({})).contains("`text` is missing"));
        assert!(
            refused("card", json!({"text": "[x](javascript:alert(1))"})).contains("no https link")
        );
        assert!(refused("card", json!({"text": "[x](http://x.test)"})).contains("no https link"));
        assert!(refused("decision", json!({"context": []})).contains("`question` is missing"));
        assert!(
            refused("decision", json!({"question": "q", "context": "no list"}))
                .contains("no list of texts")
        );
        assert!(refused("status", json!({"lines": ["a"]})).contains("`tone` is missing"));
        assert!(
            refused("status", json!({"tone": "loud", "lines": ["a"]}))
                .contains("info, warn, danger or ok")
        );
        assert!(refused("status", json!({"tone": "ok", "lines": []})).contains("holds no line"));
        assert!(
            refused("status", json!({"tone": "ok", "lines": ["a"], "link": {"label": "l", "href": "javascript:x"}}))
                .contains("no https link")
        );
    }

    /// Every template's output passes the design-system kit lint (no inline colour, length or own token).
    #[test]
    fn every_template_s_output_passes_the_kit_lint() {
        let samples = [
            (
                "stat",
                json!({"value": 3, "label": "deploys", "note": "this week"}),
            ),
            (
                "list",
                json!({"rows": [{"title": "a", "meta": "2h", "href": "https://x.test"}]}),
            ),
            (
                "card",
                json!({"text": "Hi **you**\n\n- a\n- b", "items": ["x"], "note": "n"}),
            ),
            (
                "decision",
                json!({"question": "Go?", "context": ["a"], "recommendation": "yes"}),
            ),
            (
                "status",
                json!({"tone": "warn", "lines": ["a", "b"], "link": {"label": "l", "href": "https://x.test"}}),
            ),
        ];
        assert_eq!(
            samples.len(),
            TEMPLATES.len(),
            "a template without a sample"
        );
        for (name, sample) in samples {
            let html = render(name, &fields(sample)).unwrap();
            assert_eq!(
                crate::plugins::lint::lint_lens_html(&html),
                vec![],
                "{name}: {html}"
            );
        }
    }
}
