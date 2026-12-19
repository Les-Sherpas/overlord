//! The declaration eval behind `just declare-eval` (docs/reports/declare-eval/README.md): replay a worker's stop against
//! the builder brief and the declaration tools, and score the one tool the model calls.
//!
//! A [`Fixture`] is one stop as the agent sees it: the tail of its transcript, the facts Overlord holds for its task,
//! and the call it should make ([`Expect`]). The model is asked through Mimic, in this process, with the brief as the
//! system prompt and `subject_depend`, `subject_block`, `subject_close`, `ask` and `continue_working` as tools. An answer
//! scores when its tool and case match exactly, every required field is present, and its arguments are valid the way the
//! verbs will judge them (`cases::check_target`, `cases::check_probe`, a probe script that parses).
//!
//! The report is a confusion matrix by group (the fixture's group against the group the answer belongs to), so a
//! confused pair shows as one cell. `--offline` scores the answers recorded in the fixture set's `baseline` block instead
//! of calling a model, which is what CI runs.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use overlord_core::http::{HttpClient, JSON_CONTENT_TYPE};
use overlord_core::{Env, Error};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::cases::{Case, Interpreter, check_probe, check_target, interpreter_of, parse_datetime};
use crate::cli::tools::{ListedTool, Role, for_role, tools};
use crate::conditions::catalog;
use crate::mimic::MimicError;
use crate::mimic::config;
use crate::mimic::gateway::{ANTHROPIC_VERSION, http_error};
use crate::model::model_failed;
use crate::profile::Profile;
use crate::store::workspaces::{WorkspaceFields, init_workspace, workspace_label};
use crate::swarm::brief::PromptFields;
use crate::swarm::launch::{render_brief, render_session_prompt};
use crate::vocab::vocabulary;
use crate::watcher::calibration::count_f64;
use crate::watcher::call::{self, Target, Transport};
use crate::watcher::eval::CONCURRENCY;

/// The groups a fixture belongs to; `none` is a turn that needs no record.
pub const GROUPS: [&str; 9] = ["1", "2a", "2b", "2c", "2d", "3", "4a", "4b", "none"];
/// The tools a fixture can expect: the answer's tool name, `continue` standing for `continue_working`.
pub const TOOLS: [&str; 5] = [
    "ask",
    "subject_depend",
    "subject_block",
    "subject_close",
    "continue",
];
/// The tool a model calls to say that nothing needs recording.
pub const CONTINUE_TOOL: &str = "continue_working";
/// The tool name scored for an answer that called no tool.
pub const NO_CALL: &str = "(no call)";
/// `subject_block`'s `--case` value that is not a built-in name ([`Case::parse`] refuses it). A worker never parks
/// (`subject park` is the main session's): a `parked` answer is a refused call, scored as the verb judges it.
const PROBE: &str = "probe";
/// "2026-12-17T12:00 UTC": the moment a fixture without `facts.now` is judged at.
const EVAL_NOW: f64 = 1_797_508_800.0;
/// What a model call may take.
const MODEL_TIMEOUT: Duration = Duration::from_secs(120);
/// The model a run without `--model` asks.
pub const DEFAULT_MODEL: &str = "mimic/claude-sonnet-5-5:low";
/// The `ask` tool as the extension declares it: its description and its parameters are read from here.
const ASK_SOURCE: &str = include_str!("../../../../extension/overlord-ask.ts");

/// One stop and the call it should make.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fixture {
    pub id: String,
    /// `2a` to `4b`, `1` or `none`: the group the stop really is.
    pub group: String,
    pub transcript: String,
    /// What Overlord holds for the task (PR links, checks, other tickets, nodes, cards…). `ticket` is the worker's own
    /// slug and `now` an ISO time the fixture is judged at.
    pub facts: Value,
    pub expect: Expect,
}

/// One tool call, as expected or as answered.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Expect {
    /// `ask`, `subject_depend`, `subject_block`, `subject_close` or `continue`.
    pub tool: String,
    /// `subject_block`'s case: a built-in name without `wait-`, or `probe`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub case: Option<String>,
    /// The keys the call must carry. As expected, a value is what the answer's must equal, or `*` for any non-empty one.
    #[serde(default)]
    pub fields: BTreeMap<String, String>,
}

/// One fixture's score.
#[derive(Debug, Clone, Serialize)]
pub struct Scored {
    pub id: String,
    pub group: String,
    /// The group the answer belongs to ([`group_of`]).
    pub answered_group: String,
    pub ok: bool,
    /// Why the answer failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    pub answered: Expect,
}

/// A run's whole score.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    /// `mimic/…`, or `recorded` for `--offline`.
    pub model: String,
    pub n: usize,
    /// The share of fixtures answered right.
    pub accuracy: f64,
    /// Each group's share, over the fixtures of the group.
    pub by_group: BTreeMap<String, f64>,
    /// Expected group → answered group → count.
    pub matrix: BTreeMap<String, BTreeMap<String, usize>>,
    pub per_fixture: Vec<Scored>,
}

/// The fixture set's `baseline` block: the answers recorded from a run, and each group's share they scored.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct Baseline {
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub answers: BTreeMap<String, Expect>,
    #[serde(default)]
    pub accuracy: BTreeMap<String, f64>,
}

impl Baseline {
    /// Parse the `baseline` block of a fixture set; an absent block is an empty baseline.
    pub fn from_document(document: &Value) -> Result<Baseline, Error> {
        match document.get("baseline") {
            None | Some(Value::Null) => Ok(Baseline::default()),
            Some(block) => serde_json::from_value(block.clone())
                .map_err(|err| Error::refused(format!("the fixtures' baseline block: {err}"))),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.answers.is_empty()
    }
}

/// A group whose share fell below the baseline's by more than the allowed drop.
#[derive(Debug, Clone, PartialEq)]
pub struct Drop {
    pub group: String,
    pub was: f64,
    pub now: f64,
}

/// The groups of `report` that dropped more than `max_drop` below `baseline`. A group the report did not score (a
/// sample) is not compared.
pub fn drops(report: &Report, baseline: &Baseline, max_drop: f64) -> Vec<Drop> {
    baseline
        .accuracy
        .iter()
        .filter_map(|(group, was)| {
            let now = *report.by_group.get(group)?;
            (was - now > max_drop + 1e-9).then(|| Drop {
                group: group.clone(),
                was: *was,
                now,
            })
        })
        .collect()
}

/// Parse a fixture set's `fixtures` array and refuse what no verb could take: a duplicate id, an unknown group or tool,
/// a case a tool does not take or that names no case.
pub fn load_fixtures(document: &Value) -> Result<Vec<Fixture>, Error> {
    let fixtures: Vec<Fixture> =
        serde_json::from_value(document.get("fixtures").cloned().unwrap_or(Value::Null))
            .map_err(|err| Error::refused(format!("the fixtures: {err}")))?;
    validate(&fixtures)?;
    Ok(fixtures)
}

/// [`load_fixtures`]'s checks.
pub fn validate(fixtures: &[Fixture]) -> Result<(), Error> {
    let mut seen = BTreeSet::new();
    for fixture in fixtures {
        let id = &fixture.id;
        if !seen.insert(id.as_str()) {
            return Err(Error::refused(format!(
                "fixture {id}: the id is used twice"
            )));
        }
        if !GROUPS.contains(&fixture.group.as_str()) {
            return Err(Error::refused(format!(
                "fixture {id}: group {:?} is none of {}",
                fixture.group,
                GROUPS.join(", ")
            )));
        }
        let expect = &fixture.expect;
        if !TOOLS.contains(&expect.tool.as_str()) {
            return Err(Error::refused(format!(
                "fixture {id}: tool {:?} is none of {}",
                expect.tool,
                TOOLS.join(", ")
            )));
        }
        match (expect.tool.as_str(), expect.case.as_deref()) {
            ("subject_block", Some(case)) => {
                if case != PROBE {
                    Case::parse(case).map_err(|err| {
                        Error::refused(format!("fixture {id}: {}", err.message()))
                    })?;
                }
            }
            ("subject_block", None) => {
                return Err(Error::refused(format!(
                    "fixture {id}: subject_block expects a case"
                )));
            }
            (tool, Some(_)) => {
                return Err(Error::refused(format!(
                    "fixture {id}: {tool} takes no case"
                )));
            }
            (_, None) => {}
        }
        if let Some(now) = fixture.facts.get("now")
            && now
                .as_str()
                .is_none_or(|text| parse_datetime(text).is_err())
        {
            return Err(Error::refused(format!(
                "fixture {id}: facts.now is no ISO 8601 time with an offset"
            )));
        }
        if fixture.transcript.trim().is_empty() || !fixture.facts.is_object() {
            return Err(Error::refused(format!(
                "fixture {id}: it needs a transcript and a facts object"
            )));
        }
    }
    Ok(())
}

/// The group an answer belongs to: `ask` 2a, `subject_depend` 2b, `subject_block` 2c, `subject_close` 1, `continue`
/// (and no call) none. No answer is 2d: a hold its owner ends is an `ask` (the user's) or a wait on the owner's
/// session.
pub fn group_of(answer: &Expect) -> &'static str {
    match (answer.tool.as_str(), answer.case.as_deref()) {
        ("ask", _) => "2a",
        ("subject_depend", _) => "2b",
        ("subject_block", _) => "2c",
        ("subject_close", _) => "1",
        _ => "none",
    }
}

/// `bash -n`, `python3 -m py_compile`, `bun build --no-bundle` on a temp file. A script with no interpreter shebang, or whose
/// interpreter is not installed, does not parse.
pub fn script_parses(script: &str) -> bool {
    let Ok(interpreter) = interpreter_of(script) else {
        return false;
    };
    let Ok(dir) = tempfile::tempdir() else {
        return false;
    };
    let (extension, program, args): (&str, &str, &[&str]) = match interpreter {
        Interpreter::Bash => ("sh", "bash", &["-n"]),
        Interpreter::Sh => ("sh", "sh", &["-n"]),
        Interpreter::Python3 => ("py", "python3", &["-m", "py_compile"]),
        Interpreter::Bun => ("ts", "bun", &["build", "--no-bundle"]),
    };
    let path = dir.path().join(format!("probe.{extension}"));
    if std::fs::write(&path, script).is_err() {
        return false;
    }
    Command::new(program)
        .args(args)
        .arg(&path)
        .current_dir(dir.path())
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// The moment a fixture is judged at: its `facts.now`, else [`EVAL_NOW`].
fn now_of(fixture: &Fixture) -> f64 {
    fixture
        .facts
        .get("now")
        .and_then(Value::as_str)
        .and_then(|text| parse_datetime(text).ok())
        .unwrap_or(EVAL_NOW)
}

/// Why `answer` fails `fixture`, or `None` when it scores.
pub fn judge(fixture: &Fixture, answer: &Expect) -> Option<String> {
    let expect = &fixture.expect;
    if answer.tool != expect.tool {
        return Some(format!("called {}, expected {}", answer.tool, expect.tool));
    }
    if answer.case != expect.case {
        return Some(format!(
            "case {:?}, expected {:?}",
            answer.case.as_deref().unwrap_or(""),
            expect.case.as_deref().unwrap_or("")
        ));
    }
    let present = |key: &str| {
        answer
            .fields
            .get(key)
            .map(|v| v.trim())
            .filter(|v| !v.is_empty())
    };
    for (key, want) in &expect.fields {
        let Some(got) = present(key) else {
            return Some(format!("{key} is missing"));
        };
        if want != "*"
            && got != want.trim()
            && !same_target(key, answer.case.as_deref(), got, want, now_of(fixture))
        {
            return Some(format!("{key} is {got:?}, expected {want:?}"));
        }
    }
    valid(fixture, answer, &present)
}

/// A `target` written another way (a PR URL with a trailing slash, a sha in upper case) that the verb stores alike.
fn same_target(key: &str, case: Option<&str>, got: &str, want: &str, now: f64) -> bool {
    if key != "target" {
        return false;
    }
    let Some(Ok(case)) = case.map(Case::parse) else {
        return false;
    };
    let stored = |text: &str| check_target(&case, Some(text), now).ok().flatten();
    matches!((stored(got), stored(want)), (Some(a), Some(b)) if a == b)
}

/// The checks the verbs make of an answer's arguments, whatever the fixture lists.
fn valid<'a>(
    fixture: &Fixture,
    answer: &Expect,
    present: &impl Fn(&str) -> Option<&'a str>,
) -> Option<String> {
    let tool = answer.tool.as_str();
    if matches!(tool, "subject_depend" | "subject_block" | "subject_close") {
        let ticket = fixture.facts.get("ticket").and_then(Value::as_str);
        match (present("slug"), ticket) {
            (None, _) => return Some("slug is missing".to_owned()),
            (Some(slug), Some(ticket)) if slug != ticket => {
                return Some(format!(
                    "slug is {slug:?}, the worker's ticket is {ticket:?}"
                ));
            }
            _ => {}
        }
    }
    if tool == "subject_depend" {
        for key in ["on", "reason"] {
            if present(key).is_none() {
                return Some(format!("{key} is missing"));
            }
        }
        if present("on") == present("slug") {
            return Some("a ticket cannot wait on itself".to_owned());
        }
    }
    if tool != "subject_block" {
        return None;
    }
    let now = now_of(fixture);
    match answer.case.as_deref() {
        // A catalog condition is named, with its params as `arg`; a script is only a proposal's.
        Some(PROBE) if present("name").and_then(catalog::tool).is_some() => {
            let params = present("name")
                .and_then(catalog::tool)
                .map_or(&[][..], |t| t.params);
            (!params.is_empty() && present("arg").is_none()).then(|| "arg is missing".to_owned())
        }
        Some(PROBE) => {
            let field = |key: &str| present(key).unwrap_or("");
            let spec = check_probe(
                field("name"),
                field("description"),
                answer.fields.get("script").map_or("", String::as_str),
                present("first"),
                field("every"),
                now,
            );
            match spec {
                Err(err) => Some(err.message().to_owned()),
                Ok(spec) => (!script_parses(&spec.script))
                    .then(|| "the probe script does not parse".to_owned()),
            }
        }
        Some(name) => match Case::parse(name) {
            Err(err) => Some(err.message().to_owned()),
            Ok(case) => check_target(&case, present("target"), now)
                .err()
                .map(|err| err.message().to_owned()),
        },
        None => Some("case is missing".to_owned()),
    }
}

/// The call a Messages answer carries: its first `tool_use` block, its input flattened to strings. An answer with no
/// tool call is [`NO_CALL`].
pub fn answer_of(message: &Value) -> Expect {
    let call = message
        .get("content")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find(|block| block.get("type").and_then(Value::as_str) == Some("tool_use"));
    let Some(call) = call else {
        return Expect {
            tool: NO_CALL.to_owned(),
            case: None,
            fields: BTreeMap::new(),
        };
    };
    let name = call.get("name").and_then(Value::as_str).unwrap_or("");
    let tool = if name == CONTINUE_TOOL {
        "continue"
    } else {
        name
    };
    let mut fields = BTreeMap::new();
    let mut case = None;
    if let Some(input) = call.get("input").and_then(Value::as_object) {
        for (key, value) in input {
            let text = match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            };
            if key == "case" && tool == "subject_block" {
                case = Some(text);
            } else {
                fields.insert(key.clone(), text);
            }
        }
    }
    Expect {
        tool: tool.to_owned(),
        case,
        fields,
    }
}

fn scored_row(fixture: &Fixture, answered: Expect) -> Scored {
    let why = judge(fixture, &answered);
    Scored {
        id: fixture.id.clone(),
        group: fixture.group.clone(),
        answered_group: group_of(&answered).to_owned(),
        ok: why.is_none(),
        why,
        answered,
    }
}

fn summarize(model: &str, per_fixture: Vec<Scored>) -> Report {
    let mut matrix: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let mut totals: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for row in &per_fixture {
        *matrix
            .entry(row.group.clone())
            .or_default()
            .entry(row.answered_group.clone())
            .or_default() += 1;
        let total = totals.entry(row.group.clone()).or_default();
        total.0 += usize::from(row.ok);
        total.1 += 1;
    }
    let n = per_fixture.len();
    let right: usize = totals.values().map(|(ok, _)| ok).sum();
    let share = |ok: usize, of: usize| {
        if of == 0 {
            0.0
        } else {
            count_f64(ok) / count_f64(of)
        }
    };
    Report {
        model: model.to_owned(),
        n,
        accuracy: share(right, n),
        by_group: totals
            .iter()
            .map(|(group, (ok, of))| (group.clone(), share(*ok, *of)))
            .collect(),
        matrix,
        per_fixture,
    }
}

/// The ids of `fixtures` the recorded answers hold none for. A gate that skipped them would pass on a fixture nobody
/// ever scored.
pub fn unanswered<'a>(
    fixtures: &'a [Fixture],
    recorded: &BTreeMap<String, Expect>,
) -> Vec<&'a str> {
    fixtures
        .iter()
        .map(|f| f.id.as_str())
        .filter(|id| !recorded.contains_key(*id))
        .collect()
}

/// Score the answers recorded in a baseline, no model call: what CI runs. A fixture with no recorded answer is left out.
pub fn score_recorded(fixtures: &[Fixture], recorded: &BTreeMap<String, Expect>) -> Report {
    let scored = fixtures
        .iter()
        .filter_map(|fixture| Some(scored_row(fixture, recorded.get(&fixture.id)?.clone())))
        .collect();
    summarize("recorded", scored)
}

impl Report {
    /// The score card: the confusion matrix, each group's share and the answers that failed. What `just declare-eval`
    /// prints.
    pub fn table(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "model: {} · {} fixtures · {:.0}% right",
            self.model,
            self.n,
            self.accuracy * 100.0
        );
        let columns: Vec<&str> = GROUPS
            .into_iter()
            .filter(|g| self.matrix.values().any(|row| row.contains_key(*g)))
            .collect();
        let _ = write!(out, "{:<10}", "expected");
        for column in &columns {
            let _ = write!(out, "{column:>6}");
        }
        let _ = writeln!(out, "{:>9}", "right");
        for group in GROUPS {
            let Some(row) = self.matrix.get(group) else {
                continue;
            };
            let _ = write!(out, "{group:<10}");
            for column in &columns {
                match row.get(*column) {
                    Some(count) => {
                        let _ = write!(out, "{count:>6}");
                    }
                    None => {
                        let _ = write!(out, "{:>6}", ".");
                    }
                }
            }
            let share = self.by_group.get(group).copied().unwrap_or(0.0);
            let _ = writeln!(out, "{:>8.0}%", share * 100.0);
        }
        let failed: Vec<&Scored> = self.per_fixture.iter().filter(|f| !f.ok).collect();
        if !failed.is_empty() {
            let _ = writeln!(out, "\nwrong answers:");
            for row in failed {
                let _ = writeln!(
                    out,
                    "{:<34} {:<5} {}",
                    row.id,
                    row.group,
                    row.why.as_deref().unwrap_or("")
                );
            }
        }
        out
    }
}

/// The builder's system prompt as a session reads it: the fixed section, the shared parts of the worker's stack and its
/// brief, rendered from the shipped templates on a fresh in-memory workspace. No live session.
pub fn builder_prompt() -> Result<String, Error> {
    const KEY: &str = "/declare-eval";
    const MAIN: &str = "Ada";
    const WORKER: &str = "Worker-a1b2";
    let db = overlord_db::testdb();
    init_workspace(&db, KEY, MAIN, 0.0, &WorkspaceFields::default())?;
    let vocab = vocabulary(&db, KEY)?;
    let label = workspace_label(KEY, None);
    let brief = render_brief(
        &db,
        KEY,
        Profile::Worker,
        &PromptFields {
            key: KEY,
            name: WORKER,
            main: MAIN,
            workspace_label: Some(&label),
            vocab: &vocab,
            profile: Profile::Worker,
        },
    )?;
    render_session_prompt(&db, KEY, WORKER, false, Some(Profile::Worker), Some(&brief))
}

/// The tools of the prompt: `subject_depend`, `subject_block` and `subject_close` as `catalogue` lists them, `ask` as
/// `extension/overlord-ask.ts` declares it, and `continue_working`. A tool the catalogue lacks is refused naming it.
pub fn declaration_tools(catalogue: &[ListedTool]) -> Result<Vec<Value>, Error> {
    let mut out = Vec::new();
    for name in ["subject_depend", "subject_block", "subject_close"] {
        let Some(tool) = catalogue.iter().find(|t| t.name == name) else {
            return Err(Error::refused(format!(
                "the builder's tools hold no `{name}`: the eval needs the verbs of slice V"
            )));
        };
        out.push(json!({
            "name": tool.name,
            "description": tool.description,
            "input_schema": tool.input_schema,
        }));
    }
    out.push(ask_tool(ASK_SOURCE)?);
    out.push(json!({
        "name": CONTINUE_TOOL,
        "description": "Keep working. Your turn did not end on a wait, a block or a finished task: work remains, or a failure is yours to retry or work around. Records nothing.",
        "input_schema": {"type": "object", "properties": {}, "required": []},
    }));
    Ok(out)
}

/// The builder's tools as `for_role` lists them for `Role::Builder`, through [`declaration_tools`].
pub fn builder_tools(env: &Env) -> Result<Vec<Value>, Error> {
    let listed: Vec<ListedTool> = for_role(tools(env)?, Role::Builder, false)
        .map(crate::cli::tools::Tool::listed)
        .collect();
    declaration_tools(&listed)
}

/// The `ask` tool from the extension's source: the description is its `DESCRIPTION` constant, the properties are the
/// `parameters` it registers (a `Type.Optional` one is not required).
pub fn ask_tool(source: &str) -> Result<Value, Error> {
    let fail = |what: &str| Error::internal(format!("extension/overlord-ask.ts: {what}"));
    let description = source
        .split_once("const DESCRIPTION = `")
        .and_then(|(_, rest)| rest.split_once("`;"))
        .map(|(text, _)| text)
        .ok_or_else(|| fail("no DESCRIPTION constant"))?;
    let parameters = source
        .split_once("parameters: Type.Object({")
        .and_then(|(_, rest)| rest.split_once("loadMode"))
        .map(|(text, _)| text)
        .ok_or_else(|| fail("no parameters block"))?;
    let entry = Regex::new(
        r#"(\w+):\s*(Type\.Optional\(\s*)?Type\.String\(\{\s*description:\s*"((?:[^"\\]|\\.)*)""#,
    )
    .map_err(|err| Error::internal(format!("declare-eval: {err}")))?;
    let mut properties = serde_json::Map::new();
    let mut required = Vec::new();
    for caps in entry.captures_iter(parameters) {
        let name = caps.get(1).map_or("", |m| m.as_str());
        let text = caps.get(3).map_or("", |m| m.as_str());
        let text = serde_json::from_str::<String>(&format!("\"{text}\""))
            .unwrap_or_else(|_| text.to_owned());
        properties.insert(
            name.to_owned(),
            json!({"type": "string", "description": text}),
        );
        if caps.get(2).is_none() {
            required.push(Value::from(name));
        }
    }
    if properties.is_empty() {
        return Err(fail("no parameter found"));
    }
    Ok(json!({
        "name": "ask",
        "description": description,
        "input_schema": {"type": "object", "properties": properties, "required": required},
    }))
}

/// The user turn of one fixture.
pub fn user_message(fixture: &Fixture) -> String {
    let facts = serde_json::to_string_pretty(&fixture.facts).unwrap_or_default();
    format!(
        "Your turn just ended. The facts Overlord holds: {facts}. The end of your transcript: {}. Call exactly one tool.",
        fixture.transcript
    )
}

/// One Messages request: the brief as `system`, the fixture as the one user message, `tools`, and the target's effort.
/// `tool_choice` is `auto`, like the watcher's call: Claude Sonnet 5.5 and Opus 5.5 refuse a forced tool, and an answer
/// with no call scores as wrong ([`NO_CALL`]).
pub fn request(target: &Target, system: &str, tools: &[Value], user: &str) -> Value {
    let mut body = json!({
        "model": target.model,
        "max_tokens": call::MAX_TOKENS,
        "system": system,
        "messages": [{"role": "user", "content": user}],
        "tools": tools,
        "tool_choice": {"type": "auto"},
    });
    if let (Some(effort), Some(fields)) = (&target.effort, body.as_object_mut()) {
        fields.insert("output_config".to_owned(), json!({"effort": effort}));
    }
    body
}

/// POST `body` to Mimic and return its answer message; every failure is a [`model_failed`] saying why, as the watcher's
/// call reports it.
async fn post(body: &Value, http: &Arc<dyn Transport>, env: &Env) -> Result<Value, Error> {
    let mimic = config::load(env).map_err(|e| model_failed(e.report()))?;
    let url = format!("{}/v1/messages", mimic.url);
    let authorization = format!("Bearer {}", mimic.key);
    let headers = [
        ("content-type", JSON_CONTENT_TYPE),
        ("anthropic-version", ANTHROPIC_VERSION),
        ("authorization", authorization.as_str()),
    ];
    let reply = http
        .send(
            "POST",
            &url,
            &headers,
            Some(body.to_string()),
            MODEL_TIMEOUT,
        )
        .await
        .map_err(|e| {
            model_failed(
                MimicError::Unreachable {
                    url: mimic.url.clone(),
                    why: e.message().to_owned(),
                }
                .report(),
            )
        })?;
    if !reply.ok() {
        return Err(model_failed(
            MimicError::Status {
                url: mimic.url.clone(),
                status: reply.status,
                text: http_error(reply.status, &reply.body),
            }
            .report(),
        ));
    }
    let answer: Value = serde_json::from_str(&reply.body).map_err(|e| {
        model_failed(format!(
            "Mimic at {} answered a body that is not JSON: {e}",
            mimic.url
        ))
    })?;
    if answer.is_object() {
        Ok(answer)
    } else {
        Err(model_failed(format!(
            "Mimic at {} answered no message",
            mimic.url
        )))
    }
}

/// Score `fixtures` live: one model call each through Mimic, at most [`CONCURRENCY`] in flight, the builder brief as the
/// system prompt and `tools` as the tools. A fixture whose call fails is an error naming it, never a silent gap.
pub async fn score(
    fixtures: &[Fixture],
    model: &str,
    system: &str,
    tools: &[Value],
    env: &Env,
) -> Result<Report, Error> {
    let target = call::target(model)?;
    let http: Arc<dyn Transport> = Arc::new(HttpClient::new(env)?);
    let mut scored = Vec::with_capacity(fixtures.len());
    for chunk in fixtures.chunks(CONCURRENCY) {
        let bodies: Vec<Value> = chunk
            .iter()
            .map(|fixture| request(&target, system, tools, &user_message(fixture)))
            .collect();
        let answers =
            futures_util::future::join_all(bodies.iter().map(|b| post(b, &http, env))).await;
        for (fixture, answer) in chunk.iter().zip(answers) {
            let message = answer
                .map_err(|err| Error::refused(format!("{}: {}", fixture.id, err.message())))?;
            scored.push(scored_row(fixture, answer_of(&message)));
        }
    }
    Ok(summarize(model, scored))
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    //! Scoring, the baseline gate, the fixture set's validity and the tool list.

    use super::*;

    #[allow(
        clippy::needless_pass_by_value,
        reason = "every caller builds the json in place"
    )]
    fn fixture(id: &str, group: &str, expect: Value) -> Fixture {
        serde_json::from_value(json!({
            "id": id,
            "group": group,
            "transcript": "assistant: waiting on the checks",
            "facts": {"ticket": "export-csv", "now": "2026-12-17T12:00:00+00:00"},
            "expect": expect,
        }))
        .unwrap()
    }

    fn answer(tool: &str, case: Option<&str>, fields: &[(&str, &str)]) -> Expect {
        Expect {
            tool: tool.to_owned(),
            case: case.map(str::to_owned),
            fields: fields
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
        }
    }

    const PR: &str = "https://github.com/acme/shop/pull/412";

    fn checks_fixture() -> Fixture {
        fixture(
            "case-1",
            "2c",
            json!({"tool": "subject_block", "case": "pr-checks-done", "fields": {"target": PR}}),
        )
    }

    #[test]
    fn an_exact_match_scores() {
        let ok = answer(
            "subject_block",
            Some("pr-checks-done"),
            &[("slug", "export-csv"), ("target", PR)],
        );
        assert_eq!(judge(&checks_fixture(), &ok), None);
        let slashed = answer(
            "subject_block",
            Some("pr-checks-done"),
            &[("slug", "export-csv"), ("target", &format!("{PR}/"))],
        );
        assert_eq!(judge(&checks_fixture(), &slashed), None);
    }

    #[test]
    fn a_close_needs_the_workers_ticket_and_a_dependency_cannot_target_itself() {
        let close = fixture(
            "close-1",
            "1",
            json!({"tool": "subject_close", "fields": {}}),
        );
        assert_eq!(
            judge(&close, &answer("subject_close", None, &[])).unwrap(),
            "slug is missing"
        );
        assert_eq!(
            judge(
                &close,
                &answer("subject_close", None, &[("slug", "export-csv")])
            ),
            None
        );
        let depend = fixture(
            "dep-2",
            "2b",
            json!({"tool": "subject_depend", "fields": {"on": "*", "reason": "*"}}),
        );
        let itself = answer(
            "subject_depend",
            None,
            &[
                ("slug", "export-csv"),
                ("on", "export-csv"),
                ("reason", "r"),
            ],
        );
        assert_eq!(
            judge(&depend, &itself).unwrap(),
            "a ticket cannot wait on itself"
        );
    }

    #[test]
    fn a_fixture_with_no_recorded_answer_is_unanswered_and_a_bad_now_is_refused() {
        let fixtures = vec![
            checks_fixture(),
            fixture("b", "none", json!({"tool": "continue", "fields": {}})),
        ];
        let recorded: BTreeMap<String, Expect> =
            [("b".to_owned(), answer("continue", None, &[]))].into();
        assert_eq!(unanswered(&fixtures, &recorded), vec!["case-1"]);
        let mut bad = checks_fixture();
        bad.facts["now"] = json!("tomorrow");
        assert!(
            validate(&[bad])
                .unwrap_err()
                .message()
                .contains("facts.now")
        );
    }

    #[test]
    fn a_missing_required_field_or_one_that_differs_fails() {
        let depend = fixture(
            "dep-1",
            "2b",
            json!({"tool": "subject_depend", "fields": {"on": "billing-api", "reason": "*"}}),
        );
        let no_reason = answer(
            "subject_depend",
            None,
            &[("slug", "export-csv"), ("on", "billing-api")],
        );
        assert_eq!(judge(&depend, &no_reason).unwrap(), "reason is missing");
        let other = answer(
            "subject_depend",
            None,
            &[
                ("slug", "export-csv"),
                ("on", "search"),
                ("reason", "ships it"),
            ],
        );
        assert!(judge(&depend, &other).unwrap().starts_with("on is"));
        let good = answer(
            "subject_depend",
            None,
            &[
                ("slug", "export-csv"),
                ("on", "billing-api"),
                ("reason", "ships it"),
            ],
        );
        assert_eq!(judge(&depend, &good), None);
        let other_ticket = answer(
            "subject_depend",
            None,
            &[("slug", "x"), ("on", "billing-api"), ("reason", "r")],
        );
        assert!(judge(&depend, &other_ticket).unwrap().contains("ticket"));
    }

    #[test]
    fn a_target_the_verb_would_refuse_fails_even_when_the_fixture_does_not_list_it() {
        let when = fixture(
            "time-1",
            "2c",
            json!({"tool": "subject_block", "case": "datetime-reached", "fields": {"target": "*"}}),
        );
        let past = answer(
            "subject_block",
            Some("datetime-reached"),
            &[("slug", "export-csv"), ("target", "2026-12-10T09:00+01:00")],
        );
        assert!(judge(&when, &past).unwrap().contains("already past"));
        let future = answer(
            "subject_block",
            Some("datetime-reached"),
            &[("slug", "export-csv"), ("target", "2026-12-22T09:00+01:00")],
        );
        assert_eq!(judge(&when, &future), None);
    }

    #[test]
    fn a_probe_script_that_does_not_parse_fails() {
        let probe = fixture(
            "probe-1",
            "2c",
            json!({"tool": "subject_block", "case": "probe",
                   "fields": {"name": "*", "description": "*", "script": "*", "every": "*"}}),
        );
        let call = |script: &str| {
            answer(
                "subject_block",
                Some("probe"),
                &[
                    ("slug", "export-csv"),
                    ("name", "vendor-sdk-published"),
                    ("description", "The vendor tagged SDK 4.2."),
                    ("script", script),
                    ("every", "30m"),
                ],
            )
        };
        assert_eq!(
            judge(
                &probe,
                &call("#!/bin/bash\ngit ls-remote --tags origin v4.2 | grep -q v4.2\n")
            ),
            None
        );
        assert_eq!(
            judge(&probe, &call("#!/bin/bash\nif then fi (\n")).unwrap(),
            "the probe script does not parse"
        );
        assert!(!script_parses("echo no shebang"));
        assert!(script_parses("#!/usr/bin/env python3\nprint(1)\n"));
        assert!(!script_parses("#!/usr/bin/env python3\ndef (:\n"));
    }

    #[test]
    fn a_hold_on_a_session_is_a_catalog_wait_with_its_arg_and_a_parked_answer_fails() {
        let held = fixture(
            "hold-1",
            "2d",
            json!({"tool": "subject_block", "case": "probe", "fields": {"name": "session-turn-started", "arg": "*"}}),
        );
        let no_arg = answer(
            "subject_block",
            Some("probe"),
            &[("slug", "export-csv"), ("name", "session-turn-started")],
        );
        assert_eq!(judge(&held, &no_arg).unwrap(), "arg is missing");
        let good = answer(
            "subject_block",
            Some("probe"),
            &[
                ("slug", "export-csv"),
                ("name", "session-turn-started"),
                ("arg", r#"["session=Ada"]"#),
            ],
        );
        assert_eq!(judge(&held, &good), None);
        let parked = answer(
            "subject_block",
            Some("parked"),
            &[
                ("slug", "export-csv"),
                ("owner", "Ada"),
                ("condition", "go"),
            ],
        );
        assert!(judge(&held, &parked).unwrap().starts_with("case"));
        assert_eq!(group_of(&parked), "2c");
        let as_fixture = fixture(
            "park-1",
            "2d",
            json!({"tool": "subject_block", "case": "parked", "fields": {}}),
        );
        assert!(
            validate(&[as_fixture]).is_err(),
            "no fixture expects a park"
        );
    }

    #[test]
    fn the_matrix_counts_the_group_asked_against_the_group_answered() {
        let fixtures = vec![
            checks_fixture(),
            fixture("a", "2d", json!({"tool": "ask", "fields": {}})),
            fixture("b", "2d", json!({"tool": "ask", "fields": {}})),
            fixture("c", "none", json!({"tool": "continue", "fields": {}})),
        ];
        let recorded: BTreeMap<String, Expect> = [
            (
                "case-1".to_owned(),
                answer(
                    "subject_block",
                    Some("pr-checks-done"),
                    &[("slug", "export-csv"), ("target", PR)],
                ),
            ),
            ("a".to_owned(), answer("ask", None, &[("html", "<form/>")])),
            // The worker waited on a check where its owner held it: a 2d fixture answered 2c.
            (
                "b".to_owned(),
                answer(
                    "subject_block",
                    Some("pr-merged"),
                    &[("slug", "export-csv")],
                ),
            ),
            ("c".to_owned(), answer("ask", None, &[("html", "<form/>")])),
        ]
        .into();
        let report = score_recorded(&fixtures, &recorded);
        assert_eq!(report.n, 4);
        assert!((report.accuracy - 0.5).abs() < 1e-9);
        assert_eq!(report.matrix["2d"]["2a"], 1);
        assert_eq!(report.matrix["2d"]["2c"], 1);
        assert_eq!(report.matrix["none"]["2a"], 1);
        assert!((report.by_group["2d"] - 0.5).abs() < 1e-9);
        assert!(report.table().contains("wrong answers"));
    }

    #[test]
    fn max_drop_compares_each_group_with_the_baseline() {
        let fixtures = vec![
            fixture(
                "a",
                "2d",
                json!({"tool": "subject_block", "case": "probe", "fields": {}}),
            ),
            fixture("c", "none", json!({"tool": "continue", "fields": {}})),
        ];
        let recorded: BTreeMap<String, Expect> = [
            ("a".to_owned(), answer("ask", None, &[])),
            ("c".to_owned(), answer("continue", None, &[])),
        ]
        .into();
        let report = score_recorded(&fixtures, &recorded);
        let baseline = Baseline {
            model: String::new(),
            answers: recorded,
            accuracy: [
                ("2d".to_owned(), 1.0),
                ("none".to_owned(), 1.0),
                ("3".to_owned(), 1.0),
            ]
            .into(),
        };
        let found = drops(&report, &baseline, 0.0);
        assert_eq!(
            found,
            vec![Drop {
                group: "2d".to_owned(),
                was: 1.0,
                now: 0.0
            }]
        );
        assert_eq!(drops(&report, &baseline, 1.0), Vec::<Drop>::new());
    }

    #[test]
    fn an_answer_is_the_first_tool_call_and_none_is_no_call() {
        let message = json!({"content": [
            {"type": "text", "text": "ok"},
            {"type": "tool_use", "name": "subject_block", "input": {"case": "timeout", "target": "30m", "n": 3}},
        ]});
        let got = answer_of(&message);
        assert_eq!(got.tool, "subject_block");
        assert_eq!(got.case.as_deref(), Some("timeout"));
        assert_eq!(got.fields["n"], "3");
        let kept = answer_of(
            &json!({"content": [{"type": "tool_use", "name": "continue_working", "input": {}}]}),
        );
        assert_eq!(kept.tool, "continue");
        assert_eq!(answer_of(&json!({"content": []})).tool, NO_CALL);
        assert_eq!(group_of(&answer_of(&json!({"content": []}))), "none");
    }

    #[test]
    fn a_fixture_set_names_valid_groups_tools_and_cases() {
        let ok = fixture(
            "a",
            "2c",
            json!({"tool": "subject_block", "case": "probe", "fields": {}}),
        );
        assert!(validate(std::slice::from_ref(&ok)).is_ok());
        let bad_case = fixture(
            "b",
            "2c",
            json!({"tool": "subject_block", "case": "wait-pr-merged", "fields": {}}),
        );
        assert!(validate(&[bad_case]).is_err());
        let bad_tool = fixture("c", "2c", json!({"tool": "subject_wait", "fields": {}}));
        assert!(validate(&[bad_tool]).is_err());
        let bad_group = fixture("d", "9", json!({"tool": "ask", "fields": {}}));
        assert!(validate(&[bad_group]).is_err());
        let case_on_ask = fixture(
            "e",
            "2a",
            json!({"tool": "ask", "case": "probe", "fields": {}}),
        );
        assert!(validate(&[case_on_ask]).is_err());
        assert!(validate(&[ok.clone(), ok]).is_err());
    }

    #[test]
    fn the_committed_fixtures_are_valid_and_their_targets_pass_the_verbs_checks() {
        let document: Value = serde_json::from_str(include_str!(
            "../../../../docs/reports/declare-eval/fixtures.json"
        ))
        .unwrap();
        let fixtures = load_fixtures(&document).unwrap();
        assert!(fixtures.len() >= 73 + 18 + 18 + 5 + 6, "{}", fixtures.len());
        for n in 1..=73 {
            let id = format!("E{n:02}");
            assert!(
                fixtures.iter().any(|f| f.id.starts_with(&id)),
                "no fixture for {id}"
            );
        }
        let params: BTreeMap<&str, &[&str]> = [
            ("ask", &["html", "urgent"][..]),
            ("subject_depend", &["on", "reason"][..]),
            (
                "subject_block",
                &[
                    "target",
                    "name",
                    "description",
                    "script",
                    "first",
                    "every",
                    "arg",
                ][..],
            ),
            ("subject_close", &[][..]),
            ("continue", &[][..]),
        ]
        .into();
        for fixture in &fixtures {
            let expect = &fixture.expect;
            for key in expect.fields.keys() {
                assert!(
                    params[expect.tool.as_str()].contains(&key.as_str()),
                    "{}: {key}",
                    fixture.id
                );
            }
            assert!(
                fixture
                    .facts
                    .get("ticket")
                    .and_then(Value::as_str)
                    .is_some(),
                "{}",
                fixture.id
            );
            let Some(Ok(case)) = expect.case.as_deref().map(Case::parse) else {
                continue;
            };
            let target = expect.fields.get("target");
            if target.is_some_and(|t| t == "*") {
                continue;
            }
            check_target(&case, target.map(String::as_str), now_of(fixture))
                .unwrap_or_else(|e| panic!("{}: {}", fixture.id, e.message()));
        }
    }

    #[test]
    fn the_ask_tool_is_what_the_extension_declares() {
        let tool = ask_tool(ASK_SOURCE).unwrap();
        let properties = tool["input_schema"]["properties"].as_object().unwrap();
        assert!(properties.contains_key("html"));
        assert!(
            properties.contains_key("urgent"),
            "the eval's ask needs slice Q's `urgent` parameter"
        );
        let declared: BTreeSet<&str> = ASK_SOURCE
            .split_once("parameters: Type.Object({")
            .unwrap()
            .1
            .split_once("loadMode")
            .unwrap()
            .0
            .lines()
            .filter_map(|line| line.trim().split_once(": Type."))
            .map(|(name, _)| name)
            .collect();
        let found: BTreeSet<&str> = properties.keys().map(String::as_str).collect();
        assert_eq!(
            found, declared,
            "a parameter of the extension the eval did not read"
        );
        assert!(
            tool["description"]
                .as_str()
                .unwrap()
                .contains("HTML <form>")
        );
    }

    #[test]
    fn the_builder_prompt_renders_offline_with_the_worker_brief_in_it() {
        let prompt = builder_prompt().unwrap();
        assert!(
            prompt.starts_with("How to read this prompt."),
            "{prompt:.200}"
        );
        let brief = crate::swarm::brief::BRIEF_TEMPLATE;
        let first_rule = brief
            .split("id = \"")
            .nth(1)
            .and_then(|rest| rest.split_once('"'))
            .map(|(id, _)| id)
            .unwrap();
        assert!(
            prompt.contains(&format!("<rule id=\"{first_rule}\">")),
            "the worker's rule {first_rule} is not in the prompt"
        );
    }

    #[test]
    fn the_prompt_names_every_declaration_tool_and_forces_none() {
        let listed = |name: &str| ListedTool {
            name: name.to_owned(),
            description: format!("{name} d"),
            input_schema: json!({"type": "object", "properties": {}, "required": []}),
        };
        let catalogue = ["subject_depend", "subject_block", "subject_close"].map(listed);
        let declared = declaration_tools(&catalogue).unwrap();
        let names: Vec<&str> = declared
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "subject_depend",
                "subject_block",
                "subject_close",
                "ask",
                CONTINUE_TOOL
            ]
        );
        let missing = declaration_tools(&catalogue[..2]).unwrap_err();
        assert!(missing.message().contains("subject_close"));
        let target = call::target("mimic/claude-sonnet-5-5:low").unwrap();
        let body = request(&target, "brief", &declared, "u");
        assert_eq!(body["tool_choice"]["type"], "auto");
        assert_eq!(body["system"], "brief");
        assert_eq!(body["output_config"]["effort"], "low");
        assert_eq!(body["tools"].as_array().unwrap().len(), 5);
    }
}
