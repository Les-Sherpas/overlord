//! The overlord verbs each session role calls as MCP tools (`POST /api/mcp`): one curated table over the verb tree. A
//! tool is a leaf; its name, its JSON Schema and the argv a call builds come from the leaf's options, so a tool never
//! carries logic of its own: the call runs the verb through the same dispatcher as `POST /api/verb`, its access class
//! and its gates included. The table only narrows what a role sees and words it for the model.
//!
//! Never a property: `project` (the workspace is the token's), the caller's own name (filled from the token), and the
//! options an entry drops. A file option is its text (`bodyFile` → `body`), sent as the verb's stdin.
//!
//! A description is its verb's help, the text `overlord <verb> -h` prints, so the two cannot diverge; a Vigie leaf's
//! help is Vigie's own, so its description lives in the table's `about` instead. Every text a tool publishes (its
//! description, each argument's doc, and a refusal the verb words for the shell) is translated by [`Names`] into tool
//! terms: `--slot` is `slot`, `` `merge status` `` is `merge_status`, `overlord lens set` is `lens_set`.

use std::sync::OnceLock;

use overlord_core::Error;
use overlord_core::cli::argv::{Opt, OptKind, flag_of};
use serde_json::{Map, Value, json};

use super::Registry;
use super::access::{Access, access_of, client_inputs};
/// Re-exported for `tests/lavish_cli.rs`, held by an open pull request; new code imports [`crate::profile::Role`].
pub use crate::profile::Role;

/// The role's MCP wording.
impl Role {
    /// What `initialize` tells the model about its tools.
    pub const fn instructions(self) -> &'static str {
        match self {
            Role::Main => {
                "These tools are your overlord verbs, the main session's: dispatch tickets, run the sessions, read the board, file documents for the user (`artifact_publish`). Call them; never run `overlord` in a shell. A decision you take is never a question to the user; what only they can decide or do is a `question`. A refusal's text says why and what to do instead."
            }
            Role::Builder => {
                "These tools are your overlord verbs: your ticket's notes, title, waits and close, your merge slot (`merge_order` as soon as you know you will open a pull request, `merge_attach`, `merge_review_start`, `merge_review`, `merge_update`, `merge_cancel`). Start your OMP review with `merge_review_start` and method `omp-review`, then record the verified result with `merge_review`. A different head or merge base needs a new review. The slot is ready after a clean recorded review and green CI on its head. Call these tools; never run `overlord` in a shell. A refusal's text says why and what to do instead."
            }
            Role::Documentalist => {
                "These tools are your overlord verbs: your ticket's notes, title, waits and close, and the workspace's memory. You have no merge slot and no delivery tools: your ticket has no pull request. Call them; never run `overlord` in a shell. A refusal's text says why and what to do instead."
            }
            Role::Orchestrator => {
                "These tools are your overlord verbs, the merge orchestrator's: the merge slots (`merge_plan`, `merge_status`, `merge_call`, `merge_extend`, `merge_revoke`, `merge_waive`, `merge_train_declare`, `merge_train_add`, `merge_train_drop`, `merge_train_end`) and the board's reads. Call them; never run `overlord` in a shell, never merge, push or edit code. A refusal's text says why."
            }
        }
    }
}

const ALL: &[Role] = &Role::ALL;
const MAIN: &[Role] = &[Role::Main];
const BUILDER_MAIN: &[Role] = &[Role::Builder, Role::Main];
/// The verbs of a session's ticket: its record, waits and close. The documentalist's ticket has no pull request, so the
/// merge verbs stay the builder's.
const TICKET_SESSIONS: &[Role] = &[Role::Builder, Role::Documentalist, Role::Main];
const SLOT_READS: &[Role] = &[Role::Builder, Role::Main, Role::Orchestrator];
const BOARD_READS: &[Role] = &[Role::Main, Role::Orchestrator];
const ORCHESTRATOR: &[Role] = &[Role::Orchestrator];
const REVOKERS: &[Role] = &[Role::Orchestrator, Role::Main];
const TRAIN_EDITORS: &[Role] = &[Role::Builder, Role::Orchestrator, Role::Main];

/// One row of the table: a leaf, who gets it, and how it reads to the model.
struct Entry {
    path: &'static str,
    /// The tool's name when not the path's words ([`tool_name`]): `credential search` is `search_credential`.
    name: Option<&'static str>,
    roles: &'static [Role],
    /// A tool only a session placed on a node holds: `/api/mcp` lists it to that session alone, and refuses it to
    /// every other (a session of the central, the user's shell).
    node_only: bool,
    /// The description, for a Vigie leaf only: its verb help is Vigie's own (pinned by `tests/vigie_verbs.rs`). Every
    /// other tool's description is its verb's help, the text `overlord <verb> -h` prints, so the two never diverge.
    about: Option<&'static str>,
    /// Options the tool never shows.
    drop: &'static [&'static str],
    /// Options the tool requires though the verb does not (no checkout's `origin` rides along).
    require: &'static [&'static str],
}

const fn entry(path: &'static str, roles: &'static [Role]) -> Entry {
    Entry {
        path,
        name: None,
        roles,
        node_only: false,
        about: None,
        drop: &[],
        require: &[],
    }
}

/// A row whose tool only a session placed on a node holds.
const fn node_tool(path: &'static str, roles: &'static [Role]) -> Entry {
    Entry {
        path,
        name: None,
        roles,
        node_only: true,
        about: None,
        drop: &[],
        require: &[],
    }
}

/// A Vigie leaf's row: its description written here, since its verb help is Vigie's own.
const fn vigie(path: &'static str, roles: &'static [Role], text: &'static str) -> Entry {
    Entry {
        path,
        name: None,
        roles,
        node_only: false,
        about: Some(text),
        drop: &[],
        require: &[],
    }
}

/// A row whose tool is named `name`, not after its path.
const fn named(path: &'static str, name: &'static str, roles: &'static [Role]) -> Entry {
    Entry {
        path,
        name: Some(name),
        roles,
        node_only: false,
        about: None,
        drop: &[],
        require: &[],
    }
}

/// A row whose tool hides some options (`drop`) or requires some the verb leaves optional (`require`).
const fn shaped(
    path: &'static str,
    roles: &'static [Role],
    drop: &'static [&'static str],
    require: &'static [&'static str],
) -> Entry {
    Entry {
        path,
        name: None,
        roles,
        node_only: false,
        about: None,
        drop,
        require,
    }
}

/// The options a call fills with the caller's own name: a session speaks and reads as itself.
const CALLER: [&str; 2] = ["from", "session"];
/// The verbs whose `CALLER` option is the caller's own.
const CALLER_FILLED: [&str; 3] = ["subject depend", "subject block", "subject park"];
/// How a file option's help ends: the CLI reads a path or stdin, the tool takes the text itself, so the schema drops it.
pub const FILE_HELP_SUFFIX: &str = " (the CLI reads it from a file path, or - for stdin)";

const TABLE: &[Entry] = &[
    entry("memory recall", ALL),
    entry("voice", ALL),
    // Tickets.
    entry("subject show", ALL),
    entry("subject note", TICKET_SESSIONS),
    entry("subject close", TICKET_SESSIONS),
    entry("subject depend", TICKET_SESSIONS),
    entry("subject block", TICKET_SESSIONS),
    // Parking is the main session's (and the user's): a ticket session waits on a condition or a `timeout` instead.
    entry("subject park", MAIN),
    entry("subject list", MAIN),
    entry("subject reassign", MAIN),
    entry("blocker clear", MAIN),
    entry("subject set-title", TICKET_SESSIONS),
    entry("memory retain", TICKET_SESSIONS),
    // Questions: the one way a session asks the user; asks read by the id their `[ask <id>]` message names.
    named("question ask", "question", TICKET_SESSIONS),
    named("question withdraw", "question_withdraw", TICKET_SESSIONS),
    entry("ask show", MAIN),
    entry("ask list", MAIN),
    // A plugin's author, the main session writing one included: check, lint and look at a folder.
    entry("plugin check", MAIN),
    entry("plugin lint", MAIN),
    entry("plugin screenshot", MAIN),
    // Merge slots. A tool has no checkout whose `origin` names the repository: `repo` is required.
    shaped("merge order", BUILDER_MAIN, &[], &["repo"]),
    entry("merge attach", BUILDER_MAIN),
    entry("merge update", BUILDER_MAIN),
    entry("merge review-start", BUILDER_MAIN),
    entry("merge review", BUILDER_MAIN),
    entry("merge cancel", BUILDER_MAIN),
    entry("merge admin ask", MAIN),
    entry("merge admin request", BUILDER_MAIN),
    entry("merge admin revoke", BUILDER_MAIN),
    entry("merge admin status", SLOT_READS),
    entry("merge push ask", MAIN),
    entry("merge push request", BUILDER_MAIN),
    entry("merge push revoke", BUILDER_MAIN),
    entry("merge push status", SLOT_READS),
    entry("merge status", SLOT_READS),
    entry("merge plan", SLOT_READS),
    entry("merge call", ORCHESTRATOR),
    entry("merge approve", MAIN),
    entry("merge allow-mass-deletion", MAIN),
    entry("merge extend", ORCHESTRATOR),
    entry("merge revoke", REVOKERS),
    entry("merge waive", REVOKERS),
    shaped("merge train declare", TRAIN_EDITORS, &[], &["repo"]),
    entry("merge train end", TRAIN_EDITORS),
    entry("merge train add", TRAIN_EDITORS),
    entry("merge train drop", TRAIN_EDITORS),
    entry("review condition", MAIN),
    // Todos, on Vigie.
    vigie(
        "todo list",
        MAIN,
        "List the user's todos: by default the live rows of the `needs` and `hand` bands, the most pressing level first, then the oldest.\n\nNarrow it with `band`, `source`, `level`, `state` or words in `q`; `sort` and `limit` shape it; `all` adds every band, closed rows included; `json` returns the panel's full rows. Runs on Vigie: listed only while Vigie is on.",
    ),
    vigie(
        "todo set-level",
        MAIN,
        "Change a todo's emergency level: CRITICAL, HIGH, MEDIUM, LOW or NONE.\n\nMain session only; refused for an unknown id. Runs on Vigie: listed only while Vigie is on.",
    ),
    // `source` is `panel` alone without a message, and `panel` is the user's own hand: a session always cites.
    Entry {
        path: "todo add",
        name: None,
        roles: MAIN,
        node_only: false,
        about: Some(
            "Record a todo for the user from the messages it rests on; returns its id.\n\n`from` is required: one string per message, `;`-separated key=value pairs, `channel` and `id` required (e.g. `channel=slack;id=C0123ABCD:1765012345.123456;permalink=https://acme.slack.com/archives/C0123ABCD/p1765012345123456;sender=Ann;date=2026-12-06T09:30:00Z`); the first one is the todo's source. `title` is one line of at most 60 characters; `text` is the finding in one paragraph, and the same text as another todo's is refused. Main session only. Runs on Vigie: listed only while Vigie is on.",
        ),
        drop: &["source"],
        require: &["from"],
    },
    vigie(
        "todo state",
        MAIN,
        "Close a todo you recorded yourself (a wrong source, a duplicate, a finding already settled): done, stale or cancelled, with the reason in `note`.\n\nJournalled like the user's own change on the panel, so his Undo takes it back. Refused for a todo someone else recorded: that one, and any other state, are the user's to change on his panel. Returns the todo. Runs on Vigie: listed only while Vigie is on.",
    ),
    // The user's Artifacts space: any session files a document for them; `end` refuses one another session authored.
    entry("artifact publish", ALL),
    entry("artifact end", ALL),
    entry("artifact list", ALL),
    // Lenses: the verb refuses a worker or documentalist unless Settings → Roles allows its role.
    entry("lens set", ALL),
    entry("lens remove", ALL),
    entry("lens list", ALL),
    // The board.
    entry("dispatch", MAIN),
    entry("table", BOARD_READS),
    entry("status", BOARD_READS),
    entry("supervisor tickets", BOARD_READS),
    vigie(
        "scout show",
        MAIN,
        "Read one scout source's scans, its schedule's last firing and its cursors: whether the source scanned, and where it stopped reading.\n\nRuns on Vigie: listed only while Vigie is on.",
    ),
    // Sessions.
    entry("spawn", MAIN),
    entry("wait-joined", MAIN),
    entry("retire", MAIN),
    entry("session list", MAIN),
    entry("session restart", MAIN),
    entry("main restart", MAIN),
    entry("session set-model", MAIN),
    entry("session retire", MAIN),
    vigie(
        "scout enable",
        MAIN,
        "Switch one scout source on: Vigie then scans it on that source's schedule, and its findings become todos.\n\nRuns on Vigie: listed only while Vigie is on.",
    ),
    vigie(
        "scout disable",
        MAIN,
        "Switch one scout source off: its schedule goes, and what it already read stays read.\n\nRuns on Vigie: listed only while Vigie is on.",
    ),
    // Rules.
    entry("rule list", MAIN),
    entry("rule show", MAIN),
    entry("rule set", MAIN),
    entry("rule clear", MAIN),
    // Projects: the main session groups tickets across repositories; renaming and closing one stay the user's (panel, CLI).
    entry("subject set-project", MAIN),
    entry("project list", MAIN),
    // Roles: the main session makes the custom ticket roles; `role set` and `role remove` wait for the user's approval.
    entry("role list", MAIN),
    entry("role show", MAIN),
    entry("role set", MAIN),
    entry("role remove", MAIN),
    // Nodes of distributed Overlord; enrolling and revoking one are the user's (`access`).
    entry("node list", MAIN),
    entry("node spawn", MAIN),
    entry("node send", MAIN),
    entry("node stop", MAIN),
    entry("node choose", MAIN),
    entry("node move", MAIN),
    entry("node sessions", MAIN),
    entry("node exec", MAIN),
    entry("node host-exec", MAIN),
    entry("node host-exec-lock", MAIN),
    // The user's password manager, through the open window of its vault: builders and the main session alone (the
    // spec's D11).
    named("credential search", "search_credential", BUILDER_MAIN),
    named("credential run", "with_credentials", BUILDER_MAIN),
    // The unlock window: a builder or the main session opens one and reads through it; locking it is the main
    // session's (and the user's).
    named("vault unlock", "unlock_vault", BUILDER_MAIN),
    named("vault lock", "lock_vault", MAIN),
    named("credential get", "get_credential", BUILDER_MAIN),
    // Writing: a value a session's script read is kept under a handle, then one new item is made from handles and
    // values pasted on the Mac, after Touch ID there. Never an update, never a delete.
    named("credential capture", "capture_secret", BUILDER_MAIN),
    named("credential create", "create_credential", BUILDER_MAIN),
    // A node session's own ask: every role holds it, and only a session placed on a node does.
    node_tool("node ask-approval", ALL),
    // Settings, schedules, the user's notifications. `stdin` is the CLI's way to keep a secret out of argv.
    entry("config get", MAIN),
    shaped("config set", MAIN, &["stdin"], &["value"]),
    entry("cron list", MAIN),
    // The user's schedules: what an agent adds or edits waits, paused, for the user to enable it in the panel.
    entry("schedule list", MAIN),
    shaped("schedule add", MAIN, &["paused"], &[]),
    entry("schedule edit", MAIN),
    entry("schedule pause", MAIN),
    entry("schedule resume", MAIN),
    named("schedule rm", "schedule_remove", MAIN),
    named("schedule run", "schedule_run_now", MAIN),
    named("schedule explain", "cron_explain", MAIN),
    vigie(
        "notify",
        MAIN,
        "Send the user one push notification on their phone (ntfy): a short title and a message, for something they must see now, away from the panel.\n\nWhat can wait is a `question` card or an `artifact_publish`. Refused, with the reason, when the push is not sent. Returns `{\"notify\": \"sent\"}`. Listed only while Vigie is on.",
    ),
];

/// One tool: a leaf and the options it shows.
#[derive(Debug, Clone)]
pub struct Tool {
    pub name: String,
    /// The leaf's path, `lens set`.
    pub path: &'static str,
    pub roles: &'static [Role],
    /// Only a session placed on a node holds it (`/api/mcp` lists it to that session alone).
    pub node_only: bool,
    pub description: String,
    /// The options shown, in the leaf's order, with the property each is named by.
    shown: Vec<Shown>,
    /// The option filled with the caller's own name, by its flag.
    caller: Option<String>,
}

#[derive(Debug, Clone)]
struct Shown {
    property: String,
    opt: Opt,
    required: bool,
    /// A file option: its text rides on stdin, the flag reads `-`.
    file: bool,
}

/// A tool's name: its row's own name, else the path's words joined by `_`, `-` as `_`.
pub fn tool_name(path: &str) -> String {
    TABLE
        .iter()
        .find(|row| row.path == path)
        .and_then(|row| row.name)
        .map_or_else(|| path.replace([' ', '-'], "_"), str::to_owned)
}

/// The property an option goes under: its key in `snake_case` (`eta-minutes` → `eta_minutes`, `mcpOnly` → `mcp_only`),
/// a file option by its stem (`bodyFile` → `body`, `file` → `content`). Every tool's arguments read alike.
fn property_of(key: &str, file: bool) -> String {
    let key = if file {
        match key.strip_suffix("File") {
            Some(stem) if !stem.is_empty() => stem,
            _ => "content",
        }
    } else {
        key
    };
    let mut snake = String::with_capacity(key.len() + 4);
    for c in key.chars() {
        match c {
            '-' => snake.push('_'),
            c if c.is_ascii_uppercase() => {
                snake.push('_');
                snake.push(c.to_ascii_lowercase());
            }
            c => snake.push(c),
        }
    }
    snake
}

/// The words a quoted span may start with and still be overlord's own: the product's (`overlord <verb>`) and every
/// tool's name (`lens_set --id`). A span starting with anything else is another program's command (`gh pr edit …
/// --repo`, `git … --auto`, `export NAME=…`) or prose (`<repo>`): its text is the agent's to run or read, so it stays as
/// written.
fn span_words(tools: &[NamedTool]) -> Vec<String> {
    let mut words: Vec<String> = vec!["overlord".to_owned()];
    words.extend(tools.iter().map(|t| t.name.clone()));
    words
}

/// The names a verb's own text uses, in tool terms. A verb's help and refusals are worded for the shell: `--slot` is a
/// flag, `` `merge status` `` a command, `overlord lens set` a shell line. A tool has neither flags nor a shell, so
/// every description, argument doc and refusal is translated here: `slot`, `merge_status`, `lens_set`.
struct Names {
    /// Each flag of the tool whose text is translated (`--slot`) and the property it goes under (`slot`).
    properties: Vec<(String, String)>,
    /// Every tool, longest path first: its path (`merge status`), its name (`merge_status`) and its own flags, which
    /// translate a quoted command naming it (`` `lens_set --id <id>` `` is `lens_set id <id>`).
    tools: Vec<NamedTool>,
    /// The words a translated span may start with (`span_words`).
    words: Vec<String>,
}

struct NamedTool {
    path: String,
    name: String,
    properties: Vec<(String, String)>,
}

/// Whether a quoted span's word ends right here: a space, a closing backtick, or the span's end.
fn is_span_end(after: &str) -> bool {
    after.is_empty() || after.starts_with([' ', '`'])
}

fn flags_of(tool: &Tool) -> Vec<(String, String)> {
    tool.shown
        .iter()
        .map(|s| (flag_of(&s.opt), s.property.clone()))
        .collect()
}

impl Names {
    /// The names of `tools` and the flags of the one whose text is translated (none: no flag is translated).
    fn with(tools: &[Tool], properties: Vec<(String, String)>) -> Names {
        let mut named: Vec<NamedTool> = tools
            .iter()
            .map(|t| NamedTool {
                path: t.path.to_owned(),
                name: t.name.clone(),
                properties: flags_of(t),
            })
            .collect();
        named.sort_by_key(|t| std::cmp::Reverse(t.path.len()));
        let words = span_words(&named);
        Names {
            properties,
            tools: named,
            words,
        }
    }

    /// `text` as a tool's caller reads it.
    fn in_tool_terms(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for t in &self.tools {
            for quoted in [format!("`overlord {}", t.path), format!("`{}", t.path)] {
                for end in ['`', ' '] {
                    out = out.replace(&format!("{quoted}{end}"), &format!("`{}{end}", t.name));
                }
            }
        }
        let mut said = String::with_capacity(out.len());
        let mut quoted = false;
        let mut verbatim = false;
        let mut properties = &self.properties;
        let mut rest = out.as_str();
        while let Some(c) = rest.chars().next() {
            if c == '`' {
                quoted = !quoted;
                // A quoted shell command that is not overlord's (`gh pr edit 1 --repo o/r`, `git remote set-head
                // origin --auto`) is for the agent to run as written: its flags are never ours. A quoted tool
                // (`lens_set --id <id>`) takes that tool's own flags.
                let span = rest.get(1..).unwrap_or_default();
                // Another program's command, or prose (`<repo>`, `#<n>`): its flags are not ours.
                verbatim = quoted
                    && !self
                        .words
                        .iter()
                        .any(|w| span.strip_prefix(w.as_str()).is_some_and(is_span_end));
                properties = self
                    .tools
                    .iter()
                    .filter(|t| {
                        quoted && span.strip_prefix(t.name.as_str()).is_some_and(is_span_end)
                    })
                    .max_by_key(|t| t.name.len())
                    .map_or(&self.properties, |t| &t.properties);
            }
            let flag = rest
                .strip_prefix("--")
                .filter(|after| !verbatim && after.starts_with(|c: char| c.is_ascii_lowercase()))
                .and_then(|after| {
                    let end = after
                        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                        .unwrap_or(after.len());
                    let (name, after) = after.split_at(end);
                    properties
                        .iter()
                        .find(|(flag, _)| flag.strip_prefix("--") == Some(name))
                        .map(|(_, property)| (property, after))
                });
            let Some((property, after)) = flag else {
                said.push(c);
                rest = rest.split_at(c.len_utf8()).1;
                continue;
            };
            if quoted {
                said.push_str(property);
            } else {
                said.push('`');
                said.push_str(property);
                said.push('`');
            }
            rest = after;
        }
        said
    }
}

fn built(registry: &Registry, row: &Entry) -> Result<Tool, Error> {
    let bad = |why: String| Error::internal(format!("tool `{}`: {why}", row.path));
    let leaf = registry
        .leaf(row.path)
        .ok_or_else(|| bad("no such leaf".into()))?;
    match access_of(row.path) {
        Some(Access::Any | Access::LocalOrTool) => {}
        Some(Access::Main) if row.roles == MAIN => {}
        Some(Access::Main) => return Err(bad("a main-session verb given to another role".into())),
        other => return Err(bad(format!("access {other:?} is never a tool"))),
    }
    if row.about.is_some() && !crate::vigie::verbs::is_vigie_leaf(row.path) {
        return Err(bad(
            "an `about` is for a Vigie leaf only: write the description in the verb's help (cli/tree.rs), which `-h` prints too".into(),
        ));
    }
    let keys: Vec<&str> = leaf.opts.iter().map(|o| o.key.as_str()).collect();
    for named in row.drop.iter().chain(row.require) {
        if !keys.contains(named) {
            return Err(bad(format!("no option `{named}`")));
        }
    }
    let files = client_inputs(row.path).files;
    let filled = CALLER_FILLED.contains(&row.path);
    let mut caller = None;
    let mut shown = Vec::new();
    for opt in &leaf.opts {
        let key = opt.key.as_str();
        if key == "project" || row.drop.contains(&key) {
            continue;
        }
        if filled && CALLER.contains(&key) {
            caller = Some(flag_of(opt));
            continue;
        }
        let file = files.contains(&key);
        if file && !opt.help.ends_with(FILE_HELP_SUFFIX) {
            return Err(bad(format!(
                "file option `{key}`'s help must end with `{FILE_HELP_SUFFIX}`: the tool takes the text itself"
            )));
        }
        let required = row.require.contains(&key)
            || file
            || match &opt.kind {
                OptKind::String { required, .. }
                | OptKind::Strings { required, .. }
                | OptKind::Int { required, .. } => *required,
                OptKind::Positional { optional, .. } => !optional,
                OptKind::Flag | OptKind::Bool => false,
            };
        shown.push(Shown {
            property: property_of(key, file),
            opt: opt.clone(),
            required,
            file,
        });
    }
    Ok(Tool {
        name: tool_name(row.path),
        path: row.path,
        roles: row.roles,
        node_only: row.node_only,
        description: row.about.map_or_else(|| leaf.help.clone(), str::to_owned),
        shown,
        caller,
    })
}

/// Every tool of the table, built against `registry`; refused (naming the row) when a row names no leaf, a verb
/// whose access class no tool may carry, or an option the leaf lacks.
pub fn catalogue(registry: &Registry) -> Result<Vec<Tool>, Error> {
    let mut tools: Vec<Tool> = TABLE
        .iter()
        .map(|row| built(registry, row))
        .collect::<Result<_, Error>>()?;
    let all = tools.clone();
    for tool in &mut tools {
        let own = Names::with(&all, flags_of(tool));
        tool.description = own.in_tool_terms(&tool.description);
        for shown in &mut tool.shown {
            shown.opt.help = own.in_tool_terms(&shown.opt.help);
        }
    }
    Ok(tools)
}

/// The catalogue of the registry `env` builds, built once per process.
pub fn tools(env: &overlord_core::Env) -> Result<&'static [Tool], Error> {
    static TOOLS: OnceLock<Vec<Tool>> = OnceLock::new();
    if let Some(tools) = TOOLS.get() {
        return Ok(tools);
    }
    let built = catalogue(&super::registry(env)?)?;
    Ok(TOOLS.get_or_init(|| built))
}

/// The tools `role`'s sessions see on the central; the to-do, scout and notify tools only while Vigie is on
/// (`vigie`). A [`node_only`](Tool::node_only) tool is not here: a session that runs on a node holds it
/// ([`for_session`]).
pub fn for_role(tools: &[Tool], role: Role, vigie: bool) -> impl Iterator<Item = &Tool> {
    for_session(tools, role, None, vigie, false)
}

/// Whether a session of `role` running custom role `custom` (`crate::roles`) holds `tool`: its role's tools, less the
/// tool groups the custom role lacks; the vault tools exactly when the custom role uses a vault provider (`vault lock`
/// stays the main session's).
pub fn holds(tool: &Tool, role: Role, custom: Option<&crate::roles::CustomRole>) -> bool {
    match custom {
        Some(c) if tool.path.starts_with("credential ") || tool.path == "vault unlock" => {
            !c.vault.is_empty()
        }
        Some(c) if !c.allows_tool(tool.path) => false,
        _ => tool.roles.contains(&role),
    }
}

/// [`for_role`] for a session that runs on a node (`on_node`): it also holds the node-only tools, which no other
/// session's list carries. `custom` is the custom role it runs ([`holds`]).
pub fn for_session<'t>(
    tools: &'t [Tool],
    role: Role,
    custom: Option<&'t crate::roles::CustomRole>,
    vigie: bool,
    on_node: bool,
) -> impl Iterator<Item = &'t Tool> {
    tools.iter().filter(move |t| {
        (on_node || !t.node_only)
            && holds(t, role, custom)
            && (vigie || !crate::vigie::verbs::is_vigie_leaf(t.path))
    })
}

/// The leaf `role` calls as a tool in place of `overlord <words…>` (`words` the verb words, options left out): the
/// longest of its tools' paths the words start with. The table alone, no registry: the guard asks on every shell call.
pub fn tool_for(role: Role, words: &[String]) -> Option<&'static str> {
    TABLE
        .iter()
        .filter(|row| row.roles.contains(&role))
        .map(|row| row.path)
        .filter(|path| {
            let parts: Vec<&str> = path.split(' ').collect();
            words.len() >= parts.len() && parts.iter().zip(words).all(|(p, w)| p == w)
        })
        .max_by_key(|path| path.split(' ').count())
}

/// What a call asks overlordd to run: the argv, and the stdin a file option's text rides on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Built {
    pub argv: Vec<String>,
    pub stdin: Option<Vec<u8>>,
}

/// A tool as `tools/list` lists it.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ListedTool {
    pub name: String,
    pub description: String,
    /// The tool's input, as a JSON Schema
    #[schema(value_type = Object)]
    pub input_schema: Value,
}

impl Tool {
    /// The tool as `tools/list` lists it.
    pub fn listed(&self) -> ListedTool {
        ListedTool {
            name: self.name.clone(),
            description: self.description.clone(),
            input_schema: self.schema(),
        }
    }

    /// A verb's refusal as this tool's caller reads it: a CLI flag (`--slot`) becomes the argument's name, and a verb
    /// path quoted in backticks (`` `merge status` ``, `` `overlord lens set …` ``) becomes its tool's name.
    pub fn in_tool_terms(&self, tools: &[Tool], text: &str) -> String {
        Names::with(tools, flags_of(self)).in_tool_terms(text)
    }

    /// Its input's JSON Schema.
    pub fn schema(&self) -> Value {
        let mut properties = Map::new();
        let mut required = Vec::new();
        for shown in &self.shown {
            let mut prop = Map::new();
            let (kind, choices) = match &shown.opt.kind {
                _ if shown.file => ("string", None),
                OptKind::String {
                    default, choices, ..
                } => {
                    if let Some(default) = default {
                        prop.insert("default".into(), Value::from(default.as_str()));
                    }
                    if let Some(max) = shown.opt.max_chars {
                        prop.insert("minLength".into(), Value::from(1));
                        prop.insert("maxLength".into(), Value::from(max));
                    }
                    ("string", choices.as_ref())
                }
                OptKind::Strings { choices, .. }
                | OptKind::Positional {
                    many: true,
                    choices,
                    ..
                } => ("array", choices.as_ref()),
                OptKind::Positional { choices, .. } => ("string", choices.as_ref()),
                OptKind::Int { default, .. } => {
                    if let Some(default) = default {
                        prop.insert("default".into(), Value::from(*default));
                    }
                    ("integer", None)
                }
                OptKind::Flag | OptKind::Bool => ("boolean", None),
            };
            prop.insert("type".into(), Value::from(kind));
            let choices = choices.map(|c| Value::from(c.clone()));
            if kind == "array" {
                let mut items = Map::new();
                items.insert("type".into(), Value::from("string"));
                if let Some(choices) = choices {
                    items.insert("enum".into(), choices);
                }
                prop.insert("items".into(), Value::Object(items));
                if shown.required {
                    prop.insert("minItems".into(), Value::from(1));
                }
            } else if let Some(choices) = choices {
                prop.insert("enum".into(), choices);
            }
            let help = shown.opt.help.as_str();
            let help = help.strip_suffix(FILE_HELP_SUFFIX).unwrap_or(help);
            if !help.is_empty() {
                prop.insert("description".into(), Value::from(help));
            }
            properties.insert(shown.property.clone(), Value::Object(prop));
            if shown.required {
                required.push(Value::from(shown.property.as_str()));
            }
        }
        // Open on purpose: omp deletes an unknown key from a closed schema before the call is sent, so the model
        // never learns of it. Left open, the key reaches `build`, whose refusal names the valid ones.
        json!({
            "type": "object",
            "properties": properties,
            "required": required,
        })
    }

    /// The argv a call with `args` runs as `agent`; a refusal in words the model can act on when `args` does not fit
    /// the schema.
    pub fn build(&self, args: &Map<String, Value>, session: &str) -> Result<Built, String> {
        if let Some(unknown) = args
            .keys()
            .find(|k| !self.shown.iter().any(|s| &s.property == *k))
        {
            let known: Vec<&str> = self.shown.iter().map(|s| s.property.as_str()).collect();
            let meant = nearest(unknown, &known)
                .map_or_default(|right| format!(" (did you mean `{right}`?)"));
            return Err(format!(
                "`{}` takes no argument `{unknown}`{meant}; its arguments: {}",
                self.name,
                known.join(", ")
            ));
        }
        let mut words: Vec<String> = self.path.split(' ').map(str::to_owned).collect();
        let mut positionals = Vec::new();
        let mut stdin = None;
        if let Some(flag) = &self.caller {
            words.push(format!("{flag}={session}"));
        }
        for shown in &self.shown {
            let name = &shown.property;
            let Some(value) = args.get(name).filter(|v| !v.is_null()) else {
                if shown.required {
                    return Err(format!("`{}` needs `{name}`", self.name));
                }
                continue;
            };
            let flag = flag_of(&shown.opt);
            let wrong = |kind: &str| format!("`{name}` is {kind}, not {value}");
            if shown.file {
                let text = value.as_str().ok_or_else(|| wrong("a string"))?;
                stdin = Some(text.as_bytes().to_vec());
                words.push(format!("{flag}=-"));
                continue;
            }
            match &shown.opt.kind {
                OptKind::Flag => {
                    if value.as_bool().ok_or_else(|| wrong("a boolean"))? {
                        words.push(flag);
                    }
                }
                OptKind::Bool => {
                    let b = value.as_bool().ok_or_else(|| wrong("a boolean"))?;
                    words.push(format!("{flag}={b}"));
                }
                OptKind::Int { .. } => {
                    let n = value.as_i64().ok_or_else(|| wrong("an integer"))?;
                    words.push(format!("{flag}={n}"));
                }
                OptKind::String { choices, .. } => {
                    let text = value.as_str().ok_or_else(|| wrong("a string"))?;
                    chosen(name, text, choices.as_deref())?;
                    words.push(format!("{flag}={text}"));
                }
                OptKind::Strings { choices, .. } => {
                    let texts = strings(value).ok_or_else(|| wrong("an array of strings"))?;
                    if texts.is_empty() && shown.opt.clearable {
                        words.push(format!("{flag}="));
                    }
                    for text in texts {
                        chosen(name, text, choices.as_deref())?;
                        words.push(format!("{flag}={text}"));
                    }
                }
                OptKind::Positional { many, choices, .. } => {
                    let texts = if *many {
                        strings(value).ok_or_else(|| wrong("an array of strings"))?
                    } else {
                        vec![value.as_str().ok_or_else(|| wrong("a string"))?]
                    };
                    for text in texts {
                        chosen(name, text, choices.as_deref())?;
                        positionals.push(text.to_owned());
                    }
                }
            }
        }
        words.extend(positionals);
        Ok(Built { argv: words, stdin })
    }
}

/// The known argument `unknown` most likely meant: a plural or singular of it, else one a typo or two away.
fn nearest<'a>(unknown: &str, known: &[&'a str]) -> Option<&'a str> {
    let lower = unknown.to_lowercase();
    let stem = lower.strip_suffix('s').unwrap_or(&lower);
    known
        .iter()
        .copied()
        .find(|k| {
            let own = k.to_lowercase();
            own == lower || own.strip_suffix('s').unwrap_or(&own) == stem
        })
        .or_else(|| {
            known
                .iter()
                .copied()
                .map(|k| (edit_distance(&lower, &k.to_lowercase()), k))
                .filter(|(d, _)| *d <= 2)
                .min_by_key(|(d, _)| *d)
                .map(|(_, k)| k)
        })
}

fn edit_distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.chars().count()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = i;
        let mut left = i + 1;
        for (cell, cb) in row.iter_mut().skip(1).zip(b.chars()) {
            let above = *cell;
            left = (above + 1)
                .min(left + 1)
                .min(diagonal + usize::from(ca != cb));
            diagonal = above;
            *cell = left;
        }
        if let Some(first) = row.first_mut() {
            *first = i + 1;
        }
    }
    row.last().copied().unwrap_or(0)
}

fn strings(value: &Value) -> Option<Vec<&str>> {
    value.as_array()?.iter().map(Value::as_str).collect()
}

fn chosen(name: &str, text: &str, choices: Option<&[String]>) -> Result<(), String> {
    match choices {
        Some(choices) if !choices.iter().any(|c| c == text) => Err(format!(
            "`{name}` is one of {}, not {text:?}",
            choices.join(", ")
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use overlord_core::Env;
    use serde_json::{Map, Value, json};

    use super::{Role, Tool, catalogue, for_role};

    fn all() -> Vec<Tool> {
        catalogue(&crate::cli::registry(&Env::empty()).unwrap()).unwrap()
    }

    fn tool(name: &str) -> Tool {
        all().into_iter().find(|t| t.name == name).unwrap()
    }

    fn args(value: &Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn no_published_schema_is_closed_so_the_client_cannot_drop_an_unknown_key() {
        for t in all() {
            assert!(
                t.schema().get("additionalProperties").is_none(),
                "`{}` publishes additionalProperties: the client deletes unknown keys from a closed schema",
                t.name
            );
        }
    }

    /// A caller never discovers a format by failing: every argument says what it is, and the limits a verb enforces
    /// are in the schema.
    #[test]
    fn every_argument_of_every_tool_says_what_it_takes() {
        for t in all() {
            let schema = t.schema();
            for (name, prop) in schema["properties"].as_object().unwrap() {
                let said = prop["description"].as_str().unwrap_or_default();
                assert!(
                    said.len() >= 12,
                    "`{}` argument `{name}` has no description of what it takes",
                    t.name
                );
            }
        }
        let publish = tool("artifact_publish").schema();
        assert_eq!(publish["required"], json!(["files"]));
        let todo = tool("todo_add").schema();
        assert_eq!(
            todo["properties"]["title"]["maxLength"],
            crate::vigie::verbs::TITLE_MAX
        );
    }

    #[test]
    fn the_table_builds_and_no_tool_names_a_workspace() {
        for tool in all() {
            let schema = tool.schema();
            assert!(
                schema["properties"].get("project").is_none(),
                "{}",
                tool.name
            );
        }
    }

    /// Every text an agent reads about a tool: its description, then each argument's.
    fn texts(t: &Tool) -> Vec<(String, String)> {
        let schema = t.schema();
        let mut out = vec![("description".to_owned(), t.description.clone())];
        for (name, prop) in schema["properties"].as_object().unwrap() {
            let said = prop["description"].as_str().unwrap_or_default();
            out.push((format!("argument `{name}`"), said.to_owned()));
        }
        out
    }

    /// The `snake_case` names a text quotes in backticks, e.g. `merge_status`: the caller must find each one in the
    /// catalogue or among the tool's own arguments, so a text never sends an agent to a name that does not exist.
    fn quoted_names(text: &str) -> Vec<&str> {
        text.split('`')
            .skip(1)
            .step_by(2)
            .filter(|q| {
                q.split('_').count() > 1
                    && q.chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                    && !q.starts_with('_')
                    && !q.ends_with('_')
            })
            .collect()
    }

    /// Words of the removed merge flow: merge tickets, grants and requests. The ticket verbs are still `subject_*`,
    /// and a squash merge's commit subject is a git term, so neither "subject" nor "ticket" alone is removed.
    const REMOVED_WORDS: [&str; 5] = [
        "grant",
        "grants",
        "merge_ticket",
        "merge_grant",
        "merge_request",
    ];
    const REMOVED_PAIRS: [(&str, &str); 2] = [("merge", "ticket"), ("merge", "request")];
    const PLACEHOLDERS: [&str; 5] = ["TODO:", "TBD", "FIXME", "XXX", "lorem"];

    /// A tool's description is what the agent decides by: written for it, current, and in the tool's own terms.
    #[test]
    fn every_tool_text_is_written_for_the_agent_and_names_nothing_removed() {
        let tools = all();
        let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        let mut wrong = Vec::new();
        for t in &tools {
            let summary = t.description.split("\n\n").next().unwrap_or_default();
            if t.description.len() < 60 {
                wrong.push(format!(
                    "{}: description shorter than 60 characters",
                    t.name
                ));
            }
            if !summary.starts_with(|c: char| c.is_ascii_uppercase()) || !summary.ends_with('.') {
                wrong.push(format!(
                    "{}: the first paragraph is one sentence or two, capitalised, ending with `.`: {summary:?}",
                    t.name
                ));
            }
            if summary.len() > 320 {
                wrong.push(format!(
                    "{}: the first paragraph (what it does, when to use it) runs {} characters, over 320",
                    t.name,
                    summary.len()
                ));
            }
            let properties: Vec<String> = t.shown.iter().map(|s| s.property.clone()).collect();
            for property in &properties {
                if !property
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                {
                    wrong.push(format!(
                        "{}: argument `{property}` is not snake_case",
                        t.name
                    ));
                }
            }
            for (what, text) in texts(t) {
                let words: Vec<String> = text
                    .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .filter(|w| !w.is_empty())
                    .map(str::to_lowercase)
                    .collect();
                for removed in REMOVED_WORDS {
                    if words.iter().any(|w| w == removed) {
                        wrong.push(format!(
                            "{}: {what} names `{removed}`, which is gone",
                            t.name
                        ));
                    }
                }
                for (a, b) in REMOVED_PAIRS {
                    if words.windows(2).any(|w| w[0] == a && w[1] == b) {
                        wrong.push(format!("{}: {what} names `{a} {b}`, which is gone", t.name));
                    }
                }
                for placeholder in PLACEHOLDERS {
                    if text.contains(placeholder) {
                        wrong.push(format!(
                            "{}: {what} holds the placeholder `{placeholder}`",
                            t.name
                        ));
                    }
                }
                if text
                    .match_indices("--")
                    .any(|(at, _)| text[at + 2..].starts_with(|c: char| c.is_ascii_lowercase()))
                {
                    wrong.push(format!(
                        "{}: {what} names a CLI flag (`--x`): name the tool's argument instead: {text:?}",
                        t.name
                    ));
                }
                // A verb path (`merge status`) is no tool: only its tool's name (`merge_status`) is.
                for other in tools.iter().filter(|o| o.path != o.name) {
                    for path in [format!("overlord {}", other.path), other.path.to_owned()] {
                        if text.contains(&format!("`{path}")) {
                            wrong.push(format!(
                                "{}: {what} quotes the shell command `{path}`: name the tool `{}`",
                                t.name, other.name
                            ));
                        }
                    }
                }
                // A quoted command of another program is the agent's to run: its flags must survive as written.
                for (at, _) in text.match_indices('`') {
                    let span = &text[at + 1..];
                    let Some(end) = span.find('`') else { break };
                    let span = &span[..end];
                    let foreign = span.split(' ').next().is_some_and(|word| {
                        !word.is_empty()
                            && !names.contains(&word)
                            && !properties.iter().any(|p| p == word)
                            && word != "overlord"
                    });
                    if foreign && span.contains(" --") {
                        wrong.push(format!(
                            "{}: {what} quotes `{span}`, another program's command: name it with no flags, or use a tool",
                            t.name
                        ));
                    }
                }
                for quoted in quoted_names(&text) {
                    if !names.contains(&quoted) && !properties.iter().any(|p| p == quoted) {
                        wrong.push(format!(
                            "{}: {what} quotes `{quoted}`, neither a tool nor one of its arguments",
                            t.name
                        ));
                    }
                }
            }
        }
        for role in Role::ALL {
            let mine: Vec<&str> = for_role(&tools, role, true)
                .map(|t| t.name.as_str())
                .collect();
            for quoted in quoted_names(role.instructions()) {
                if !mine.contains(&quoted) {
                    wrong.push(format!(
                        "the {} instructions name `{quoted}`, not one of its tools",
                        role.name()
                    ));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_role_sees_only_its_own_tools() {
        let tools = all();
        let names = |role| -> Vec<String> {
            for_role(&tools, role, true)
                .map(|t| t.name.clone())
                .collect()
        };
        assert!(names(Role::Main).contains(&"dispatch".to_owned()));
        assert!(!names(Role::Builder).contains(&"dispatch".to_owned()));
        assert!(names(Role::Builder).contains(&"artifact_publish".to_owned()));
        assert!(names(Role::Builder).contains(&"merge_order".to_owned()));
        assert!(!names(Role::Builder).contains(&"todo_set_level".to_owned()));
        assert!(names(Role::Orchestrator).contains(&"merge_call".to_owned()));
        assert!(!names(Role::Builder).contains(&"merge_call".to_owned()));
        assert!(!names(Role::Main).contains(&"merge_call".to_owned()));
        assert!(names(Role::Main).contains(&"merge_revoke".to_owned()));
        assert!(names(Role::Main).contains(&"merge_waive".to_owned()));
        assert!(names(Role::Orchestrator).contains(&"merge_waive".to_owned()));
        assert!(!names(Role::Builder).contains(&"merge_waive".to_owned()));
        assert!(!names(Role::Orchestrator).contains(&"merge_order".to_owned()));
        for verb in ["merge_review_start", "merge_review"] {
            assert!(names(Role::Main).contains(&verb.to_owned()));
            assert!(names(Role::Builder).contains(&verb.to_owned()));
            assert!(!names(Role::Orchestrator).contains(&verb.to_owned()));
        }
        for schedule in [
            "schedule_list",
            "schedule_add",
            "schedule_edit",
            "schedule_pause",
            "schedule_resume",
            "schedule_remove",
            "schedule_run_now",
            "cron_explain",
        ] {
            assert!(
                names(Role::Main).contains(&schedule.to_owned()),
                "{schedule}"
            );
            assert!(
                !names(Role::Builder).contains(&schedule.to_owned()),
                "{schedule}"
            );
        }
    }

    /// The documentalist's ticket has no pull request: it keeps the ticket's record, waits and close and the memory, and
    /// holds no merge verb or other delivery tool, nor any of the main session's or the orchestrator's.
    #[test]
    fn a_documentalist_holds_its_ticket_verbs_and_no_delivery_verb() {
        let tools = all();
        let documentalist: Vec<String> = for_role(&tools, Role::Documentalist, true)
            .map(|t| t.name.clone())
            .collect();
        for kept in [
            "subject_note",
            "subject_close",
            "subject_depend",
            "subject_block",
            "subject_set_title",
            "subject_show",
            "memory_recall",
            "memory_retain",
            "voice",
        ] {
            assert!(documentalist.contains(&kept.to_owned()), "{kept}");
        }
        for delivery in [
            "merge_order",
            "merge_attach",
            "merge_update",
            "merge_review_start",
            "merge_review",
            "merge_cancel",
            "merge_admin_request",
            "merge_admin_revoke",
            "merge_status",
            "merge_plan",
            "merge_call",
            "merge_train_declare",
            "dispatch",
        ] {
            assert!(
                !documentalist.contains(&delivery.to_owned()),
                "{delivery}: a documentalist never delivers"
            );
        }
        assert_eq!(
            Role::of(Some((crate::profile::Profile::Documentalist, false))),
            Role::Documentalist
        );
    }

    /// Parking is the main session's: a ticket session's tools carry no park, neither as a tool nor as a case or an
    /// option of `subject_block`; the main session holds `subject_park`.
    #[test]
    fn only_the_main_session_holds_a_park() {
        let tools = all();
        for role in [Role::Builder, Role::Documentalist] {
            let held: Vec<&Tool> = for_role(&tools, role, true).collect();
            assert!(
                held.iter().all(|t| t.name != "subject_park"),
                "{role:?} holds subject_park"
            );
            let block = held.iter().find(|t| t.name == "subject_block").unwrap();
            let listed = serde_json::to_string(&block.listed()).unwrap();
            for park in ["parked", "\"owner\"", "\"watch\"", "\"condition\""] {
                assert!(
                    !listed.contains(park),
                    "{role:?}'s subject_block offers {park}: {listed}"
                );
            }
            assert!(listed.contains("timeout"), "{listed}");
        }
        let park = for_role(&tools, Role::Main, true)
            .find(|t| t.name == "subject_park")
            .unwrap();
        let built = park
            .build(
                &args(&json!({"slug": "s", "owner": "user", "condition": "Loup signs the DPA"})),
                "Lead",
            )
            .unwrap();
        assert_eq!(
            built.argv,
            [
                "subject",
                "park",
                "--session=Lead",
                "--slug=s",
                "--owner=user",
                "--condition=Loup signs the DPA"
            ]
        );
    }

    /// Every tool lands in the model's context on each turn: the main session's whole list stays small.
    #[test]
    fn the_main_session_s_tool_list_fits_in_context() {
        let tools = all();
        let listed: Vec<super::ListedTool> = for_role(&tools, Role::Main, true)
            .map(Tool::listed)
            .collect();
        let size = serde_json::to_string(&listed).unwrap().len();
        // 82 KB: the lens tools (about 2.5 KB) on top of the 72 KB the list held before them, then `subject_park`
        // (about 1.2 KB), which parking moved out of `subject_block`, then the project tools and dispatch options (about
        // 1.3 KB). 85 KB: `question` (about 3 KB), which replaced the `ask` extension tool listed outside this table.
        // 87.5 KB: `capture_secret` and `create_credential` (about 2.3 KB), the vault's writes.
        // 90.5 KB: `lens_set`'s controls and the lens guide (about 3 KB), which reach every session that sets a lens.
        // 97 KB: the prompt trim (about 5.6 KB), which moved rules out of every role's prompt into the tool, notice
        // and refusal that carries each one: the lead's prompt alone lost about 200 lines.
        assert!(size < 97_000, "the main session's tools are {size} bytes");
    }

    #[test]
    fn a_call_builds_the_verb_s_argv_with_the_caller_as_its_session_and_the_body_on_stdin() {
        let built = tool("dispatch")
            .build(
                &args(&json!({"to": "Ann", "slug": "s", "title": "T", "body": "hi"})),
                "Lead",
            )
            .unwrap();
        assert_eq!(
            built.argv,
            [
                "dispatch",
                "--to=Ann",
                "--slug=s",
                "--title=T",
                "--body-file=-"
            ]
        );
        assert_eq!(built.stdin.as_deref(), Some(&b"hi"[..]));
        let depend = tool("subject_depend")
            .build(
                &args(&json!({"slug": "s", "on": "t", "reason": "needs its api"})),
                "Ann",
            )
            .unwrap();
        assert_eq!(
            depend.argv,
            [
                "subject",
                "depend",
                "--session=Ann",
                "--slug=s",
                "--on=t",
                "--reason=needs its api"
            ]
        );
        let block = tool("subject_block")
            .build(
                &args(&json!({"slug": "s", "case": "pr-checks-done", "target": "https://github.com/o/r/pull/1"})),
                "Ann",
            )
            .unwrap();
        assert_eq!(
            block.argv,
            [
                "subject",
                "block",
                "--session=Ann",
                "--slug=s",
                "--case=pr-checks-done",
                "--target=https://github.com/o/r/pull/1"
            ]
        );
        let joined = tool("wait_joined")
            .build(&args(&json!({"names": ["Ann"], "timeout": 5})), "Lead")
            .unwrap();
        assert_eq!(joined.argv, ["wait-joined", "--timeout=5", "Ann"]);
    }

    #[test]
    fn an_empty_list_for_a_clearable_option_is_the_empty_entry_and_for_any_other_it_sends_nothing()
    {
        let update = tool("merge_update");
        let cleared = update
            .build(
                &args(&json!({"slot": 3, "depends": [], "areas": []})),
                "Ann",
            )
            .unwrap();
        assert!(
            cleared.argv.contains(&"--depends=".to_owned()),
            "{:?}",
            cleared.argv
        );
        assert!(
            cleared.argv.contains(&"--areas=".to_owned()),
            "{:?}",
            cleared.argv
        );
        let set = update
            .build(&args(&json!({"slot": 3, "depends": ["2"]})), "Ann")
            .unwrap();
        assert!(
            set.argv.contains(&"--depends=2".to_owned())
                && !set.argv.contains(&"--depends=".to_owned()),
            "{:?}",
            set.argv
        );
    }

    #[test]
    fn a_call_that_does_not_fit_the_schema_is_refused_in_words() {
        let publish = tool("artifact_publish");
        assert!(
            publish
                .build(&args(&json!({"files": ["/a.md"], "project": "/x"})), "L")
                .unwrap_err()
                .contains("no argument `project`")
        );
        let singular = publish
            .build(&args(&json!({"file": "/a.md"})), "L")
            .unwrap_err();
        assert!(singular.contains("did you mean `files`?"), "{singular}");
        assert!(
            publish
                .build(&args(&json!({})), "L")
                .unwrap_err()
                .contains("needs `files`")
        );
        let untitled = publish
            .build(&args(&json!({"title": "a title"})), "L")
            .unwrap_err();
        assert!(untitled.contains("needs `files`"), "{untitled}");
        assert!(
            tool("artifact_list")
                .build(&args(&json!({"kind": "huge"})), "L")
                .unwrap_err()
                .contains("one of")
        );
        assert!(
            publish
                .build(&args(&json!({"files": ["/a.md"], "title": 3})), "L")
                .unwrap_err()
                .contains("a string")
        );
        assert!(
            tool("merge_order")
                .build(&args(&json!({"slug": "s"})), "A")
                .unwrap_err()
                .contains("needs `repo`")
        );
    }

    /// `overlord <verb> -h` and the tool's description are one text: the verb's help, Vigie's leaves aside.
    #[test]
    fn a_tool_s_description_is_its_verb_s_help_unless_the_verb_is_vigie_s() {
        let registry = crate::cli::registry(&Env::empty()).unwrap();
        for t in all() {
            if crate::vigie::verbs::is_vigie_leaf(t.path) {
                continue;
            }
            assert_eq!(
                t.description,
                registry.leaf(t.path).unwrap().help,
                "{}",
                t.name
            );
        }
        let written_here = super::Entry {
            path: "lens set",
            name: None,
            roles: super::MAIN,
            node_only: false,
            about: Some("Show a thing, worded here instead of in the verb's help."),
            drop: &[],
            require: &[],
        };
        let refused = super::built(&registry, &written_here).unwrap_err();
        assert!(
            refused.message().contains("Vigie leaf only"),
            "{}",
            refused.message()
        );
    }

    #[test]
    fn every_argument_is_named_in_snake_case_and_reaches_its_flag() {
        let recall = tool("memory_recall").schema();
        assert!(recall["properties"].get("max_tokens").is_some(), "{recall}");
        assert!(
            tool("main_restart").schema()["properties"]
                .get("mcp_only")
                .is_some()
        );
        let built = tool("merge_update")
            .build(&args(&json!({"slot": 4, "eta_minutes": 30})), "A")
            .unwrap();
        assert_eq!(
            built.argv,
            ["merge", "update", "--slot=4", "--eta-minutes=30"]
        );
        let old = tool("merge_update")
            .build(&args(&json!({"slot": 4, "eta-minutes": 30})), "A")
            .unwrap_err();
        assert!(old.contains("did you mean `eta_minutes`?"), "{old}");
    }

    #[test]
    fn a_refusal_reaches_the_tool_in_its_own_terms() {
        let tools = all();
        let said = tool("merge_update").in_tool_terms(
            &tools,
            "name the slot: --slot <n> (its #n on `merge status`), or --eta-minutes; rename it with `overlord lens set --id <id> --title`",
        );
        assert_eq!(
            said,
            "name the slot: `slot` <n> (its #n on `merge_status`), or `eta_minutes`; rename it with `lens_set id <id> title`"
        );
        let body = tool("dispatch").in_tool_terms(&tools, "--body-file is empty");
        assert_eq!(body, "`body` is empty");
    }

    /// A refusal that tells the agent to run `gh` or `git` is quoted as written: those flags are not the tool's.
    #[test]
    fn a_refusal_quoting_another_program_s_command_keeps_it_verbatim() {
        let tools = all();
        let text = "retitle it (`gh pr edit 12 --repo o/r --title '<type>(<scope>): <description>'`), or fix the body (`gh pr edit 12 --repo o/r --body-file <file>`); run `git -C <repo> remote set-head origin --auto`, then --pr again";
        for name in ["merge_attach", "merge_order", "dispatch"] {
            let said = tool(name).in_tool_terms(&tools, text);
            assert!(
                said.contains(
                    "`gh pr edit 12 --repo o/r --title '<type>(<scope>): <description>'`"
                ),
                "{name}: {said}"
            );
            assert!(
                said.contains("`gh pr edit 12 --repo o/r --body-file <file>`"),
                "{name}: {said}"
            );
            assert!(
                said.contains("`git -C <repo> remote set-head origin --auto`"),
                "{name}: {said}"
            );
        }
        let said = tool("merge_attach").in_tool_terms(&tools, text);
        assert!(said.ends_with("then `pr` again"), "{said}");
        let unknown = tool("merge_attach").in_tool_terms(&tools, "--no-such-flag is refused");
        assert_eq!(unknown, "--no-such-flag is refused");
    }
}
