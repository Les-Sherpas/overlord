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
}
