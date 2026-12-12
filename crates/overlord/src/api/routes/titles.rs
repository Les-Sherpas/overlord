//! `POST /sessions/{id}/titles`: the chat navigator's model-written titles of a session's messages ([`crate::titles`]).
//! The body names the messages (`{key, role}`: an entry key and `user`, `assistant` or `ask`); the answer holds the
//! titles kept so far, and how many are being written now, which the web asks again for. A message the session does
//! not hold (still streaming, or a key from elsewhere) gets no title, and none is asked for.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, OnceLock};

use overlord_core::Error;

use super::events::transcript_source;
use crate::api::transcript::{Role, TranscriptEntry, transcript};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{Json, Path, Query};
use crate::api::gate::read;
use crate::api::schema::{
    self, MaybeProject, TitlesBodyItemsItemRole as ItemRole, TitlesTitlesItemRole as TitleRole,
};
use crate::api::{ApiError, Call, Reply, Shared, ok};
use crate::model::{Omp, OneShot};
use crate::titles::{Titler, Wanted, Who, enabled, titled};

/// What this group may be handed instead of its production default: the model call. The titler itself is built once,
/// on the first ask, and shared by every later one.
#[derive(Debug, Default, Clone)]
pub struct TitlesSeams {
    pub model: Option<Arc<dyn OneShot>>,
    pub titler: Arc<OnceLock<Titler>>,
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(read().on(routes!(titles)))
}

fn titler(deps: &Shared) -> &Titler {
    let seams = &deps.seams.titles;
    seams.titler.get_or_init(|| {
        let model: Arc<dyn OneShot> = seams.model.clone().unwrap_or_else(|| Arc::new(Omp));
        Titler::new(model, deps.env.clone(), Arc::clone(&deps.clock))
    })
}

/// An ask's form as words: its tags dropped, its entities left as they are (a title needs no more).
fn form_words(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => {
                inside = true;
                out.push(' ');
            }
            '>' => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The role an item names, as the prompt's `who`.
fn who_of(role: &str) -> Who {
    if role == "user" {
        Who::User
    } else {
        Who::Session
    }
}

/// The text of each `wanted` message by `(key, role)`: an assistant message's several texts one per line, an ask's form
/// as its words.
fn texts_of(
    entries: Vec<TranscriptEntry>,
    wanted: &HashSet<(String, String)>,
) -> BTreeMap<(String, String), String> {
    let mut texts: BTreeMap<(String, String), String> = BTreeMap::new();
    for entry in entries {
        let role = match entry.role {
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Ask => "ask",
            _ => continue,
        };
        let Some(key) = entry.key else { continue };
        let id = (key, role.to_owned());
        if !wanted.contains(&id) {
            continue;
        }
        let text = if entry.role == Role::Ask {
            form_words(&entry.text)
        } else {
            entry.text
        };
        let slot = texts.entry(id).or_default();
        if !slot.is_empty() {
            slot.push('\n');
        }
        slot.push_str(&text);
    }
    texts
}

/// `{key, role}` items, deduplicated, in order.
fn items(body: schema::TitlesBody) -> Vec<(String, String)> {
    let mut seen = HashSet::new();
    body.items
        .into_iter()
        .filter_map(|item| {
            let role = match item.role {
                ItemRole::User => "user",
                ItemRole::Assistant => "assistant",
                ItemRole::Ask => "ask",
            };
            let id = (item.key, role.to_owned());
            seen.insert(id.clone()).then_some(id)
        })
        .collect()
}

#[utoipa::path(
    post,
    path = "/sessions/{id}/titles",
    tag = "reads",
    params(("id" = String, Path), MaybeProject),
    request_body(content = schema::TitlesBody),
    responses(
        (status = 200, description = "The titles kept so far for the named messages, and how many are being written now (ask again while it is not 0). `enabled` false: the workspace has model-written titles off, and nothing is written", body = schema::Titles),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such session, or no session recorded for it", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn titles(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
    Path(name): Path<String>,
    Json(body): Json<schema::TitlesBody>,
) -> Result<Reply, ApiError> {
    let asked = items(body);
    let (rec, session, internal) = transcript_source(&call.deps, &name, project.as_deref()).await?;
    if !enabled(&call.deps.db(), &rec.workspace)? {
        return ok(schema::Titles {
            enabled: false,
            pending: 0,
            titles: Vec::new(),
        });
    }
    let wanted_keys: HashSet<(String, String)> = asked.iter().cloned().collect();
    let texts = tokio::task::spawn_blocking(move || {
        texts_of(transcript(&session, None, internal).entries, &wanted_keys)
    })
    .await
    .map_err(Error::internal)?;
    let wanted: Vec<Wanted> = asked
        .iter()
        .filter_map(|id| {
            let text = texts.get(id)?;
            (!text.trim().is_empty()).then(|| Wanted {
                key: format!("{}|{}", id.1, id.0),
                who: who_of(&id.1),
                text: text.clone(),
            })
        })
        .collect();
    let have = titled(&call.deps.db(), &wanted)?;
    let missing: Vec<Wanted> = wanted
        .iter()
        .filter(|w| !have.contains_key(&w.key))
        .cloned()
        .collect();
    let pending = if missing.is_empty() {
        0
    } else {
        titler(&call.deps).want(&call.deps.db, &rec.workspace, &rec.name, missing)
    };
    let titles: Vec<schema::TitlesTitlesItem> = have
        .into_iter()
        .filter_map(|(id, title)| {
            let (role, key) = id.split_once('|')?;
            let role = match role {
                "user" => TitleRole::User,
                "assistant" => TitleRole::Assistant,
                "ask" => TitleRole::Ask,
                _ => return None,
            };
            Some(schema::TitlesTitlesItem {
                key: key.to_owned(),
                role,
                title,
            })
        })
        .collect();
    ok(schema::Titles {
        enabled: true,
        pending,
        titles,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::json;

    use super::*;

    #[test]
    fn a_form_reads_as_its_words() {
        assert_eq!(
            form_words("<form><p>Which <b>mode</b>?</p><label>TOC</label></form>"),
            "Which mode ? TOC"
        );
    }

    #[test]
    fn a_message_s_texts_join_line_by_line_and_an_ask_reads_as_its_form_s_words() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("s.jsonl");
        let form = r#"<form><p>Ship it now?</p><input type="radio" name="go" value="yes"></form>"#;
        let lines = [
            json!({ "id": "1", "message": { "content": "Ship?", "role": "user", "timestamp": 1 }, "type": "message" }),
            json!({ "id": "2", "message": { "content": [
                { "text": "a", "type": "text" },
                { "text": "b", "type": "text" },
                { "arguments": { "html": form }, "id": "k1", "name": "ask", "type": "toolCall" },
            ], "role": "assistant", "timestamp": 2 }, "type": "message" }),
        ];
        let text: String = lines
            .iter()
            .flat_map(|l| [l.to_string(), "\n".to_owned()])
            .collect();
        std::fs::write(&file, text).unwrap();
        let id = |key: &str, role: &str| (key.to_owned(), role.to_owned());
        let wanted = HashSet::from([id("assistant:2", "assistant"), id("assistant:2", "ask")]);
        let entries = transcript(file.to_str().unwrap(), None, false).entries;
        assert_eq!(
            texts_of(entries, &wanted),
            BTreeMap::from([
                (id("assistant:2", "ask"), "Ship it now?".to_owned()),
                (id("assistant:2", "assistant"), "a\nb".to_owned()),
            ])
        );
    }

    #[test]
    fn items_keep_each_message_once_and_refuse_a_role_no_title_is_for() {
        let body = json!({ "items": [
            { "key": "a", "role": "user" },
            { "key": "a", "role": "user" },
            { "key": "a", "role": "assistant" },
        ]});
        assert_eq!(
            items(serde_json::from_value(body).unwrap()),
            vec![
                ("a".to_owned(), "user".to_owned()),
                ("a".to_owned(), "assistant".to_owned())
            ]
        );
        let tool = json!({ "items": [{ "key": "b", "role": "tool" }] });
        assert!(serde_json::from_value::<schema::TitlesBody>(tool).is_err());
        assert!(serde_json::from_value::<schema::TitlesBody>(json!({})).is_err());
    }
}
