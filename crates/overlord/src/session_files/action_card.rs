//! The one rule for an action card, the `card` tool's: a title, an optional HTML body the web draws in a sandboxed
//! frame, and no action or 2 to 3 host-drawn buttons, exactly one of them the default. The store refuses what it
//! refuses (`store::asks::raise_card`), and the transcript draws a `card` call only when it accepts it. The extension
//! (`extension/overlord-card.ts`) and the web (`packages/core/src/chat/action-card.ts`) hold their own copies, kept in
//! step by the `action_card` rows of `overlord-core/tests/fixtures/lead-rules.json`. Named `ActionCard` because
//! `card` already means a ticket card (`ticket_card`) and a booldeck's `<card>`.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use overlord_core::json::{js_trim, stringify};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

/// The tool's name.
pub const CARD: &str = "card";
/// UTF-16 units of a card's id and an action's id.
pub const MAX_ID: usize = 64;
/// UTF-16 units of a title, trimmed.
pub const MAX_TITLE: usize = 120;
/// UTF-16 units of a body.
pub const MAX_BODY: usize = 65_536;
/// UTF-16 units of an action's label, trimmed.
const MAX_LABEL: usize = 40;
/// UTF-16 units of the note the user may add to their choice.
pub const MAX_NOTE: usize = 4_000;

/// One host-drawn button.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct CardAction {
    pub id: String,
    pub label: String,
    /// The recommended action: drawn as the primary button.
    pub default: bool,
    /// An action that destroys or cannot be undone: drawn as a destructive button.
    pub danger: bool,
}

/// What a `card` call shows. `id` is the card's own when the call named one, else the tool call's: a card raised again
/// with the same id revises the open one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ActionCard {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub body: Option<String>,
    #[serde(default)]
    #[schema(required = true)]
    pub actions: Vec<CardAction>,
}

impl ActionCard {
    pub fn action(&self, id: &str) -> Option<&CardAction> {
        self.actions.iter().find(|a| a.id == id)
    }
}

static KEBAB: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9]+(?:-[a-z0-9]+)*$").ok());

/// A text's length as the web counts it: UTF-16 units.
pub fn js_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// A card id: lowercase words joined by dashes, at most [`MAX_ID`] units.
pub fn is_card_id(id: &str) -> bool {
    js_len(id) <= MAX_ID && KEBAB.as_ref().is_some_and(|re| re.is_match(id))
}

fn is_id(value: &Value) -> bool {
    value.as_str().is_some_and(is_card_id)
}

fn flag_problem(action: &Map<String, Value>, at: usize, name: &str) -> Option<String> {
    match action.get(name) {
        None | Some(Value::Bool(_)) => None,
        Some(_) => Some(format!(
            "action {at}'s {name} is no boolean: pass true or false"
        )),
    }
}

fn action_problem(action: &Value, at: usize) -> Option<String> {
    let Some(action) = action.as_object() else {
        return Some(format!(
            "action {at} is no object: pass {{id, label, default?, danger?}}"
        ));
    };
    let id = action.get("id").unwrap_or(&Value::Null);
    if !is_id(id) {
        return Some(format!(
            "action {at}'s id {} is not kebab-case: use lowercase words joined by dashes, at most {MAX_ID} characters",
            stringify(id)
        ));
    }
    let label = action.get("label").and_then(Value::as_str).map(js_trim);
    match label {
        None | Some("") => {
            return Some(format!(
                "action {at} has no label: give it the button's words"
            ));
        }
        Some(label) if js_len(label) > MAX_LABEL => {
            return Some(format!(
                "action {at}'s label is over {MAX_LABEL} characters: shorten it"
            ));
        }
        Some(_) => {}
    }
    flag_problem(action, at, "default").or_else(|| flag_problem(action, at, "danger"))
}

fn actions_problem(actions: &Value) -> Option<String> {
    let Some(list) = actions.as_array() else {
        return Some("actions is no list: pass [] or 2 to 3 actions".to_owned());
    };
    if list.len() == 1 || list.len() > 3 {
        return Some(format!(
            "a card has no action or 2 to 3 actions, not {}: add or drop actions",
            list.len()
        ));
    }
    if let Some(problem) = list
        .iter()
        .enumerate()
        .find_map(|(at, a)| action_problem(a, at + 1))
    {
        return Some(problem);
    }
    let mut seen = BTreeSet::new();
    for a in list {
        let id = a.get("id").and_then(Value::as_str).unwrap_or("");
        if !seen.insert(id) {
            return Some(format!(
                "the action id \"{id}\" is named twice: give each action its own id"
            ));
        }
    }
    let defaults = list
        .iter()
        .filter(|a| a.get("default") == Some(&Value::Bool(true)))
        .count();
    if !list.is_empty() && defaults != 1 {
        return Some(format!(
            "a card with actions has exactly one default, not {defaults}: mark the recommended action \"default\": true"
        ));
    }
    None
}

/// Why a `card` call's arguments are not shown, or `None` when they are. Each reason names the fix.
pub fn action_card_problem(args: &Map<String, Value>) -> Option<String> {
    if let Some(id) = args.get("id")
        && !is_id(id)
    {
        return Some(format!(
            "the id {} is not kebab-case: use lowercase words joined by dashes, at most {MAX_ID} characters",
            stringify(id)
        ));
    }
    match args.get("title").and_then(Value::as_str).map(js_trim) {
        None | Some("") => {
            return Some("the card has no title: give it one of 1 to 120 characters".to_owned());
        }
        Some(title) if js_len(title) > MAX_TITLE => {
            return Some(format!(
                "the title is over {MAX_TITLE} characters: shorten it and put the rest in the body"
            ));
        }
        Some(_) => {}
    }
    match args.get("body") {
        Some(Value::String(body)) if js_len(body) > MAX_BODY => {
            return Some(format!(
                "the body is over {MAX_BODY} characters: cut it, and inline no large image"
            ));
        }
        None | Some(Value::String(_)) => {}
        Some(_) => {
            return Some("the body is no string: pass the card's HTML as one string".to_owned());
        }
    }
    args.get("actions").and_then(actions_problem)
}

/// The card a `card` call `call` shows; `None` when the rule refuses its arguments.
pub fn action_card_of(args: Option<&Map<String, Value>>, call: &str) -> Option<ActionCard> {
    let args = args?;
    if action_card_problem(args).is_some() {
        return None;
    }
    let text = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").to_owned();
    let actions = args
        .get("actions")
        .and_then(Value::as_array)
        .map_or_default(|list| {
            list.iter()
                .map(|a| CardAction {
                    id: text(a.get("id")),
                    label: js_trim(a.get("label").and_then(Value::as_str).unwrap_or("")).to_owned(),
                    default: a.get("default") == Some(&Value::Bool(true)),
                    danger: a.get("danger") == Some(&Value::Bool(true)),
                })
                .collect()
        });
    Some(ActionCard {
        id: args
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or(call)
            .to_owned(),
        title: js_trim(args.get("title").and_then(Value::as_str).unwrap_or("")).to_owned(),
        body: args.get("body").and_then(Value::as_str).map(str::to_owned),
        actions,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The rule, row for row as the extension and the web hold it (`fixtures/lead-rules.json`).
    #[test]
    fn action_card_problem_rows_are_the_shared_fixtures() {
        let rules: Value = serde_json::from_str(include_str!(
            "../../../overlord-core/tests/fixtures/lead-rules.json"
        ))
        .unwrap();
        for row in rules["action_card"].as_array().unwrap() {
            assert_eq!(
                action_card_problem(row["args"].as_object().unwrap()).as_deref(),
                row["problem"].as_str(),
                "{row}"
            );
        }
    }

    #[test]
    fn a_call_without_an_id_is_keyed_by_its_tool_call_and_flags_default_to_false() {
        let args = json!({
            "title": " Deploy? ",
            "actions": [{"id": "go", "label": "Go", "default": true}, {"id": "stop", "label": " Stop ", "danger": true}]
        });
        let card = action_card_of(args.as_object(), "toolu_1").unwrap();
        assert_eq!(card.id, "toolu_1");
        assert_eq!(card.title, "Deploy?");
        assert_eq!(card.body, None);
        assert_eq!(
            card.actions,
            [
                CardAction {
                    id: "go".into(),
                    label: "Go".into(),
                    default: true,
                    danger: false
                },
                CardAction {
                    id: "stop".into(),
                    label: "Stop".into(),
                    default: false,
                    danger: true
                },
            ]
        );
        assert_eq!(action_card_of(json!({"title": ""}).as_object(), "t"), None);
        let huge = json!({"title": "t", "body": "x".repeat(MAX_BODY + 1)});
        assert_eq!(
            action_card_problem(huge.as_object().unwrap()).as_deref(),
            Some("the body is over 65536 characters: cut it, and inline no large image")
        );
    }
}
