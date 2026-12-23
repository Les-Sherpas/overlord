//! The model a session file records. The agent runs a `--model` given on a resumed session without recording it, and
//! a child resumed without `--model` runs the model the session last recorded: a relaunch on another model lasts until
//! then, unless the session itself says so.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasher as _, Hasher as _, RandomState};
use std::io::Write as _;
use std::path::Path;

use overlord_core::Error;
use overlord_core::state::iso_millis;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use utoipa::ToSchema;

/// What the agent runs for a selector: a `model_change`'s `provider/id`, and a `thinking_level_change`'s level.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SessionModel {
    /// The exact provider-qualified model ID, including any literal colon.
    pub model: String,
    /// The exact effort, or `null` to leave it to the agent.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    #[schema(required = true)]
    pub thinking: Option<String>,
}

impl SessionModel {
    /// A legacy selector or a diagnostic label, not a way to launch an exact model with an effort.
    pub(crate) fn label(&self) -> String {
        match &self.thinking {
            Some(effort) => format!("{}:{effort}", self.model),
            None => self.model.clone(),
        }
    }
}

/// An optional string field: `Ok(None)` when absent, `Err` when present but not a string (`null` too unless
/// `nullable`).
fn optional_str(o: &Map<String, Value>, key: &str, nullable: bool) -> Result<Option<String>, ()> {
    match o.get(key) {
        None => Ok(None),
        Some(Value::Null) if nullable => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(()),
    }
}

/// One tree entry of a session file (TS `entrySchema` plus its line).
#[derive(Debug, Clone)]
struct Node {
    id: String,
    kind: String,
    /// The `message`'s role and `stopReason`, when the entry has a message.
    message: Option<(String, Option<String>)>,
    model: Option<String>,
    parent_id: Option<String>,
    role: Option<String>,
    thinking_level: Option<String>,
    line: usize,
}

/// `text` as a tree entry; `None` for a line `entrySchema` refuses.
fn node(text: &str, line: usize) -> Option<Node> {
    let value: Value = serde_json::from_str(text).ok()?;
    let o = value.as_object()?;
    let message = match o.get("message") {
        None => None,
        Some(Value::Object(m)) => Some((
            m.get("role")?.as_str()?.to_owned(),
            optional_str(m, "stopReason", false).ok()?,
        )),
        Some(_) => return None,
    };
    Some(Node {
        id: o.get("id")?.as_str()?.to_owned(),
        kind: o.get("type")?.as_str()?.to_owned(),
        message,
        model: optional_str(o, "model", false).ok()?,
        parent_id: optional_str(o, "parentId", true).ok()?,
        role: optional_str(o, "role", false).ok()?,
        thinking_level: optional_str(o, "thinkingLevel", true).ok()?,
        line,
    })
}

/// A turn's end (an assistant reply that calls no tool), or an earlier model record: what a restore never re-runs.
fn settled(e: &Node) -> bool {
    let reply_end = e.kind == "message"
        && e.message
            .as_ref()
            .is_some_and(|(role, stop)| role == "assistant" && stop.as_deref() != Some("toolUse"));
    reply_end || e.kind == "model_change" || e.kind == "thinking_level_change"
}

/// A session file parsed: its text, its lines as read, the ids taken, and the active branch (tip first).
struct Parsed {
    raw: String,
    lines: Vec<String>,
    taken: HashSet<String>,
    branch: Vec<Node>,
}

fn parse_branch(session: &Path) -> Result<Parsed, Error> {
    let bytes = std::fs::read(session)
        .map_err(|e| Error::internal(format!("{}: {e}", session.display())))?;
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    let mut lines: Vec<String> = raw.split('\n').map(str::to_owned).collect();
    if lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    let mut by_id: HashMap<String, Node> = HashMap::new();
    let mut leaf: Option<String> = None;
    for (line, text) in lines.iter().enumerate() {
        // The header carries the session's own id; it is not a node of the tree.
        if let Some(e) = node(text, line).filter(|e| e.kind != "session") {
            leaf = Some(e.id.clone());
            by_id.insert(e.id.clone(), e);
        }
    }
    // Tip first; a repeated id ends it, as the agent bounds a corrupt cycle.
    let mut branch = Vec::new();
    let mut seen = HashSet::new();
    let mut at = leaf.and_then(|id| by_id.get(&id));
    while let Some(e) = at.filter(|e| !seen.contains(&e.id)) {
        seen.insert(e.id.clone());
        branch.push(e.clone());
        at = by_id.get(e.parent_id.as_deref().unwrap_or(""));
    }
    Ok(Parsed {
        raw,
        lines,
        taken: by_id.into_keys().collect(),
        branch,
    })
}

/// The model and thinking level a branch records; the model is `None` when it records none.
fn recorded(branch: &[Node]) -> (Option<&str>, Option<&str>) {
    let model = branch
        .iter()
        .find(|e| e.kind == "model_change" && e.role.as_deref().unwrap_or("default") == "default")
        .and_then(|e| e.model.as_deref());
    let thinking = branch
        .iter()
        .find(|e| e.kind == "thinking_level_change")
        .and_then(|e| e.thinking_level.as_deref());
    (model, thinking)
}

/// A fresh 8-hex-digit entry id: 32 bits of a randomly seeded hasher fed `counter`.
fn random_id(counter: &mut u64) -> String {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u64(*counter);
    *counter += 1;
    format!("{:08x}", hasher.finish() & 0xffff_ffff)
}

/// Make `session` record `want`, so that a resume runs it: a `model_change`, and a `thinking_level_change` when `want`
/// names a level, each only when the active branch says otherwise. The branch is the agent's own: the parent chain from
/// the file's last entry, where a `model_change` without a role (or `default`) is the chat model.
///
/// The entries go in after the branch's last settled entry, not at its tip: a restore re-runs an interrupted
/// turn from the reply that called the tools it was cut in, on a new branch, and a record inside that turn would be
/// left on the old one. When anything follows that entry, its child is re-parented onto the new ones and the file
/// rewritten whole, through a rename. Call it only while no agent has the file open: a running one keeps its own leaf.
pub fn record_model(session: &Path, want: &SessionModel, now: f64) -> Result<Vec<String>, Error> {
    let Parsed {
        raw,
        lines,
        mut taken,
        branch,
    } = parse_branch(session)?;
    let (model, thinking) = recorded(&branch);
    let mut records: Vec<(&str, &str, &str)> = Vec::new();
    if model != Some(want.model.as_str()) {
        records.push(("model", want.model.as_str(), "model_change"));
    }
    if let Some(level) = want.thinking.as_deref()
        && thinking != Some(level)
    {
        records.push(("thinkingLevel", level, "thinking_level_change"));
    }
    if records.is_empty() {
        return Ok(Vec::new());
    }
    let (anchor, child) = insertion_point(&branch);
    let timestamp = iso_millis(now)?;
    let mut parent_id = anchor.map_or(Value::Null, |a| Value::from(a.id.as_str()));
    let mut counter = 0;
    let written: Vec<String> = records
        .iter()
        .map(|&(key, value, kind)| {
            let mut id = random_id(&mut counter);
            while taken.contains(&id) {
                id = random_id(&mut counter);
            }
            taken.insert(id.clone());
            let entry = json!({key: value, "type": kind, "id": id, "parentId": parent_id, "timestamp": timestamp});
            parent_id = Value::from(id);
            entry.to_string()
        })
        .collect();
    match child {
        Some(child) => rewrite_onto(session, lines, child, &parent_id, written),
        None => append_at_tip(session, &raw, &written),
    }?;
    Ok(records
        .iter()
        .map(|&(_, _, kind)| kind.to_owned())
        .collect())
}

/// Where new records go on `branch` (tip first): after its last settled entry (none: as roots), and the entry that
/// follows it there, to re-parent onto them (none: the records are the new tip).
fn insertion_point(branch: &[Node]) -> (Option<&Node>, Option<&Node>) {
    let at = branch.iter().position(settled);
    let child = match at {
        None => branch.last(),
        Some(0) => None,
        Some(at) => branch.get(at - 1),
    };
    (at.and_then(|at| branch.get(at)), child)
}

fn io_error(session: &Path) -> impl Fn(std::io::Error) -> Error + '_ {
    move |e| Error::internal(format!("{}: {e}", session.display()))
}

/// `written` inserted before `child`'s line, `child` re-parented onto the last of them (`parent_id`), the file rewritten
/// whole through a rename; refused, the file untouched, when `child`'s line does not hold its parent once.
fn rewrite_onto(
    session: &Path,
    mut lines: Vec<String>,
    child: &Node,
    parent_id: &Value,
    written: Vec<String>,
) -> Result<(), Error> {
    let old = child.parent_id.as_deref().map_or(Value::Null, Value::from);
    let from = format!("\"parentId\":{old}");
    let text = lines.get(child.line).map_or("", String::as_str);
    if text.matches(&from).count() != 1 {
        return Err(Error::internal(format!(
            "{}: entry {} has no single {from} to re-parent",
            session.display(),
            child.id
        )));
    }
    let moved = text.replacen(&from, &format!("\"parentId\":{parent_id}"), 1);
    if let Some(slot) = lines.get_mut(child.line) {
        *slot = moved;
    }
    lines.splice(child.line..child.line, written);
    crate::atomic_file::write(session, format!("{}\n", lines.join("\n")).as_bytes(), None)
        .map_err(io_error(session))
}

/// `written` appended at the end of the file, after the newline its last line may lack (`raw` its text).
fn append_at_tip(session: &Path, raw: &str, written: &[String]) -> Result<(), Error> {
    let separator = if raw.is_empty() || raw.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    std::fs::OpenOptions::new()
        .append(true)
        .open(session)
        .and_then(|mut f| f.write_all(format!("{separator}{}\n", written.join("\n")).as_bytes()))
        .map_err(io_error(session))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    //! The session-file suite's three cases.

    use std::path::PathBuf;

    use serde_json::{Map, Value, json};
    use tempfile::TempDir;

    use super::{SessionModel, record_model};

    struct Session {
        _dir: TempDir,
        path: PathBuf,
    }

    fn write(entries: &[Value]) -> Session {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("s.jsonl");
        let mut lines = vec![
            json!({"title": "", "type": "title"}),
            json!({"cwd": "/w", "id": "01a20817-0000-7000-8000-000000000000", "type": "session", "version": 3}),
        ];
        lines.extend(entries.iter().cloned());
        let text: Vec<String> = lines.iter().map(Value::to_string).collect();
        let text = format!("{}\n", text.join("\n"));
        std::fs::write(&path, text).unwrap();
        Session { _dir: dir, path }
    }

    impl Session {
        fn text(&self) -> String {
            std::fs::read_to_string(&self.path).unwrap()
        }

        fn entries(&self) -> Vec<Map<String, Value>> {
            self.text()
                .split('\n')
                .filter(|l| !l.is_empty())
                .map(|l| {
                    serde_json::from_str::<Value>(l)
                        .unwrap()
                        .as_object()
                        .unwrap()
                        .clone()
                })
                .collect()
        }
    }

    fn deepseek() -> SessionModel {
        SessionModel {
            model: "openrouter/deepseek/deepseek-v4.1-flash-1017".to_owned(),
            thinking: Some("low".to_owned()),
        }
    }

    fn find<'a>(all: &'a [Map<String, Value>], key: &str, value: &str) -> &'a Map<String, Value> {
        all.iter()
            .find(|e| e.get(key).and_then(Value::as_str) == Some(value))
            .unwrap()
    }

    #[test]
    fn records_the_model_before_the_turn_a_restore_re_runs_and_only_once() {
        // a5 woke the session, a6 called a tool, and SIGTERM cut it: a restore re-runs from a6 on a new branch.
        let s = write(&[
            json!({"id": "a1", "model": "anthropic/claude-opus-5-5", "parentId": null, "type": "model_change"}),
            json!({"id": "a2", "parentId": "a1", "thinkingLevel": "high", "type": "thinking_level_change"}),
            json!({"id": "a3", "message": {"role": "user"}, "parentId": "a2", "type": "message"}),
            json!({"id": "a4", "message": {"role": "assistant", "stopReason": "stop"}, "parentId": "a3", "type": "message"}),
            json!({"customType": "async-result", "id": "a5", "parentId": "a4", "type": "custom_message"}),
            json!({"id": "a6", "message": {"role": "assistant", "stopReason": "toolUse"}, "parentId": "a5", "type": "message"}),
            json!({"customType": "session_exit", "id": "a7", "parentId": "a6", "type": "custom"}),
        ]);
        let want = deepseek();
        assert_eq!(
            record_model(&s.path, &want, 1_800_000_000.0).unwrap(),
            ["model_change", "thinking_level_change"]
        );
        let all = s.entries();
        let model = find(&all, "model", &want.model);
        let level = find(&all, "thinkingLevel", "low");
        assert_eq!(model["parentId"], "a4");
        assert_eq!(model["timestamp"], "2027-01-15T08:00:00.000Z");
        assert_eq!(model["type"], "model_change");
        assert_eq!(level["parentId"], model["id"]);
        assert_eq!(level["type"], "thinking_level_change");
        assert_eq!(find(&all, "id", "a5")["parentId"], level["id"]);
        // The cut turn's tip stays the file's last entry: a resume still lands there.
        assert_eq!(all.last().unwrap()["id"], "a7");
        let before = s.text();
        let none: Vec<String> = Vec::new();
        assert_eq!(record_model(&s.path, &want, 1_800_000_100.0).unwrap(), none);
        assert_eq!(s.text(), before);
    }

    #[test]
    fn appends_at_the_tip_of_a_session_whose_last_turn_ended() {
        let s = write(&[
            json!({"id": "c1", "model": "anthropic/claude-opus-5-5", "parentId": null, "type": "model_change"}),
            json!({"id": "c2", "message": {"role": "assistant", "stopReason": "stop"}, "parentId": "c1", "type": "message"}),
        ]);
        let before = s.text();
        let want = SessionModel {
            thinking: None,
            ..deepseek()
        };
        assert_eq!(record_model(&s.path, &want, 1.0).unwrap(), ["model_change"]);
        assert!(s.text().starts_with(&before));
        let all = s.entries();
        let last = all.last().unwrap();
        assert_eq!(last["model"], want.model.as_str());
        assert_eq!(last["parentId"], "c2");
    }

    #[test]
    fn reads_the_model_on_the_last_entrys_branch_not_the_last_one_in_the_file() {
        // b3 sits on a branch a rewind abandoned: the session resumes on b4, whose chain records only b1.
        let s = write(&[
            json!({"id": "b1", "model": "anthropic/claude-opus-5-5", "parentId": null, "type": "model_change"}),
            json!({"id": "b2", "message": {"role": "user"}, "parentId": "b1", "type": "message"}),
            json!({"id": "b3", "model": "openrouter/deepseek/deepseek-v4.1-flash-1017", "parentId": "b2", "type": "model_change"}),
            json!({"id": "b4", "message": {"role": "assistant"}, "parentId": "b2", "type": "message"}),
        ]);
        let want = SessionModel {
            model: "anthropic/claude-opus-5-5".to_owned(),
            thinking: None,
        };
        assert_eq!(
            record_model(&s.path, &want, 1.0).unwrap(),
            Vec::<String>::new()
        );
    }

    fn opus() -> SessionModel {
        SessionModel {
            thinking: None,
            ..deepseek()
        }
    }

    #[test]
    fn a_session_cut_in_its_first_turn_gets_the_records_as_roots_its_first_entry_re_parented_onto_them()
     {
        let s = write(&[
            json!({"id": "d1", "message": {"role": "user"}, "parentId": null, "type": "message"}),
            json!({"id": "d2", "message": {"role": "assistant", "stopReason": "toolUse"}, "parentId": "d1", "type": "message"}),
        ]);
        let want = opus();
        assert_eq!(record_model(&s.path, &want, 1.0).unwrap(), ["model_change"]);
        let all = s.entries();
        let model = find(&all, "model", &want.model);
        assert_eq!(model["parentId"], Value::Null);
        assert_eq!(find(&all, "id", "d1")["parentId"], model["id"]);
        assert_eq!(all.last().unwrap()["id"], "d2");
    }

    #[test]
    fn a_child_whose_parent_cannot_be_rewritten_alone_is_refused_and_the_file_left_as_it_was() {
        let s = write(&[
            json!({"id": "e1", "message": {"role": "assistant", "stopReason": "stop"}, "parentId": null, "type": "message"}),
            json!({"id": "e2", "message": {"parentId": "e1", "role": "user"}, "parentId": "e1", "type": "message"}),
            json!({"id": "e3", "message": {"role": "assistant", "stopReason": "toolUse"}, "parentId": "e2", "type": "message"}),
        ]);
        let before = s.text();
        let refused = record_model(&s.path, &opus(), 1.0).unwrap_err();
        assert!(
            refused
                .message()
                .ends_with("entry e2 has no single \"parentId\":\"e1\" to re-parent"),
            "{refused}"
        );
        assert_eq!(s.text(), before);
    }

    #[test]
    fn a_file_without_its_last_newline_gets_one_before_the_records() {
        let s = write(&[
            json!({"id": "f1", "message": {"role": "assistant", "stopReason": "stop"}, "parentId": null, "type": "message"}),
        ]);
        let cut = s.text().trim_end_matches('\n').to_owned();
        std::fs::write(&s.path, &cut).unwrap();
        record_model(&s.path, &opus(), 1.0).unwrap();
        let text = s.text();
        let (kept, added) = text.split_at(cut.len());
        assert_eq!(kept, cut);
        assert!(
            added.starts_with("\n{") && added.ends_with("}\n"),
            "{added:?}"
        );
        assert_eq!(added.matches('\n').count(), 2, "{added:?}");
    }

    #[test]
    fn an_entry_whose_message_is_not_an_object_is_no_node_of_the_branch() {
        let s = write(&[
            json!({"id": "g1", "message": {"role": "assistant", "stopReason": "stop"}, "parentId": null, "type": "message"}),
            json!({"id": "g2", "message": "garbled", "parentId": "g1", "type": "message"}),
        ]);
        record_model(&s.path, &opus(), 1.0).unwrap();
        let all = s.entries();
        assert_eq!(all.last().unwrap()["parentId"], "g1");
    }
}
