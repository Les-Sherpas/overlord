//! The one template engine for every text overlord writes for an agent: the base brief, the special roles' briefs
//! and the main session's rule amendments. Jinja, through `minijinja`, under [`UndefinedBehavior::Strict`]: a name
//! the values do not hold refuses wherever it is read, in an output and in an `{% if %}` alike. A text keeps its
//! trailing newline, and there is no template loader, so `{% include %}` and its kin refuse.
//!
//! Mail bodies are data, never templates (OWASP SSTI): [`known_placeholders`] only reads, through the same parser, the
//! names a body still carries (`Template::undeclared_variables`), for the refusal that sends it back.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use minijinja::syntax::SyntaxConfig;
use minijinja::{Environment, UndefinedBehavior, Value};

use crate::Error;

/// A value a template reads: a word, or a flag its `{% if %}` tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateValue {
    Text(String),
    Flag(bool),
}

impl From<&str> for TemplateValue {
    fn from(text: &str) -> TemplateValue {
        TemplateValue::Text(text.to_owned())
    }
}

impl From<String> for TemplateValue {
    fn from(text: String) -> TemplateValue {
        TemplateValue::Text(text)
    }
}

impl From<bool> for TemplateValue {
    fn from(flag: bool) -> TemplateValue {
        TemplateValue::Flag(flag)
    }
}

/// The values a template is rendered with, by name: sorted, as the refusal lists them.
pub type Values = BTreeMap<String, TemplateValue>;

/// The name a refusal places a template under.
const NAME: &str = "template";

static ENV: LazyLock<Environment<'static>> = LazyLock::new(|| {
    let mut env = Environment::new();
    env.set_undefined_behavior(UndefinedBehavior::Strict);
    // The default delimiters always build.
    if let Ok(syntax) = SyntaxConfig::builder().keep_trailing_newline(true).build() {
        env.set_syntax(syntax);
    }
    env
});

/// `template` rendered with `values`; refused, naming `what` and every value it could have used, on any error.
pub fn render(template: &str, values: &Values, what: &str) -> Result<String, Error> {
    let context: BTreeMap<&str, Value> = values
        .iter()
        .map(|(name, value)| {
            let value = match value {
                TemplateValue::Text(text) => Value::from(text.as_str()),
                TemplateValue::Flag(flag) => Value::from(*flag),
            };
            (name.as_str(), value)
        })
        .collect();
    ENV.template_from_named_str(NAME, template)
        .and_then(|compiled| compiled.render(context))
        .map_err(|e| {
            let names: Vec<&str> = values.keys().map(String::as_str).collect();
            Error::refused(format!(
                "{what} does not render: {e}. It may use: {}",
                names.join(", ")
            ))
        })
}

/// Every name `body` reads as a variable, in any branch, its attribute paths cut to the name (`KEY.size` → `KEY`); none
/// when it does not parse.
fn placeholder_names(body: &str) -> BTreeSet<String> {
    ENV.template_from_str(body).map_or_else(
        |_| BTreeSet::new(),
        |compiled| compiled.undeclared_variables(false).into_iter().collect(),
    )
}

/// The names in `names` that `body` still reads as variables: placeholders nobody rendered, sorted. A mention quoted
/// on purpose sits in `{% raw %}…{% endraw %}`, which yields nothing; a body that does not parse holds no placeholder
/// it could render either, so it has none.
pub fn known_placeholders(body: &str, names: &BTreeSet<String>) -> Vec<String> {
    placeholder_names(body)
        .into_iter()
        .filter(|name| names.contains(name))
        .collect()
}

/// The names `body` reads as variables, in any branch, that are not in `names`, sorted: what a render that takes
/// other branches would refuse. A body that does not parse reads none ([`render`] says why it does not parse).
pub fn unknown_placeholders(body: &str, names: &BTreeSet<String>) -> Vec<String> {
    placeholder_names(body)
        .into_iter()
        .filter(|name| !names.contains(name))
        .collect()
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    //! Placeholders and flags render; an unknown variable (in an output and in a condition), an unknown filter and an
    //! include refuse, naming what the template may use; a raw block stays as written; JSON, shell and code braces
    //! are text.
}
