//! The rule for a chat lens's buttons, the retired `card` tool's: no action or 2 to 3 host-drawn buttons, exactly one of
//! them the default, and the id and title rules every lens shares. The store refuses what it refuses
//! ([`super::store::lens_problem`]) and the transcript draws a `lens_set` chat call only when its id and title pass
//! ([`chat_lens_call`]); the web (`packages/core/src/chat/fold.ts`) holds its own copy of the latter.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use overlord_core::Error;
use overlord_core::json::{js_trim, stringify};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

/// UTF-16 units of a lens's id and an action's id.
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
pub struct LensAction {
    pub id: String,
    pub label: String,
    /// The recommended action: drawn as the primary button.
    pub default: bool,
    /// An action that destroys or cannot be undone: drawn as a destructive button.
    pub danger: bool,
}

static KEBAB: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9]+(?:-[a-z0-9]+)*$").ok());

/// A text's length as the web counts it: UTF-16 units.
pub fn js_len(text: &str) -> usize {
    text.encode_utf16().count()
}

/// A lens id: lowercase words joined by dashes, at most [`MAX_ID`] units.
pub fn is_lens_id(id: &str) -> bool {
    js_len(id) <= MAX_ID && KEBAB.as_ref().is_some_and(|re| re.is_match(id))
}

fn is_id(value: &Value) -> bool {
    value.as_str().is_some_and(is_lens_id)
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

pub fn actions_problem(actions: &Value) -> Option<String> {
    let Some(list) = actions.as_array() else {
        return Some("actions is no list: pass [] or 2 to 3 actions".to_owned());
    };
    if list.len() == 1 || list.len() > 3 {
        return Some(format!(
            "a lens has no action or 2 to 3 actions, not {}: add or drop actions",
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
            "a lens with actions has exactly one default, not {defaults}: mark the recommended action \"default\": true"
        ));
    }
    None
}

/// `actions` as a `lens set` call gives them (a JSON array): the actions, or what is wrong with them naming the fix.
pub fn parse_actions(text: &str) -> Result<Vec<LensAction>, Error> {
    let value: Value = serde_json::from_str(text).map_err(|e| {
        Error::refused(format!(
            "`actions` is a JSON array of {{id, label, default?, danger?}}: {e}"
        ))
    })?;
    actions_of(&value)
}

/// `actions` as JSON values: the actions, or what is wrong with them.
pub fn actions_of(value: &Value) -> Result<Vec<LensAction>, Error> {
    if let Some(problem) = actions_problem(value) {
        return Err(Error::refused(problem));
    }
    let text = |v: Option<&Value>| v.and_then(Value::as_str).unwrap_or("").to_owned();
    Ok(value.as_array().map_or_default(|list| {
        list.iter()
            .map(|a| LensAction {
                id: text(a.get("id")),
                label: js_trim(a.get("label").and_then(Value::as_str).unwrap_or("")).to_owned(),
                default: a.get("default") == Some(&Value::Bool(true)),
                danger: a.get("danger") == Some(&Value::Bool(true)),
            })
            .collect()
    }))
}

/// The id and title of a `lens_set` call's `args` the chat draws in place of the tool line: a chat lens whose id and
/// title pass the lens rule; `None` for any other call.
pub fn chat_lens_call(args: &Map<String, Value>) -> Option<(String, String)> {
    if args.get("placement").and_then(Value::as_str) != Some("chat") {
        return None;
    }
    let id = args
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| is_lens_id(id))?;
    let title = js_trim(args.get("title").and_then(Value::as_str)?);
    (!title.is_empty() && !title.contains('\n') && js_len(title) <= MAX_TITLE)
        .then(|| (id.to_owned(), title.to_owned()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn actions_are_none_or_two_to_three_with_one_default() {
        assert_eq!(parse_actions("[]").unwrap(), []);
        let go = json!([{"id": "go", "label": " Go ", "default": true}, {"id": "stop", "label": "Stop", "danger": true}]);
        let actions = actions_of(&go).unwrap();
        assert_eq!(actions[0].label, "Go");
        assert!(actions[0].default && !actions[0].danger);
        assert!(actions[1].danger && !actions[1].default);
        for (bad, why) in [
            (
                json!([{"id": "go", "label": "Go", "default": true}]),
                "2 to 3 actions, not 1",
            ),
            (
                json!([{"id": "a", "label": "A"}, {"id": "b", "label": "B"}]),
                "exactly one default, not 0",
            ),
            (
                json!([{"id": "a", "label": "A", "default": true}, {"id": "a", "label": "B"}]),
                "named twice",
            ),
            (
                json!([{"id": "A b", "label": "A"}, {"id": "b", "label": "B"}]),
                "not kebab-case",
            ),
            (
                json!([{"id": "a", "label": ""}, {"id": "b", "label": "B"}]),
                "has no label",
            ),
            (json!({"id": "a"}), "no list"),
        ] {
            let e = actions_of(&bad).unwrap_err();
            assert!(e.message().contains(why), "{bad}: {}", e.message());
        }
        assert!(parse_actions("nope").is_err());
    }

    #[test]
    fn only_a_chat_lens_with_a_good_id_and_title_is_drawn_in_the_chat() {
        let drawn = |v: Value| chat_lens_call(v.as_object().unwrap());
        assert_eq!(
            drawn(json!({"placement": "chat", "id": "plan", "title": " Plan "})),
            Some(("plan".to_owned(), "Plan".to_owned()))
        );
        assert_eq!(drawn(json!({"id": "plan", "title": "Plan"})), None);
        assert_eq!(
            drawn(json!({"placement": "chat", "id": "Plan", "title": "Plan"})),
            None
        );
        assert_eq!(
            drawn(json!({"placement": "chat", "id": "plan", "title": " "})),
            None
        );
        assert_eq!(
            drawn(json!({"placement": "chat", "id": "plan", "title": "a\nb"})),
            None
        );
    }
}
