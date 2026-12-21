//! The rules every lens shares: its id, title and body lengths, and which tool calls the chat draws as a lens in place of
//! their tool line ([`chat_lens_call`]): a chat `lens_set` only. The store refuses what they refuse
//! ([`super::store::lens_problem`]); the web (`packages/core/src/chat/lens-call.ts`) holds its own copy of the latter.

use std::sync::LazyLock;

use overlord_core::json::js_trim;
use regex::Regex;
use serde_json::{Map, Value};

/// UTF-16 units of a lens's id, a question's and an option's.
pub const MAX_ID: usize = 64;
/// UTF-16 units of a title, trimmed.
pub const MAX_TITLE: usize = 120;
/// UTF-16 units of a body.
pub const MAX_BODY: usize = 65_536;
/// UTF-16 units of the note the user may add to their answer.
pub const MAX_NOTE: usize = 4_000;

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

/// The tools whose call the chat draws as a lens: `lens_set` (a chat lens only), MCP-named or bare. A `question` is
/// not one: it lives in the Questions panel.
pub const LENS_SET: [&str; 2] = ["mcp__overlord_lens_set", "lens_set"];
/// The `question` tool: its call stays a tool line, and its answered-at-once result is not drawn.
pub const QUESTION: [&str; 2] = ["mcp__overlord_question", "question"];

/// The id and title of a call the chat draws in place of its tool line: a chat `lens_set` (tool `name`) whose id and
/// title pass the lens rule; `None` for any other call, a `question` included.
pub fn chat_lens_call(name: &str, args: &Map<String, Value>) -> Option<(String, String)> {
    if !(LENS_SET.contains(&name) && args.get("placement").and_then(Value::as_str) == Some("chat"))
    {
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
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_chat_lens_with_a_good_id_and_title_is_drawn_in_the_chat_and_a_question_never() {
        let drawn = |name: &str, v: Value| chat_lens_call(name, v.as_object().unwrap());
        assert_eq!(
            drawn(
                "lens_set",
                json!({"placement": "chat", "id": "plan", "title": " Plan "})
            ),
            Some(("plan".to_owned(), "Plan".to_owned()))
        );
        assert_eq!(
            drawn("lens_set", json!({"id": "plan", "title": "Plan"})),
            None
        );
        assert_eq!(
            drawn(
                "mcp__overlord_question",
                json!({"id": "ship", "title": "Ship?"})
            ),
            None,
            "a question lives in the Questions panel"
        );
        assert_eq!(
            drawn(
                "question",
                json!({"placement": "chat", "id": "ship", "title": "Ship?"})
            ),
            None
        );
        assert_eq!(
            drawn(
                "bash",
                json!({"placement": "chat", "id": "plan", "title": "Plan"})
            ),
            None
        );
        assert_eq!(
            drawn(
                "lens_set",
                json!({"placement": "chat", "id": "Plan", "title": "Plan"})
            ),
            None
        );
        let chat = |title: &str| json!({"placement": "chat", "id": "plan", "title": title});
        assert_eq!(drawn("lens_set", chat(" ")), None);
        assert_eq!(drawn("lens_set", chat("a\nb")), None);
    }
}
