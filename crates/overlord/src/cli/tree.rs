//! The baseline verb tree: every verb of the TS CLI at `798de05a`, in TS order, with its options and help text, as
//! `overlord <path> -h` prints them. Generated once from the TS objects, then maintained by hand: a layer that changes
//! a verb's options edits it here. Every handler starts as a stub (`Handler::Stub`); each verb's
//! module sets its handler in `super::registry`, which refuses to build while any leaf is still a stub.
//!
//! Leaf kinds follow the TS CLI's: `bare_verb` opens no db (`bareVerb`, and the raw leaves that print their own
//! output: `doctor`, `secret get|env|…`), `db_verb` opens it (`verb`), `keyed_verb` also resolves the
//! workspace and prepends `--project` (`keyedVerb`).

use overlord_core::Env;
use overlord_core::cli::argv::Opt;
use overlord_core::cli::{Command, Group};
use overlord_core::compare::compare_strings;

use super::artifact;
use super::{Verb, bare_verb, db_verb, group, group_of, keyed_verb, quiet_group};
use crate::jobs::actions::JOB_ACTIONS;

// Parameter docs shared by every verb that takes the same thing, so one concept reads the same in every tool.
const TICKET_SLUG: &str = "the ticket's slug, the [<slug>] opening its prompt, as `subject_list` shows it; e.g. main-session-tools";
const SESSION_NAME: &str = "a session's name as `session_list` shows it, e.g. WobblyNoether-3f9a";
const TICKET_TITLE_HELP: &str = include_str!("../../templates/ticket-title.md");
const PROJECT_KEY_HELP: &str = "the ticket's project key (`project_list`), e.g. tasks-graph; an unknown key needs project_title";
const PROJECT_TITLE_HELP: &str =
    "a new project's title, creating it with its key, e.g. Tasks graph";
const SLOT: &str = "the merge slot's number, as `merge_order` printed it (`#452` is 452)";
const PR_NUMBER: &str = "the pull request's number, e.g. 971";
const RULE_ID: &str = "the rule's id as `rule_list` shows it, e.g. ticket";

/// `job enqueue --type`'s choices: the declared actions, sorted (TS read the registry's keys; layer 11 Decision 3).
fn job_types() -> Vec<&'static str> {
    let mut types = JOB_ACTIONS.to_vec();
    types.sort_by(|a, b| compare_strings(a, b));
    types
}

/// `backup`'s group help names the target, read when the tree is built: `backup.target`
/// (`overlordd.json`, else `$OVERLORD_BACKUP_TARGET`; `config::daemon::configured_backup_target`). With none, or an
/// unreadable settings file, it says so (the tree must build).
fn backup_help(env: &Env) -> String {
    match crate::config::daemon::configured_backup_target(env) {
        Ok(Some(target)) => {
            format!("backup: overlord's state and agent dir, encrypted, to {target}")
        }
        _ => "backup: overlord's state and agent dir, encrypted, to backup.target (not set)"
            .to_owned(),
    }
}

/// `config set|unset`'s help names the main-session-only prefixes as TS builds it from `MAIN_ONLY`: `merge.*, upgrade.*, …`.
fn main_only_list() -> String {
    overlord_core::main_only::MAIN_ONLY
        .iter()
        .map(|(prefix, _)| format!("{prefix}*"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The setting prefixes a `config set` of waits on the user's click in the panel, for its description.
fn user_decides_list() -> String {
    crate::config::USER_DECIDES_PREFIXES
        .iter()
        .map(|prefix| format!("`{prefix}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `scout`'s group: Vigie owns the scouts, and these verbs run on it.
fn scout() -> Command<Verb> {
    let commands = vec![
        (
            "enable",
            keyed_verb(
                "switch one source on: vigied scans it on that source's schedule",
                vec![
                    Opt::string("source")
                        .required()
                        .choices(["slack", "gmail-work", "gmail-perso", "whatsapp", "imessage"])
                        .help("the scout source"),
                ],
            ),
        ),
        (
            "disable",
            keyed_verb(
                "switch one source off: its schedule goes, what it already read stays",
                vec![
                    Opt::string("source")
                        .required()
                        .choices(["slack", "gmail-work", "gmail-perso", "whatsapp", "imessage"])
                        .help("the scout source"),
                ],
            ),
        ),
        (
            "sources",
            keyed_verb(
                "the sources Settings → Scout lists: Slack and both Gmails until one is added or removed, and every running one",
                vec![],
            ),
        ),
        (
            "add",
            keyed_verb(
                "main session or the user: list a source on Settings → Scout; its scout stays off until enabled",
                vec![Opt::string("source").required().choices([
                    "slack",
                    "gmail-work",
                    "gmail-perso",
                    "whatsapp",
                    "imessage",
                ])],
            ),
        ),
        (
            "remove",
            keyed_verb(
                "main session or the user: take a source off Settings → Scout, turning it off first when it is on",
                vec![Opt::string("source").required().choices([
                    "slack",
                    "gmail-work",
                    "gmail-perso",
                    "whatsapp",
                    "imessage",
                ])],
            ),
        ),
        (
            "show",
            keyed_verb(
                "one source's scans, its schedule's last firing and its cursors",
                vec![
                    Opt::string("source")
                        .required()
                        .choices(["slack", "gmail-work", "gmail-perso", "whatsapp", "imessage"])
                        .help("the scout source"),
                ],
            ),
        ),
        // `scan-now|scan-start|scan-end|cursor|unseen|ack|fetch` cut: overlordd's `scout.scan` job runs the whole
        // scan, and `cron run --name scout-scan:<source>` fires one now.
        (
            "prefilter-report",
            keyed_verb(
                "the Slack pre-filter's shadow log, summed: what it would drop, and the findings it would have lost; and per source, the todos the user marked noise",
                vec![Opt::string("since").help("ISO instant to count from; default the whole log")],
            ),
        ),
    ];
    group(
        "scout: Vigie's scouts, one per source switched on; its findings are todos",
        commands,
    )
}

/// The whole TS tree, every handler a stub.
pub(super) fn baseline(env: &Env) -> Group<Verb> {
    group_of("overlord: the swarm's db, sessions, schedules and job queue", vec![
        ("version", bare_verb("the installed version and commit (the running tree's version.json) and the newest release of Les-Sherpas/overlord, with its notes", vec![
            Opt::flag("no-fetch").help("report the last release check instead of asking GitHub"),
        ])),
        ("upgrade", bare_verb("hand a release of Les-Sherpas/overlord to the upgrade job: overlord-upgrade.service on an apt server, which installs it with apt; overlord-stack-follow.service on a server's compose stack, which pulls its images", vec![
            Opt::string("ref").default_str("latest").help("latest, or a release version (X.Y.Z or vX.Y.Z)"),
            Opt::flag("check").help("resolve and report only; hands nothing off"),
        ])),
        ("workspaces", db_verb("db: list workspaces, key and name (admin; no rows)", vec![])),
        ("init", keyed_verb("db: record a workspace and its main session (idempotent)", vec![
            Opt::string("main").required(),
            Opt::string("pane").help("main session home (its name on the session host)"),
            Opt::string("name").help("human name, unique across workspaces"),
        ])),
        ("rename", keyed_verb("db: set the workspace's human name", vec![
            Opt::string("name").required(),
        ])),
        ("session", group("db: sessions", vec![
            ("add", keyed_verb("record or update a session (clears retired): a worker, a standing profile, or with no --profile a bare session on the common prompt alone", vec![
                Opt::string("name").required(),
                Opt::string("pane"),
                Opt::string("home"),
                Opt::string("tab").help("older rows: the session's tab in the main session's home"),
                Opt::string("brief"),
                Opt::string("profile").choices(["worker", "documentalist"]).help("the profile prompt it reads after the common prompt; none: a bare session"),
            ])),
            ("list", keyed_verb("List the workspace's worker sessions, each with whether it is idle and whether it is a scale-in candidate.\n\nThe main session and the standing orchestrator session are not listed (`status` has them).", vec![
                Opt::flag("all").help("include retired sessions"),
                Opt::flag("idle").help("idle sessions only"),
                Opt::flag("scaleIn").help("scale-in candidates only"),
            ])),
            ("retire", keyed_verb("Mark a session retired in the db only, leaving its home and brief in place.\n\nTo scale a session in (close its home, delete its brief, retire it) use `retire` instead. Refused for the main session and for a session that holds a ticket.", vec![
                Opt::string("name").required().help(SESSION_NAME),
            ])),
            ("set-model", keyed_verb("Switch a live session's agent to another model in place, keeping its session file and conversation; the model is recorded for it.\n\nThe running agent switches without stopping: same process, its turn goes on. A session whose agent no longer runs is brought back on the new model. Main session or the user only. Refused for a retired session, a model the catalog lacks.", vec![
                Opt::string("name").required().help(SESSION_NAME),
                Opt::string("model").required().help("the model as the catalog names it, e.g. openrouter/google/gemini-4-argon"),
            ])),
            ("restart", keyed_verb("Relaunch a session whose agent died, on its recorded session file and model.\n\nThis is how a session restarts: never kill a process by name or pattern. Your own agent restarts with `main_restart`. Main session or the user only. Refused while the session's agent still runs (switch its model with `session_set_model` instead) unless `force`; for a retired session, and for one with no session file recorded. With `force` a running agent is stopped and started again on its session.", vec![
                Opt::string("name").required().help(SESSION_NAME),
                Opt::string("model").help("a model to relaunch it on, validated and recorded; default the model it ran on, recording nothing"),
                Opt::flag("force").help("stop a running agent and relaunch it"),
            ])),
        ])),
        ("blocker", group("db: the Blockers cards and task links", vec![
            ("clear", keyed_verb("End any open Blockers entry by its id (`B57`): a card of any kind or a task link, like a wait on a closed pull request.\n\nMain session or the user only. Records who and `cleared: <reason>`; the live session holding its ticket is told why, to declare again if it still waits. Returns {id, cleared, slug, told}.", vec![
                Opt::string("id").required().help("the entry's id, like B57"),
                Opt::string("reason").required().help("why it is stale, told to its session"),
            ])),
        ])),
        ("subject", group("db: subjects", vec![
            ("add", keyed_verb("new ticket, open, with --session given to that session, else waiting for the main session to assign it", vec![
                Opt::string("slug").required(),
                Opt::string("title").default_str(""),
                Opt::string("session"),
            ])),
            ("depend", keyed_verb("Record that your ticket waits on another ticket, then end your turn: overlord wakes you when that ticket closes. Use it when your slot is queued or ordered behind that ticket's, or its pull request is needed first; never `pr-merged` for that. Run by the ticket's holder, or the main session for any ticket.

Refused: itself, a closed ticket, an open duplicate, a cycle. `clear` drops a link: main session only. Returns {dep} or {resolved}.", vec![
                Opt::string("session").help("whose declaration: default your own; another only as the main session or the user"),
                Opt::string("slug").required().help(TICKET_SLUG),
                Opt::string("on").required().help("the ticket yours waits on"),
                Opt::string("reason").help("one sentence saying why the wait holds; required unless `clear`"),
                Opt::flag("clear").help("drop the link from `slug` to `on` instead of declaring it"),
            ])),
            ("block", keyed_verb("Record what your ticket waits for as a Blockers card Overlord checks by itself, then end your turn; free-text-only conditions are refused.

`case`: a built-in event (argument in `target`) or `probe` (a named condition run on a schedule). Wait on the real condition: a fact a command or an API can read is your own probe. Only when nothing can watch it, `timeout` (`target` 10m to 60m) ends the card and wakes you to look again. Never hold a ticket open for an Overlord upgrade only the user can do (`overlord-live`): close on merge and hand the post-upgrade check to the main session.

Catalog `name` (params as `arg` param=value): pr-merged (pr), slot-ready (slot), ci-green-on-head (pr), release-tag-exists (repo, tag), credential-exists (scope, name), node-version-at-least (node, version), ticket-closed (ticket). Never watch another session's turn. A reply wakes you, but your message is not a stop record. If the main session takes over the next step, give it your ticket slug so it can confirm a linked `question` or an approved watched condition on that ticket before you end your turn. Wait only on the thing you need (its ticket closed, its pull request merged, a credential that exists). Your own: `script` (Python or Bun, read-only, public API; exit 0 done, 1 not yet, 3 missing, 4 never), `title`, `description`, `params`; the main session reads it first. A condition already true or naming nothing is refused.

Cases: `pr-checks-done` checks on your pull request (`target` its URL); `trunk-checks-done` checks on the commit after your merge (`target` the merged pull request's URL); `run-done` a GitHub Actions run (URL); `pr-merged`, no `target`: your slot is ready, called or landing with nothing queued ahead and nobody holding it (a ready slot nobody called is waiting for the call); `outside-pr-merged` a pull request no ticket owns (URL); `node-online` (node name); `overlord-live` (sha); `datetime-reached` one moment (ISO 8601 with offset); `window-opened` a range, one-time (`<start>/<end>`) or repeating (`Mon-Thu 09:00-17:00 Europe/Paris`); `local-jobs-done`, no `target`: your own sub-agents or background jobs. A user's hold is a `question`; route a refusal to the main session, not to a watch on the refusal.", vec![
                Opt::string("session").help("whose declaration: default your own; another only as the main session or the user"),
                Opt::string("slug").required().help(TICKET_SLUG),
                Opt::string("case").help("a built-in case name or `probe`; required unless `clear`"),
                Opt::string("target").help("the case's argument: a pull request or run URL, a session or node name, a commit sha, a time (2026-12-22T09:00+01:00), a window (Mon-Thu 09:00-17:00 Europe/Paris) or a timeout's delay (10m to 60m)"),
                Opt::string("name").help("probe: a catalog name, or your own in kebab-case ending in a past tense"),
                Opt::strings("arg").help("one param=value per param, like pr=https://github.com/o/r/pull/7"),
                Opt::string("title").help("your own condition: a few words"),
                Opt::string("description").help("your own condition: one line saying what it checks"),
                Opt::strings("params").help("your own condition: its param names"),
                Opt::string("script").help("your own condition: #! python3 or bun"),
                Opt::string("first").help("probe: first run, ISO 8601 with offset; default now"),
                Opt::string("every").help("probe: run interval, 5m to 24h, like 15m; default 5m"),
                Opt::string("clear").help("end the card with this id, like B12"),
            ])),
            ("park", keyed_verb("Park a ticket: a hold only its owner ends (the user, or a session), shown as a parked card. Main session or the user only: a ticket session never parks, it waits on a condition or a timeout instead.

`watch` names the condition showing the owner acted (catalog `name` or your own, params as `arg`); only `owner` user may omit it, and the card then shows a Done button. A condition already true or naming nothing is refused. Returns {id, new}.", vec![
                Opt::string("session").help("whose declaration: default your own; another only as the main session or the user"),
                Opt::string("slug").required().help(TICKET_SLUG),
                Opt::string("owner").required().help("the session, or `user`, that ends the wait"),
                Opt::string("condition").required().help("the step the owner takes"),
                Opt::string("watch").help("the condition (with `arg`) showing the owner acted"),
                Opt::strings("arg").help("one param=value per param of `watch`, like session=Lead"),
                Opt::string("title").help("your own condition: a few words"),
                Opt::string("description").help("your own condition: one line saying what it checks"),
                Opt::strings("params").help("your own condition: its param names"),
                Opt::string("script").help("your own condition: #! python3 or bun"),
                Opt::string("first").help("first run of `watch`, ISO 8601 with offset; default now"),
                Opt::string("every").help("run interval of `watch`, 5m to 24h, like 15m; default 5m"),
            ])),
            ("note", keyed_verb("Add a milestone note to your ticket's record: a decision made, a pull request opened, a blocker hit, a fix verified, what you checked and what you did not.\n\nThe note is shown with the ticket (`subject_show`) and on the panel's timeline; it is sent to nobody and never parsed. A decision only the user can make is a `question`, never a message. A later ticket inherits only these notes and the session file: by the end they say what you did, what you checked and did not, and every to-do left open with why. One or two lines each; pull requests as `#N`. Refused unless the caller holds the ticket. Returns the note.", vec![
                Opt::string("slug").required().help(TICKET_SLUG),
                Opt::string("text").required().help("the note, plain text or Markdown: one or two lines naming the milestone, extra context after a blank line; pull requests as #<n>, commands and hashes in backticks"),
            ])),
            // Layer 10, the light ticket model: the only lifecycle verb.
            ("close", keyed_verb("Close a ticket for good once every done-criterion is met: its pull requests merged and every step after them (a release, a live check) done, or it needs none. A merge alone is not done, and overlord does not close a ticket for you. A closed ticket never reopens, and the session holding it ends with it.\n\nCall it as your session's last act; follow-up work is a new ticket the main session dispatches. A ticket stays open while any of its pull requests is open (a draft too) or a slot is ordered for one. New scope after close is proposed as a `question` (`template` go: slug, goal, files, what done means, the merged pull request); never push to the merged branch. Run by the ticket's session, the main session or the user; refused for anyone else, and for a ticket already closed. Returns the closed slug.", vec![
                Opt::string("slug").required().help(TICKET_SLUG),
                Opt::string("note").help("what was done and checked, and what was not, kept on the ticket"),
            ])),
            ("assign", keyed_verb("give a subject to a session: state assigned; an unresolved --after refuses unless forced", vec![
                Opt::string("slug").required(),
                Opt::string("session").required(),
                Opt::flag("force").help("the main session's override: assign it although its --after is not done"),
            ])),
            ("reassign", keyed_verb("Give a ticket and its worktree to another session: the holder's agent is stopped, then the new session starts on the ticket's prompt.\n\nUse it when the holding session is stuck or gone. Main session or the user only. Refused when `to` already holds the ticket or is retired. Returns the handoff.", vec![
                Opt::string("slug").required().help(TICKET_SLUG),
                Opt::string("to").required().help(SESSION_NAME),
                Opt::string("reason").help("why, quoted in the new session's prompt"),
            ])),
            ("set-title", keyed_verb("Rename a ticket: the short title the panel and the notices show for it.\n\nRun by the ticket's session, the main session or the user; refused for anyone else. Returns the ticket.", vec![
                Opt::string("slug").required().help(TICKET_SLUG),
                Opt::string("title").required().max_chars(crate::store::tickets::TITLE_MAX).help(TICKET_TITLE_HELP),
            ])),
            ("set-project", keyed_verb("Put a ticket in a project (a grouping across repositories), or take it out with key `none`. Main session or user. Returns the ticket.", vec![
                Opt::string("slug").required().help(TICKET_SLUG),
                Opt::string("projectKey").required().help(PROJECT_KEY_HELP),
                Opt::string("projectTitle").help(PROJECT_TITLE_HELP),
            ])),
            ("set-level", keyed_verb("the ticket's criticity level: CRITICAL, HIGH, MEDIUM, LOW or NONE", vec![
                Opt::string("slug").required(),
                Opt::string("level").required().choices(["CRITICAL", "HIGH", "MEDIUM", "LOW", "NONE"]).help("the emergency level: CRITICAL, HIGH, MEDIUM, LOW or NONE"),
            ])),
            ("deallocate", keyed_verb("hand a ticket back: its session cleared, still open", vec![
                Opt::string("slug").required(),
            ])),
            ("rm", keyed_verb("delete a ticket; refused while its session holds it open", vec![
                Opt::string("slug").required(),
            ])),
            ("list", keyed_verb("List the workspace's tickets: open ones first, oldest first, then closed ones.\n\nEach row has the slug, title, holding session, level, repository, branch, pull request and open/close times. `subject_show` gives one ticket's notes.", vec![])),
            ("show", keyed_verb("Read one ticket: its record (title, body, session, repository, branch, pull request, times), its notes, and its watcher summary when there is one.\n\nUse it before acting on a ticket you did not open, or to read what another session noted.", vec![
                Opt::string("slug").required().help(TICKET_SLUG),
            ])),
            ("aside", keyed_verb("the panel's ticket menu: steer goes into the session's turn, rename asks it by notice to retitle its ticket; close, pause, delete send the main session a notice opening with one fixed line to act on", vec![
                Opt::string("slug").required(),
                Opt::string("action").required().choices(crate::swarm::aside::ASIDE_ACTIONS),
                Opt::string("text").help("steer only: what to tell the session"),
            ])),
        ])),
        ("question", group("questions: the one way a session asks the user anything, a templated card in the user's Questions panel", vec![
            ("ask", keyed_verb("Ask the user something only they can decide, give or do: the ONE way to ask, on any turn. Pick a template and give its fields, never HTML; the card shows in the user's Questions panel (never as a lens in the chat), and returns at once.\n\nTemplates: `go` an irreversible or external action (`sets_going` what a yes sets going, `reversal` how it is undone or that it cannot be; buttons Go / Not now); `choice` one of 2 to 5 `options` with your `recommended` one preselected; `multi` 2 to 8 independent decisions in one card (`decisions`); `value` a text, number or date only they have (`label`, `input`, `default`); `draft` a text to send as them (`to`, `text` they may edit, `attachments`; Send / Hold); `done` a step only they can do (`command`; a Done button): how they sign in or hand over a credential too, `command` opening the flow on their side, never a short-lived code or link; watch for it in the background (a `bash` job, `search_credential`, `node_list`) and if the watch lapses restart it, never ask again. Every template takes `context` (the facts, one line each) and `recommendation` (what you advise and why).\n\n`id` names the decision (`release-13-2`): asking the same id again revises the open card in place, never a second card; `question_withdraw` drops it. The answer arrives as your next message opening `[ask <id>]`, what they chose in words then its data as JSON; a dismissal opens the same way. Act on the answer at once; a dismissal is a no. Carry on with what the question does not block. A follow-up ticket is a `go` card naming its slug, goal and files; on the yes, message the main session the approved proposal. Ask everything one decision needs in one card, then end your turn. `urgent` (one sentence why they must act now) draws the card red. Asked by the main session or a session holding an open ticket (the card names its ticket); refused for anyone else. Returns the id.", vec![
                Opt::string("id").required().help("kebab-case, named after the decision, e.g. release-13-2; the same id revises the card"),
                Opt::string("template").required().choices(crate::lenses::questions::TEMPLATES).help("go, choice, multi, value, draft or done"),
                Opt::string("title").required().help("the question itself, one line, at most 120 characters"),
                Opt::strings("context").help("the facts the user needs, one line each (at most 6, inline Markdown: `code`, **bold**, [label](https://…))"),
                Opt::string("recommendation").help("what you recommend and why, one or two sentences"),
                Opt::string("urgent").help("only when the user must act now: one sentence saying why; draws the card red"),
                Opt::string("for_ticket").help("main session only: the open worker ticket this question holds; its holder wakes when the user answers or dismisses it"),
                Opt::string("sets_going").help("go: what a yes sets going"),
                Opt::string("reversal").help("go: how it is undone, or that it cannot be"),
                Opt::strings("options").help("choice: 2 to 5 options, each `id: Label — why` (the why optional), e.g. `ship: Ship now — the fastest path`"),
                Opt::string("recommended").help("choice: the id of the option you recommend; it is preselected"),
                Opt::string("decisions").help("multi: a JSON list of 2 to 8 {id, title, options: [\"id: Label — why\", …], recommended}"),
                Opt::string("label").help("value: what the field holds, e.g. Monthly budget (EUR)"),
                Opt::string("input").choices(["text", "number", "date"]).help("value: the field's kind; default text; a date is YYYY-MM-DD"),
                Opt::string("default").help("value: what the field holds before they type"),
                Opt::string("to").help("draft: where it goes and as whom, e.g. #releases on Slack, as the user"),
                Opt::string("text").help("draft: the text to send, which they may edit"),
                Opt::strings("attachments").help("draft: what goes with it, each `name` or `name https://link`"),
                Opt::string("command").help("done: the command or step only the user runs"),
            ])),
            ("withdraw", keyed_verb("Withdraw one of your open questions: you no longer need its answer. Its card leaves the user's open Questions, and no answer reaches you. Refused when you have no open question of that id.", vec![
                Opt::string("id").required().help("the question's id"),
            ])),
        ])),
        ("ask", group("asks to the user (questions, and older forms), by the id their [ask <id>] message names", vec![
            ("show", keyed_verb("Read one of your asks to the user by its id: the whole question, its state (open, answered, dismissed, withdrawn, gone, superseded), when it was asked and settled and by whom, and the answer's data.\n\nThe id is the question's `id`, the one an `[ask <id>]` message names: when such a message leaves you unsure which question it settles, read the ask here before acting; the id, never which ask is newest, says which one it is. Readable by the session that asked, the main session and the user; refused for anyone else, and for an unknown id.", vec![
                Opt::string("id").required().help("the ask's id: the question's id, as [ask <id>] names it, e.g. release-13-2"),
            ])),
            ("list", keyed_verb("List a session's asks to the user, open first, then newest first: each one's id, state, when it was asked and the start of its text.\n\nThe excerpt only helps you spot an ask: `ask_show` with its id says what it asked. Readable by the session that asked, the main session and the user.", vec![
                Opt::string("session").help("whose asks: default the session this caller runs as (for the user, the main session); another only as the main session or the user"),
                Opt::int("limit").default_int(20).help("at most this many asks; default 20"),
            ])),
        ])),
        ("merge", group("merge slots: a session orders one as soon as it knows it will open a PR and the PR attaches itself; the owning session runs OMP's `/review` or `ocr delegate` and records the result on the current head with `merge review`; overlordd marks the slot ready after a clean recorded review and green CI, unless held; the orchestrator calls it where applicable; overlord handles landing; no session merges; everyone reads the board", vec![
            ("order", keyed_verb("Order a merge slot as soon as you know your ticket will open a pull request, before you write it: you get its number (`#452`) at once and go on working.\n\nThe orchestrator plans around ordered slots. The slot links the task to its repository now, and the pull request on its `branch` attaches itself once it opens (overlordd looks every minute and tells you); `merge_attach` is only for a pull request on another branch. One slot per pull request. Name the ticket by `slug` (or `id`). Run by the ticket's session, or the main session on its behalf; refused for another session's ticket. The repository's name and default branch are read off GitHub now. Returns the slot, state `ordered`.\n\nWhere the workspace sets `merge.conventional-owners`, title the pull request as a Conventional Commit header, `<type>(<scope>): <description>`: `feat` or `fix` for anything a user sees new, changed or fixed (only `feat`, `fix`, `perf`, `revert` and breaking changes reach the changelog), never `chore` or `refactor` for those; a breaking change takes `!` before the `:` and a body line `BREAKING CHANGE: <what to do instead>`; a migration, or a merge, review or brief flow change the title does not name, takes its own body line `Changelog: <type>(<scope>): <description>`.", vec![
                Opt::string("id").help("the ticket's id, as `subject_show` shows it, e.g. CL; or give `slug`"),
                Opt::string("slug").help("the ticket's slug, e.g. main-session-tools; or give `id`"),
                Opt::string("repo").help("the repository as owner/name, e.g. acme/app (the CLI defaults to its checkout's origin)"),
                Opt::string("base").help("the branch the pull request merges into, e.g. main; default: the repository's default branch; the attached pull request's own base replaces it"),
                Opt::string("branch").help("the head branch the pull request will have, e.g. feat/my-task; its open pull request attaches itself to the slot; default: the branch your worktree is on when it is a checkout of `repo`, else feat/<slug>"),
                Opt::strings("areas").help("a path prefix the pull request expects to touch, one per value, e.g. [\"crates/overlord/src/merge\"]; areas keep slots apart until their diffs are read"),
                Opt::string("size").choices(["small", "medium", "large"]).help("the pull request's rough size; default medium; small ones are called first"),
                Opt::int("eta-minutes").help("roughly how many minutes until the pull request is ready, e.g. 90"),
                Opt::strings("depends").help("a slot number this one must land after, one per value, e.g. [\"451\"]: only for a real ordering (a migration, a library; overlapping `areas` order slots by themselves), and the pull request's body then says `Depends on <owner/repo>#<n>`; never a slot a merge train carries"),
                Opt::string("note").help("one line the orchestrator reads with the slot"),
            ])),
            ("attach", keyed_verb("Attach a pull request to your merge slot by hand: only for one on another branch than the slot's, since overlordd attaches the open pull request of the slot's branch itself. Its head is read off GitHub.\n\nThe slot goes `preparing`: the owning session runs OMP's `/review` or `ocr delegate` on that exact head and records it with `merge review`. Overlordd marks it ready once its newest recorded review has no open findings and CI is green on the same head. Run by the slot's session or the main session. Refused when the pull request is not open, belongs to another ticket (make it this ticket's with a `Ticket: <slug>` line in its body, or push it from a branch your worktree checked out), already rides another slot, or, on a repository that squashes, has a title that is no Conventional Commit header (retitle it, then attach again); also when the slot holds another pull request (`merge_cancel` it and order a new one) or is called. Returns the slot.", vec![
                Opt::int("slot").required().help(SLOT),
                Opt::int("pr").required().help(PR_NUMBER),
            ])),
            ("update", keyed_verb("Change your merge slot: hold it back or release it, give its new `head` after a push, change what the orchestrator plans with, or mark it `ready` yourself.\n\nYou need not mark a slot ready: overlordd does it on its own once your newest review recorded on the attached head with `merge review` left no finding open, every check on it is green, every check the base requires reported and it merges cleanly, and tells you. `hold: true` with a `reason` keeps the slot back (a release that waits for other work): it is never marked ready, and a ready one goes back to `preparing`, until `hold: false` releases it. `ready` marks it ready yourself, requeues an expired call or a sent-back land, or with `ci_override` covers red checks no change can fix; it is refused while a check on the attached head is red or still running (the refusal links each check), while the newest recorded review on that head left a finding open or none is recorded, and while the slot is held. A ready slot whose head turns red goes back to `preparing` on its own. After `ready`, end your turn: overlord handles landing. A new `head` sends the slot back to `preparing`, even mid-land: run OMP's `/review` or `ocr delegate` again and record the new SHA with `merge review`. `areas` and `depends` replace the slot's lists. A slot a merge train carries is merged by the train: message its driver about new commits on it. Run by the slot's session or the main session. Refused when nothing is named, for `ready` or `head` before a pull request is attached, for a `head` that is no commit SHA or is not the pull request's head on GitHub (push first), and for any change but `ready` or `head` while the slot is called. Returns the slot.", vec![
                Opt::int("slot").required().help(SLOT),
                Opt::bool("hold").help("true holds the slot back with `reason`: overlordd never marks it ready and a ready one goes back to preparing; false releases it"),
                Opt::string("reason").help("with `hold: true`, why the slot is held, e.g. \"the release waits for #331\"; shown on the board"),
                Opt::flag("ready").help("mark it ready yourself: requeue an expired call or a sent-back land, or with `ci_override`; overlordd marks a green slot whose head's review left no finding open ready on its own"),
                Opt::string("head").help("the pull request's new head after a push: its sha, e.g. 4f2c1ab9d3e5f60718293a4b5c6d7e8f90a1b2c3; a short one is completed from GitHub"),
                Opt::string("ci-override").help("with `ready`, why the slot is ready although checks on its head are red, or no check ran on it: a CI outage, a check this pull request cannot affect; refused while a check still runs; covers the checks red now and no other, or the head no check ran on; logged on the slot and told to the main session and the orchestrator"),
                Opt::strings("areas").clearable().help("replaces the path prefixes the pull request touches, one per value; an empty list (`[]`) clears them"),
                Opt::string("size").choices(["small", "medium", "large"]).help("the pull request's rough size"),
                Opt::int("eta-minutes").help("roughly how many minutes until the pull request is ready"),
                Opt::strings("depends").clearable().help("replaces the slot numbers this one must land after, one per value; an empty list (`[]`) clears them; never a slot a merge train carries"),
                Opt::string("note").help("one line the orchestrator reads with the slot"),
            ])),
            ("cancel", keyed_verb("Cancel your merge slot when its pull request will not merge after all: the slot leaves the queue and the orchestrator is told.\n\nRun by the slot's session or the main session; refused for a slot that merged or was already cancelled. Returns the slot.", vec![
                Opt::int("slot").required().help(SLOT),
                Opt::string("note").help("why, for the orchestrator"),
            ])),
            ("status", keyed_verb("Read the merge board: every live slot by repository and base, in calling order, with its number, state (ordered, preparing, ready, called, expired), its place in the plan, pull request, session, ticket, the review on its head and call deadline.\n\nUse it to see where your slot stands, or before acting on a call that failed.", vec![
                Opt::flag("json").help("return the machine-readable JSON (with train ids) instead of the table; base and default_base differ when a pull request targets another branch than its repository's default: say so whenever you ask about that slot; ci_red set on a slot: its head is still red"),
                Opt::string("repo").help("only this repository's slots, as owner/name"),
            ])),
            ("plan", keyed_verb("Read the order the orchestrator calls slots in: every live slot with what it waits for, and the slots callable now.\n\nIts order is the default calling order: called, then ready, small before large, then oldest; a ready slot whose areas meet an earlier ready or called one's waits behind it; a slot with no pull request never holds a ready one back. The owning session reviews its head and records the result; the orchestrator acts on ready slots, not on reviews or CI. A stack's layers are no merge order: never hold the head's slot for a lower layer's; a holder that collapses a stack keeps the head's slot and cancels the lower ones.", vec![
                Opt::flag("json").help("return the machine-readable JSON instead of the table"),
            ])),
            ("call", keyed_verb("Call a ready merge slot: overlord lands it, bringing its branch up to date, waiting for its checks and merging it as the repository's account. The slot's note shows the land's step; a fault sends the slot back to its session, a blocking base branch policy back to `ready`, and you are told.\n\nSlots of a base whose files are disjoint may be called together; overlord brings each up to date with what the others land. A CI override on a head is its holder's call, not yours to second-guess.\n\nOrchestrator only. Refused unless the slot is ready with a pull request attached, `merge.auto-merge` allows it (`yes`; under `ask`, and under `deploys-ask` on a repository `merge.deploys` lists, only once the user approved the slot in the panel; under `deploys-ask` elsewhere as under `yes`; never under `no`), its head is still the pull request's, it was marked ready (so the newest review on its head left no finding open), every slot it depends on merged, and no called slot of its base touches the same files; a slot carried by a train is called through the train's own slot. Returns the slot.", vec![
                Opt::int("slot").required().help(SLOT),
                Opt::int("ttl-minutes").help("how many minutes the land may go without progress, 5 to 1440; each update of the branch restarts it; default the workspace's setting, 20 unless changed; set it only when its checks are known to take long"),
            ])),
            ("approve", keyed_verb("Approve the call of a ready merge slot, as the user answers the question `merge.auto-merge: ask` (or `deploys-ask`) raised: the orchestrator is then told it may call it.\n\nRun by the main session, on the user's word, or by the user. Refused unless `merge.auto-merge` asks for the slot (`ask`, or `deploys-ask` on a repository `merge.deploys` lists) and the slot is ready. The approval covers the slot's current head and one call: a new head, or a call that ended, needs a new one. Returns the slot.", vec![
                Opt::int("slot").required().help(SLOT),
            ])),
            ("review-start", keyed_verb("Start a review in your own managed OMP session. Choose `omp-review` for OMP's `/review` or `ocr-delegate` for an actual host-managed OCR delegate run. Only the slot owner can start a review. The request binds the current pull request, head and merge base and returns a run ID when the host accepts it, not a verdict. Once the host completes the review, record it with `merge_review`. A head or merge-base change needs a fresh review.", vec![
                Opt::int("slot").required().help(SLOT),
                Opt::string("method").required().choices(["omp-review", "ocr-delegate"]).help("which review to run: OMP's `/review` or actual `ocr delegate`"),
            ])),
            ("review", keyed_verb("Record the confirmed completion of a review you started with `merge_review_start`. The host must have completed it on the slot's exact current pull request, head and merge base, in your current assignment. This does not start a review; an arbitrary summary, an earlier target, and OCR preview/rule alone cannot make the slot ready.\n\nGive the tool, current head, actual open finding count and a note. Readiness requires a verified review with no open findings and green CI on that head; after fixing findings review the new head. Returns the slot.", vec![
                Opt::int("slot").required().help(SLOT),
                Opt::string("tool").required().choices(["omp-review", "ocr"]).help("the tool that ran the review: `omp-review` for OMP `/review`, or `ocr` for `ocr delegate`"),
                Opt::string("head").required().help("the SHA the review ran on, full or short; must match the slot's current attached head"),
                Opt::int("findings").required().help("the open finding count reported by the host; 0 only for a clean completion"),
                Opt::string("summary").required().help("the owner's note about the confirmed review; it cannot change the host's verdict"),
            ])),
            ("allow-mass-deletion", keyed_verb("Let a merge slot land a head whose tree deletes the repository: no file left, under half of the base's non-image files, or `Cargo.toml`, `crates`, `packaging` or every `.git*` root entry gone. Such a head is otherwise refused at `merge_update` `ready`, at the call and at the land.\n\nRun by the main session, on the user's word, or by the user; never by the slot's session. Covers every head of the slot. The reason is logged in the slot's history and told to its session and the orchestrator. Returns the slot.", vec![
                Opt::int("slot").required().help(SLOT),
                Opt::string("reason").required().help("what the user said: why this pull request deletes most of the repository"),
            ])),
            ("waive", keyed_verb("Drop a dependency a merge slot waits on, so it may be called before that slot merges: a cycle, a holder that stalled, or one its session set by mistake. Never ask a session to cancel a slot to unblock another.\n\nRun by the orchestrator, the main session or the user. The reason is logged in the slot's history and told to its session. Returns the slot.", vec![
                Opt::int("slot").required().help("the slot that waits, as `merge_order` printed it (`#452` is 452)"),
                Opt::int("dependency").help("the slot number to drop from its depends; default all of them"),
                Opt::string("reason").required().help("why the slot may land first; logged and told to its session"),
            ])),
            ("revoke", keyed_verb("Take a merge slot's call back: its land stops and its session is told why. Never revoke a train's call to be rid of one carried slot: `merge_train_drop` it.\n\nRun by the orchestrator, the main session or the user. The session fixes what held the slot, then marks it ready again. Returns the slot.", vec![
                Opt::int("slot").required().help(SLOT),
                Opt::string("reason").required().help("why, in the words its session reads"),
            ])),
            ("extend", keyed_verb("Renew a called slot's deadline from now, while overlord's land of it still moves (its checks still running).\n\nOrchestrator only. Returns the slot.", vec![
                Opt::int("slot").required().help(SLOT),
                Opt::int("ttl-minutes").help("how many minutes from now, 5 to 1440; default the workspace's setting, 20 unless changed"),
            ])),
            ("admin", group("admin merge: whether overlord's land may merge past a blocking base branch policy (skipping code-owner review), the user's ladder. A session requests a yes (`request`); the main session, on the user's word, gives it (`ask`); a yes is ended with `revoke`; `status` reads the level and every live yes. The levels, and the main-only setting that picks one, are Settings → Merge", vec![
                ("ask", keyed_verb("Give a session the user's yes for an admin merge, as soon as the orchestrator reports a slot the base branch policy blocks.\n\nThe call records an approval the user gives by their click in the panel, which is their word. Under ask every time it covers one pull request, under ask once until revoked and ask once its repository; under off it gives nothing, as no approval is needed; under on it refuses.", vec![
                    Opt::string("repo").required().help("owner/name of the pull request, e.g. Les-Sherpas/overlord"),
                    Opt::int("pr").required().help("the pull request's number, e.g. 971"),
                    Opt::string("session").required().help("the slot's session"),
                ])),
                ("request", keyed_verb("Ask the main session for an admin merge yes on your pull request. It gives you nothing; the yes arrives from the main session.\n\nOnly when the orchestrator tells you a base branch policy blocks your slot; whether overlord may merge past it is the user's ladder (`merge.admin`), never yours.", vec![
                    Opt::string("repo").required().help("owner/name of the pull request, e.g. Les-Sherpas/overlord"),
                    Opt::int("pr").required().help("the pull request's number, e.g. 971"),
                ])),
                ("revoke", keyed_verb("End an admin merge yes for a repository: drop your own; the main session names whose, or ends every session's.", vec![
                    Opt::string("repo").required().help("owner/name, e.g. Les-Sherpas/overlord"),
                    Opt::string("session").help("whose yes to end; default: the caller's own (the main session and the user: every session's)"),
                ])),
                ("status", keyed_verb("Read the admin merge level, its window and every live yes: who it is for, which repository and pull request, and when it lapses.", vec![
                    Opt::flag("json").help("print the machine-readable JSON instead of the table"),
                ])),
            ])),
            ("push", group("a `git push` to a protected branch (main, master, the default): the user's ladder, as `admin`. A session requests (`request`); the main session, on the user's word, gives the yes (`ask`); a yes is ended with `revoke`; `status` reads the level, the force mode and every live yes. A force push also needs `guard.push-force` (refuse, ask, with-lease, allow; default refuse): under `ask` its yes is asked and given with `force`, covers one force push of that branch by that session and stands for the `guard.push` yes. A branch deletion stays refused at every level. The levels, and the main-only settings that pick them (`guard.push`, `guard.push-force`), are Settings → Merge", vec![
                ("ask", keyed_verb("Give a session the user's yes to push to a protected branch, only on the user's word. It covers that branch of that repository for that session: under ask every time one push, under ask until revoked that branch's window, under ask once until you revoke it; under off it gives nothing, none needed; under on it refuses.\n\nWith `force`, a yes to FORCE-push that branch once (it rewrites its history), only under `guard.push-force` `ask`; the card names the old and new tips when given, and a yes naming `old` covers only a lease that pins that tip.", vec![
                    Opt::string("repo").required().help("owner/name of the repository, e.g. Les-Sherpas/skills"),
                    Opt::string("branch").required().help("the branch's short name, e.g. main"),
                    Opt::string("session").required().help("the session that may push with it"),
                    Opt::flag("force").help("a yes to FORCE-push the branch once (guard.push-force ask), not a plain push"),
                    Opt::string("old").help("with force: the tip the force push replaces, as the request named it; the yes then covers only a lease pinning it"),
                    Opt::string("new").help("with force: the tip the force push puts, as the request named it"),
                ])),
                ("request", keyed_verb("Ask the main session for a yes to `git push` to a protected branch, or with `force` to FORCE-push it once (only under `guard.push-force` `ask`). It gives you nothing; the yes arrives from the main session.", vec![
                    Opt::string("repo").required().help("owner/name of the repository, e.g. Les-Sherpas/skills"),
                    Opt::string("branch").required().help("the branch's short name, e.g. main"),
                    Opt::flag("force").help("ask to FORCE-push the branch (it rewrites its history), not a plain push"),
                    Opt::string("old").help("with force: the branch's current tip the force push replaces (`git ls-remote origin refs/heads/<branch>`); the yes then covers only a lease that pins it"),
                    Opt::string("new").help("with force: the commit the force push puts (`git rev-parse HEAD`)"),
                ])),
                ("revoke", keyed_verb("End a push yes for a repository: drop your own; the main session names whose, or ends every session's.", vec![
                    Opt::string("repo").required().help("owner/name, e.g. Les-Sherpas/skills"),
                    Opt::string("branch").help("end only the yeses on this branch; default: every branch of the repository"),
                    Opt::string("session").help("whose yes to end; default: the caller's own (the main session and the user: every session's)"),
                ])),
                ("status", keyed_verb("Read the push level, its window, the force push mode and every live yes, force yeses included: who it is for, which repository and branch, and when it lapses.", vec![
                    Opt::flag("json").help("print the machine-readable JSON instead of the table"),
                ])),
            ])),
            ("train", group("merge trains: one PR carries several slots, one call merges them all; a train may be declared from slots before any PR exists", vec![
                ("declare", keyed_verb("Declare a merge train on a repository's base from slots, before any of their pull requests exists: one pull request will carry them all, in order, and one call merge them.\n\nNone of the carried slots is called on its own. When the driver attaches the train's pull request (its body starting with a `Carries #<a>, #<b>` line) to its own slot, that slot becomes this train; `merge_train_add` puts more on it by its `id`. Run by the orchestrator, the main session or the driver. Returns the train with its id.\n\nThe orchestrator names the slots once each in landing order, and as driver the holder of the last slot or the most central one, then messages the driver `TRAIN <owner/repo>#<base>: #a, #b, #c` (slot numbers); the train's slot is called like any other.\n\nThe driver builds it: `merge_order` its own slot, branch `train/<slug>` from `origin/<base>`, `git merge` each carried slot's pull request head in order, resolving conflicts, push, and open one pull request whose body starts `Carries #<pr a>, #<pr b>` and whose title is one Conventional Commit header for the whole train; `merge_attach` it, then gate its head like any other: the driver runs OMP's `/review` or `ocr delegate` and records the result on the train's exact head with `merge review`. That review covers every carried slot. A slot it cannot fix: `merge_train_drop` and remove its commits. Never close the carried pull requests: the land does, and each carried slot's session still closes its own ticket.", vec![
                    Opt::string("repo").help("the repository as owner/name, e.g. acme/app (the CLI defaults to its checkout's origin)"),
                    Opt::string("base").help("the branch the train merges into, e.g. main; default: the repository's default branch"),
                    Opt::string("driver").help("the session building the train branch; default: this caller"),
                    Opt::strings("slots").help("a slot to carry, one per value, in the order the train merges them, e.g. [\"451\", \"452\"]"),
                    Opt::string("note").help("one line on why the train is declared, shown with it"),
                ])),
                ("end", keyed_verb("End a merge train that will not merge: every slot it carried is ready again on its own head, keeping its verdict.\n\nName the train by its own `slot` or by its `id`. Run by its driver, the orchestrator or the main session; refused for a train already ended or merged. Overlord ends a declared train itself once its driver retired.", vec![
                    Opt::int("slot").help("the train's own slot, once its pull request is attached"),
                    Opt::int("id").help("the train's id, as `merge_status` with `json` shows it"),
                    Opt::string("note").required().help("why it is ended, for its driver and the orchestrator"),
                ])),
                ("add", keyed_verb("Put a slot on a merge train: its carried head is read off GitHub again, and its session and the driver are told.\n\nName the train by its own `slot` or a declared train's `id`. Run by its driver, the orchestrator or the main session; refused for a train already ended or merged, and for a carried pull request that is not open. Returns the train.", vec![
                    Opt::int("slot").help("the train's own slot; omit it and name a declared train by `id`"),
                    Opt::int("id").help("a declared train's id, when it has no slot of its own yet"),
                    Opt::int("carried").required().help("the slot to carry"),
                ])),
                ("drop", keyed_verb("Take a slot off a merge train when it cannot be fixed on the train: it is ready again on its own head, keeping its verdict; then remove its commits from the train branch.\n\nName the train by its own `slot` or a declared train's `id`. Run by its driver, the orchestrator or the main session; refused for a train already ended or merged.", vec![
                    Opt::int("slot").help("the train's own slot; omit it and name a declared train by `id`"),
                    Opt::int("id").help("a declared train's id, when it has no slot of its own yet"),
                    Opt::int("carried").required().help("the carried slot to take off"),
                    Opt::string("note").required().help("why it is off the train, for its session"),
                ])),
            ])),
        ])),
        ("review", group("review: the main session's verdict on a proposed custom condition or lens script", vec![
            ("condition", keyed_verb("Accept or reject a custom condition, or a lens's refresh script (`lens:<id>`), a session proposed, as the main session. The notice carries the script and the six checks; accept only if all hold.\n\nExactly one of `accept` or `reject`; `reject` needs `reasons`. Refused for a condition that does not exist or is no longer pending.", vec![
                Opt::string("name").required().help("the condition's name, as the ask gives it"),
                Opt::flag("accept").help("the condition is stored as is and runs for every card that names it"),
                Opt::flag("reject").help("the condition is refused: its proposer reads `reasons` and may propose a fixed one"),
                Opt::string("reasons").help("with `reject`: plain words the proposer can act on, naming the line and the fix"),
            ])),
        ])),
        ("table", keyed_verb("Read the workspace's board: its tickets and sessions as a Markdown table.\n\nUse it for an overview of who holds what; `subject_show` gives one ticket in full.", vec![
            Opt::flag("all").help("include closed tickets"),
            Opt::flag("json").help("return the machine-readable JSON (workspace, tickets, sessions) instead of Markdown"),
        ])),
        ("doctor", bare_verb("replay check and shadow diff of a COPY of overlord.db (facts slice 1): --seed seeds new rows, --repair rebuilds the shadow tables; --host checks this host's tools", vec![
            Opt::string("db").help("the overlord.db copy to check; the live db is refused"),
            Opt::flag("host").help("check this host's tools against packaging/pins.lock and the provider instead; exits 1 when a hard tool is missing or too old"),
            Opt::flag("json").help("every diff, not the first 20"),
            Opt::flag("repair").help("rebuild the shadow tables from the log when the replay check fails"),
            Opt::flag("seed").help("append a seed for each row with no fact yet"),
        ])),
        ("panel-read", keyed_verb("the panel's whole read in one process: table --json --all, status, todo list --json --all, cron list, panel.usage-reset", vec![])),
        ("id", keyed_verb("what an id names in this workspace, new or old, a Blockers card's B<n> too: kind, key and title of each hit (a card's also its session and state)", vec![
            Opt::string("id").required(),
        ])),
        ("create", keyed_verb("bootstrap a workspace: the main session as an rpc child in its directory, and SIZE worker sessions (0: the main session alone)", vec![
            Opt::int("size").required(),
            Opt::string("model").required(),
            Opt::string("name").help("human name of the new workspace, --project is its key"),
            Opt::string("repo").help("the repository it works on, the main session's directory and dispatch's default clone: a path, owner/name, or a name under ~/code/{perso,work}; default none (its own directory under the state dir, and every dispatch names --repo)"),
        ])),
        ("spawn", keyed_verb("Add one worker session to the workspace: named, given a home and a brief, recorded, and its agent started.\n\n`dispatch` spawns a session for each ticket by itself; spawn one ahead only to hand a ticket to it with `to`. Main session or the user only. Returns the new session's name.", vec![
            Opt::string("model").help("the model it runs on; default the workspace's own"),
        ])),
        ("wait-joined", keyed_verb("Wait until the named sessions have started, checking every 5 seconds, up to `timeout` seconds.", vec![
            Opt::positional("names").many().help("the sessions' names as `session_list` shows them, e.g. [\"WobblyNoether-3f9a\"]"),
            Opt::int("timeout").default_int(60).help("seconds to wait for them to start; default 60"),
        ])),
        ("retire", keyed_verb("Scale a session in: close its home, delete its brief and mark it retired.\n\nMain session or the user only. Refused for the main session, for a session already retired, and for one that still holds a ticket (close or reassign it first).", vec![
            Opt::string("name").required().help(SESSION_NAME),
        ])),
        ("status", keyed_verb("Read the workspace's session map: the main session, the standing orchestrator session and every worker, each with its home, idle flag and join time, plus each scout source's scans.", vec![])),
        ("dispatch", keyed_verb("Send a new ticket to a fresh session and record it, and that session ends with it.\n\n`profile` picks the session: `worker` (the default) is for code, fixes, features and anything that changes a repository: it gets its own worktree and branch `feat/<slug>` and delivers through a pull request. `documentalist` is for reports, documents, lavish artifacts, research, audits, design drafts and answers to \"show me\": it gets a scratch directory, no worktree, branch or pull request, iterates with the user and commits, pushes and merges nothing. To turn a documentalist's work into a change, dispatch a `worker` ticket with `follows` naming it. A custom role of the workspace (`role_list`, made with `role_set`) is named the same way: `generic` runs operational work (maintenance, cleanup, one-off commands, a skill) in a scratch directory, with no repository and no pull request.\n\n`body` is the ticket's Markdown: goal, files or links, what done means, what is not allowed. `follows` names the ticket this one continues: its summary, notes, pull request and session file are handed over. Never a documentalist or scratch role for code. The body never repeats a session rule; a continuation's body names what the earlier ticket still owns. A request on a timer is a schedule (`schedule_add`), not a dispatch. Main session or the user only. Refused for a slug already used, a `to` session of the other profile or one that holds another open ticket, a body with unrendered placeholders, and a worker ticket in a workspace with no repository unless `repo` names one. Returns the ticket and its session.", vec![
            Opt::string("to").help("an existing session of the same profile holding no open ticket; default none: a new session is spawned for the ticket"),
            Opt::string("profile").help("the role that works the ticket: worker (default) delivers a change to a repository through a pull request; documentalist produces a report, document, research, audit or artifact and never delivers; or one of the workspace's custom roles (`role_list`), e.g. generic for operational work with no repository and no pull request"),
            Opt::string("follows").help("the slug of the ticket this one continues: its last watcher summary, notes, pull request and session file ride in the start prompt, and with no project_key the ticket joins its project"),
            Opt::string("projectKey").help(PROJECT_KEY_HELP),
            Opt::string("projectTitle").help(PROJECT_TITLE_HELP),
            Opt::string("slug").required().help("the new ticket's slug: lowercase letters, digits, `.`, `_` and `-`, starting with a letter or digit; it names the branch feat/<slug> and the worktree directory, e.g. fix-panel-scroll"),
            Opt::string("title").required().max_chars(crate::store::tickets::TITLE_MAX).help(TICKET_TITLE_HELP),
            Opt::string("bodyFile").required().help(format!("the ticket's body in Markdown{}", crate::cli::tools::FILE_HELP_SUFFIX)),
            Opt::string("repo").help("the clone the ticket works in: a path, owner/name, or a name under ~/code/{perso,work}; default the workspace's repository"),
            Opt::strings("todo").help("a todo id the ticket carries, one per value: linked, the todo follows the ticket's state"),
            Opt::string("on").help("where the fresh session runs: `central`, or an enrolled node's name (`node list`). A named node that is offline refuses the dispatch: the ticket is never moved elsewhere. Default: placement decides, on the central unless a needed tool is only on a node"),
            Opt::int("estimateMinutes").help("roughly how many minutes the ticket takes, e.g. 90: one over `nodes.placement.long-task-minutes` runs on the central unless `on` names a node"),
            Opt::flag("durable").help("the ticket must not stop with a laptop: it runs on the central unless `on` names a node"),
            Opt::strings("needs").help("a tool the ticket needs on its host, one per value, as nodes report them (`node list` tools), e.g. brew: the least loaded online node reporting every one runs it, the central when none does"),
        ])),
        ("restart", keyed_verb("start the main session of a running workspace on a fresh session, as an rpc child in its directory (exit 2 while its child still runs, unless --force)", vec![
            Opt::string("model").required().help("the model it starts on; recorded for the workspace"),
            Opt::string("main").help("main session name, when several candidates exist"),
            Opt::flag("force").help("stop its running child first"),
        ])),
        ("main", group("the main session's own agent", vec![
            ("restart", keyed_verb("Restart your own agent once your current turn ends, on the same session file: your conversation, model and directory carry over, and mcp.json and the prompts are read again, so a newly configured MCP server loads.\n\nCall it, then end your turn: it returns at once, the restart follows, and a notice tells you when it is done. With `mcp_only` it does not restart but sends your agent `/mcp reload`, which reads mcp.json again and rebinds the MCP tools in the same process. Main session or the user only. Refused when you have no session file on disk yet (the agent writes one with its first answer).", vec![
                Opt::flag("mcpOnly").help("do not restart: once the turn ends, send the running agent `/mcp reload`, which reads mcp.json again and rebinds its tools"),
            ])),
        ])),
        ("reinject", keyed_verb("rewrite every session's brief: a changed one is a notice to the sessions holding a ticket and rides on an idle session's next dispatch", vec![])),
        ("stop", keyed_verb("stop the workspace's sessions but the main session, delete briefs", vec![
            Opt::flag("closeWorking").help("close sessions mid-subject"),
        ])),
        ("restore", db_verb("bring every workspace's sessions back after a restart (overlordd runs it first)", vec![])),
        // Light ticket model: no progress notes; `pass-now` cut (`cron run --name supervisor-pass` fires the row).
        ("supervisor", group("supervisor: overlordd's minute pass (incidents, pushes, replies), a scheduled job", vec![
            ("show", keyed_verb("the last pass and what the supervisor-pass row did last", vec![])),
            ("tickets", keyed_verb("Read every open ticket's facts as ages (agent live, last reply, pull request, READY) and the push overlordd sends next for each.\n\nUse it to spot a stalled ticket before acting on it.", vec![])),
        ])),
        ("scout", scout()),
        ("todo", group("the scout's triage list: findings the panel reads", vec![
            ("add", keyed_verb("record a finding; prints its id", vec![
                Opt::string("title").required().max_chars(crate::vigie::verbs::TITLE_MAX).help(format!("one line naming the finding, at most {} characters: what the folded panel row shows", crate::vigie::verbs::TITLE_MAX)),
                Opt::string("text").required().help("the finding, one paragraph, as the scout wrote it; the same text as another todo's is refused"),
                Opt::strings("from").help("the message it rests on, one value per message, repeatable; the first one becomes the todo's source. A value is key=value pairs separated by `;`, channel and id required: channel=<gmail-work|gmail-perso|slack|whatsapp|imessage>;id=<message id>[;permalink=<url>][;sender=<name>][;date=<ISO 8601 instant>][;chat=<WhatsApp JID|iMessage chat id>]. Slack: channel=slack;id=C0123ABCD:1765012345.123456;permalink=https://acme.slack.com/archives/C0123ABCD/p1765012345123456;sender=Ann;date=2026-12-06T09:30:00Z"),
                Opt::string("source").choices(["gmail-work", "gmail-perso", "slack", "whatsapp", "imessage", "panel"]).help("only for a writer with no message: panel, the user's own hand; refused for a session"),
            ])),
            ("state", keyed_verb("the main session closes a todo it recorded: done, stale or cancelled, with --note; journalled, so Undo takes it back", vec![
                Opt::string("id").required().help("the todo's id, as `todo add` printed it"),
                Opt::string("state").required().choices(["done", "stale", "cancelled"]).help("done: settled; stale: no longer relevant; cancelled: recorded by mistake"),
                Opt::string("note").required().help("why, one line the user reads on the row"),
            ])),
            ("list", keyed_verb("live rows, the most pressing level first then the oldest", vec![
                Opt::flag("all").help("every band, closed rows included (the panel's page reads it)"),
                Opt::strings("band").help("only these bands: needs, hand, later, closed; default needs,hand"),
                Opt::strings("source").help("only todos a message of these channels cites (or whose own source is one)"),
                Opt::strings("level").choices(["CRITICAL", "HIGH", "MEDIUM", "LOW", "NONE"]).help("only these levels"),
                Opt::strings("state").choices(["new", "in_progress", "ask", "error", "done", "stale", "cancelled", "noise", "postponed"]).help("only these states"),
                Opt::string("q").help("words, matched as prefixes over titles, texts and the cited messages"),
                Opt::string("sort").help("comma-separated keys, `-` for descending: level, age, state, source, title (default level,-age)"),
                Opt::int("limit").help("at most this many rows; default every one"),
                Opt::flag("json").help("the panel's shape: id, title, text, source, sources, state, level, postponed_until, note, recorded_by, created_ts, state_ts, seen_ts, band, unseen"),
            ])),
            ("postpone", keyed_verb("hide until --for elapses; forever never surfaces", vec![
                Opt::string("id").required(),
                Opt::string("for").required().choices(["1h", "1d", "1w", "1m", "forever"]).help("1h, 1d, 1w, 1m (30 days), forever"),
            ])),
            ("set-title", keyed_verb("rename a todo: the one line the folded panel row shows", vec![
                Opt::string("id").required(),
                Opt::string("title").required().help("one line naming the finding, at most 60 characters"),
            ])),
            ("set-state", keyed_verb("move a todo to a triage state; error and ask need --note", vec![
                Opt::string("id").required(),
                Opt::string("state").required().choices(["done", "stale", "cancelled", "noise", "in_progress", "ask", "error", "new"]).help("new: back to not started; noise: the scout was wrong, it was never a todo (closed; counted per source by `scout prefilter-report`)"),
                Opt::string("note").help("why it errored, or what was asked"),
            ])),
            ("undo", keyed_verb("revert a todo's last change (state, note, postpone window, level); again redoes; nothing sent is recalled", vec![
                Opt::string("id").required(),
            ])),
            ("hand-off", keyed_verb("hand a todo to the main session: one notice to it with the whole finding, then in progress", vec![
                Opt::string("id").required(),
            ])),
            ("link", keyed_verb("link a todo to a ticket after its dispatch: the todo follows the ticket's state", vec![
                Opt::string("id").required(),
                Opt::string("slug").required(),
            ])),
            ("unlink", keyed_verb("remove a todo's link to a ticket", vec![
                Opt::string("id").required(),
                Opt::string("slug").required(),
            ])),
            ("reply-draft", keyed_verb("draft replies to the todo's newest cited message in the user's voice; prints the target and every draft", vec![
                Opt::string("id").required(),
                Opt::int("draft").help("revise this draft id (needs --instruction)"),
                Opt::string("instruction").help("the change request for --draft, at most 500 characters"),
            ])),
            ("reply-decide", keyed_verb("yes sends the draft on its channel (or copies it when overlord can't send there); no declines it", vec![
                Opt::int("draft").required(),
                Opt::string("decision").required().choices(["yes", "no"]),
            ])),
            ("followups", keyed_verb("the follow-ups the scout proposed with a todo: yes/no answers, calendar changes and commitments", vec![
                Opt::string("id").required().help("the todo's id"),
            ])),
            ("followup-draft", keyed_verb("User only: draft their answer to a yes/no follow-up, their refusal of a commitment (--answer no), or once its todo is done the message telling its person so (--answer done), in the user's voice; nothing is sent", vec![
                Opt::int("id").required().help("the follow-up's id"),
                Opt::string("answer").required().choices(["yes", "no", "done"]),
                Opt::string("comment").help("a commitment's refusal: why, in the user's words"),
            ])),
            ("followup-send", keyed_verb("User only: send the answer they confirmed on the message's channel (or copy it when overlord can't send there), then close the todo: done, or cancelled for a refused commitment; a done reply (--answer yes) leaves it done", vec![
                Opt::int("id").required().help("the follow-up's id"),
                Opt::string("answer").required().choices(["yes", "no"]),
                Opt::string("body").required().help("the answer as the user confirmed it"),
            ])),
            ("followup-accept", keyed_verb("User only: accept a commitment: send a very short acknowledgement in the user's voice at once, then put the todo in progress, flagged committed", vec![
                Opt::int("id").required().help("the follow-up's id"),
            ])),
            ("followup-lookup", keyed_verb("User only: have overlord find the event a calendar update or delete acts on", vec![
                Opt::int("id").required().help("the follow-up's id"),
            ])),
            ("followup-apply", keyed_verb("User only: have overlord make the calendar change they confirmed", vec![
                Opt::int("id").required().help("the follow-up's id"),
                Opt::flag("notify").help("send the guests Google's update; without it nobody is mailed"),
            ])),
            ("followup-dismiss", keyed_verb("User only: set a follow-up aside", vec![
                Opt::int("id").required().help("the follow-up's id"),
            ])),
            ("resolve-chats", keyed_verb("find the chat of every WhatsApp/iMessage citation that has none (dry run without --apply)", vec![
                Opt::flag("apply").help("write the chats found"),
            ])),
            ("set-level", keyed_verb("main session only: change a todo's emergency level", vec![
                Opt::string("id").required().help("the todo's id, as `todo add` or `todo list` printed it, e.g. Dy"),
                Opt::string("level").required().choices(["CRITICAL", "HIGH", "MEDIUM", "LOW", "NONE"]).help("the emergency level: CRITICAL, HIGH, MEDIUM, LOW or NONE"),
            ])),
            ("reset", keyed_verb("back the db up, delete every todo, and set the channels back to --since (dry run without --yes)", vec![
                Opt::string("since").required().help("ISO 8601 instant the channels resume from"),
                Opt::string("channels").required().help("comma-separated: gmail-work,gmail-perso,slack,whatsapp,imessage"),
                Opt::flag("yes").help("do it; without it the counts print and nothing changes"),
            ])),
        ])),
        ("artifact", group("artifact: a document you made for the user, filed in their Artifacts space", vec![
            ("publish", keyed_verb(artifact::PUBLISH_HELP, vec![
                Opt::strings("files").required().help(artifact::FILES_HELP),
                Opt::string("title").help(artifact::TITLE_HELP),
            ])),
            ("end", keyed_verb(artifact::END_HELP, vec![
                Opt::string("id").required().help(artifact::ID_HELP),
            ])),
            ("list", keyed_verb(artifact::LIST_HELP, vec![
                Opt::string("slug").help(artifact::SLUG_HELP),
                Opt::string("kind").choices(["report", "doc", "lavish", "diagram", "images"]).help(artifact::KIND_HELP),
            ])),
        ])),
        ("lens", group("lens: HTML an agent shows the user, on the Dashboard or in a chat", vec![
            ("set", keyed_verb(&format!("{}\n\n{}", "Show the user a lens: the one visual surface for what words cannot say (a table, a chart, a schema) and for visual interaction with it, in a chat or on the Dashboard: a title and sandboxed HTML (`body`, or a `template` and `fields`), kept live by an optional reviewed `script`.\n\nIn a chat the lens sits in the conversation: the user answers and keeps reading, and can pin the message to come back to it. A plugin only for several screens, storage or settings. It may carry `actions`, controls the host draws under it: `button` (1 to 4, the only way to send), and the inputs `radio`, `select`, `checkbox` and `slider`. The user sets the inputs, presses a button, and you hear `[lens <id>] the user pressed \"Apply\" on \"Title\"` with each input's value. Use them to change what the visual shows (a range, a series, a view), never to put a question: a decision, approval, choice, value or step the user owes you is `question`, drawn in the Questions panel only, and an alert is an alert. Words beat a picture for a one-line fact; a lens is worth its place when it shows shape, comparison or state.\n\nUse the design system first (tokens, `ov-*` components); deviate only where nothing in it fits. Style is never refused; the response notes what would fit. The same `id` replaces it whole. `script` (Python or Bun; shell only with `shell`) prints the HTML or the template's fields as JSON, every `every`, on a read-only token for the public API (OVERLORD_URL, OVERLORD_TOKEN), once the main session accepts it (`review_condition`). A chat lens shows in its chat whatever route set it (a direct call, a shell, a script): at its `lens_set` call, else where it was first set. The frame and the script reach external APIs only through overlordd (overlord.fetch, ovl_fetch), a key named by ref (secret:perso/NAME, op://, bw://), never written in. A dashboard lens needs the main session, the user, or Settings → Roles `sessions.lenses.<role>`; a chat lens is any session\'s own. A table, status, comparison or plan for the user goes in a chat lens (`placement` `chat`), not in chat prose; an image shows in your chat as `![caption](/abs/path.png)`. Returns the lens.", crate::lenses::GUIDE), vec![
                Opt::string("id").required().help("kebab-case, at most 64 characters"),
                Opt::string("title").required().help("one line, at most 120 characters"),
                Opt::string("placement").choices(["dashboard", "chat"]).help("default dashboard"),
                Opt::string("session").help("chat: whose chat; default yours"),
                Opt::string("body").help("HTML, at most 65536 characters"),
                Opt::string("template").help("a template `lens_list` names, instead of `body`"),
                Opt::string("fields").help("the template's fields as a JSON object"),
                Opt::string("actions").help("controls, a JSON array: {kind: button|radio|select|checkbox|slider, id, label} plus options [{id, label}] (radio, select), checked (checkbox), min, max, step, value (slider), default, danger (button); 1 to 4 buttons, at most 12 controls"),
                Opt::string("script").help("refresh script with its #! line"),
                Opt::string("every").help("30s to 24h; default 5m"),
                Opt::string("description").help("with `script`: what its output shows"),
                Opt::flag("shell").help("keep a shell script after the nudge"),
            ])),
            ("remove", keyed_verb("Remove a lens from its Dashboard or chat, with its refresh script. Returns its id.", vec![
                Opt::string("id").required().help("the lens's id"),
            ])),
            ("list", keyed_verb("List the lenses (HTML shown, script review and last error) and the templates with their fields.", vec![
                Opt::string("placement").choices(["dashboard", "chat"]).help("only this placement"),
                Opt::string("session").help("only this chat"),
            ])),
        ])),
        ("memory", group("the workspace's memory, by memory.backend: local (in-process keyword and meaning index), hindsight (its bank) or off", vec![
            ("init", keyed_verb("local: index the workspace's records now and embed them; hindsight: create or update its bank", vec![])),
            ("retain", keyed_verb("Store a decision or a fact a later ticket will need in the workspace's memory.\n\nNever a secret, never progress: progress goes in a ticket note. The text is plain text (one item) or a JSON list of objects, each with its own `content`. Refused when memory is off for the workspace. Returns the stored document ids.", vec![
                Opt::string("file").default_str("-").help(format!("the text to store, or a JSON list of items{}", crate::cli::tools::FILE_HELP_SUFFIX)),
                Opt::string("documentId").help("an upsert key: a later retain with the same id replaces this document"),
                Opt::string("context").help("what the text is about, one line, e.g. decision on the dispatch lock"),
                Opt::strings("tag").help("a tag to recall it by, one per value, e.g. [\"decision\"]"),
                Opt::flag("wait").help("return once the text is searchable by meaning (local: embedded; hindsight: extracted), not before"),
            ])),
            ("recall", keyed_verb("Ask the workspace's memory for the facts relevant to a question: past decisions and what earlier tickets found.\n\nYour ticket's first prompt already carries what the workspace recalled. Use it before deciding something an earlier ticket may have settled. Refused when memory is off for the workspace. Returns the matching facts, most relevant first.", vec![
                Opt::string("query").required().help("what to ask the memory, in words: a question or topics, e.g. why dispatch takes a per-repo lock"),
                Opt::strings("tag").help("only memories stored with any of these tags, e.g. [\"decision\"]"),
                Opt::int("maxTokens").default_int(2048).help("the most tokens of facts to return; default 2048"),
            ])),
            ("search", keyed_verb("local memory only: a recall that shows why each hit ranked where it did (keyword rank and BM25, meaning rank and cosine, the fused score, the rerank score)", vec![
                Opt::string("query").required().help("what to ask the memory, in words: a question or topics"),
                Opt::int("limit").default_int(10).help("the most hits to show, at most 20; default 10"),
            ])),
        ])),
        ("cron", group("schedules: each firing queues a job", vec![
            ("add", keyed_verb("create or replace a schedule", vec![
                Opt::string("name").required(),
                Opt::string("schedule").required().help("crontab, Europe/Paris; several joined by ';'; weekday 0 or 7 = Sunday, 1 = Monday (POSIX)"),
                Opt::string("action").required().help("job type it queues"),
                Opt::string("args").default_str("{}").help("JSON object, merged into the job payload with the workspace key"),
            ])),
            ("list", keyed_verb("List the workspace's schedules with their next run, Vigie's included while Vigie is on.", vec![])),
            ("enable", keyed_verb("enable a schedule", vec![
                Opt::string("name").required(),
            ])),
            ("disable", keyed_verb("disable a schedule", vec![
                Opt::string("name").required(),
            ])),
            ("rm", keyed_verb("delete a schedule", vec![
                Opt::string("name").required(),
            ])),
            ("run", keyed_verb("queue the schedule's job now, outside its schedule", vec![
                Opt::string("name").required(),
            ])),
        ])),
        ("schedule", group("the user's schedules: each run dispatches a ticket. An agent's schedule starts paused until the user enables it in the panel", vec![
            ("list", keyed_verb("List the user's schedules: cron, role, model, prompt, state, next run and newest runs.\n\nA schedule with proposed_by set is an agent's proposal, paused until the user enables it in the Schedules page. System schedules (supervisor pass, backup…) are not listed.", vec![])),
            ("add", keyed_verb("Add a schedule that dispatches a ticket on a cron: a role, an optional model and repository, and the prompt each run asks.\n\nAn agent's schedule starts paused: the user enables it in the Schedules page, and until then it never runs. Read words into a cron first with the explain verb. Refused for a taken name, a bad cron or model, a repo that names no clone or several, a worker schedule with no repo in a workspace that names no repository, an empty prompt. Returns the schedule.", vec![
                Opt::string("title").required().help("one line of at most 80 characters, e.g. Summarise yesterday's merged PRs"),
                Opt::string("name").help("its id: lower-case letters, digits and '-', at most 40; default: from the title"),
                Opt::string("schedule").required().help("crontab, Europe/Paris, 5 fields, e.g. 0 9 * * 1-5"),
                Opt::string("profile").default_str("worker").help("the ticket role each run dispatches to: worker changes code through a pull request; documentalist writes reports and research; or a custom role of the workspace (`role_list`), e.g. generic: runs a task, no repository, no pull request"),
                Opt::string("model").help("provider/id each run starts on; default: the role's model"),
                Opt::string("repo").help("the clone each run's ticket works in, as dispatch --repo takes it: a path, owner/name, or a name under ~/code/{perso,work}; stored as the clone's path; default the workspace's repository (a worker schedule needs one)"),
                Opt::string("promptFile").required().help(format!("what each run's ticket asks, in Markdown{}", crate::cli::tools::FILE_HELP_SUFFIX)),
                Opt::flag("paused").help("add it paused (an agent's schedule always is)"),
            ])),
            ("edit", keyed_verb("Change a schedule: each option given replaces its value; the name stays.\n\nAn agent's edit pauses the schedule again until the user enables it in the Schedules page. An empty model goes back to the role's, an empty repo to the workspace's repository. Refused for a system schedule, and as add refuses its role and repository. Returns the schedule.", vec![
                Opt::string("name").required().help("the schedule's name"),
                Opt::string("title").help("one line of at most 80 characters"),
                Opt::string("schedule").help("crontab, Europe/Paris, 5 fields"),
                Opt::string("profile").help("worker, documentalist or a custom role of the workspace (`role_list`)"),
                Opt::string("model").help("provider/id; empty: the role's model"),
                Opt::string("repo").help("a path, owner/name, or a name under ~/code/{perso,work}; empty: the workspace's repository"),
                Opt::string("promptFile").help(format!("what each run's ticket asks, in Markdown{}", crate::cli::tools::FILE_HELP_SUFFIX)),
            ])),
            ("pause", keyed_verb("Pause a schedule: it does not run until resumed. Returns the schedule.", vec![
                Opt::string("name").required().help("the schedule's name"),
            ])),
            ("resume", keyed_verb("Resume a paused schedule. Refused to an agent while it is an agent's proposal: only the user enables it, in the Schedules page. Returns the schedule.", vec![
                Opt::string("name").required().help("the schedule's name"),
            ])),
            ("rm", keyed_verb("Remove a schedule and its run history. Refused for a system schedule. Returns {removed}.", vec![
                Opt::string("name").required().help("the schedule's name"),
            ])),
            ("run", keyed_verb("Run a schedule now, outside its cron: its ticket is dispatched as a timed run would. Refused while paused or waiting for the user. Returns {schedule, job}.", vec![
                Opt::string("name").required().help("the schedule's name"),
            ])),
            ("explain", keyed_verb("Read when a schedule runs from words (English or French: \"every weekday at 9am\", \"tous les lundis à 8h\") or a crontab: the cron, the same in words and its next five runs, Europe/Paris. Saves nothing. Returns {schedule, source, words, next}.", vec![
                Opt::string("text").required().help("when it runs, in words or as cron"),
            ])),
        ])),
        ("job", group("the job queue", vec![
            ("stats", db_verb("queued, pending, dead counts and the last error of each failing job", vec![])),
            ("dead", db_verb("dead jobs, newest first", vec![
                Opt::int("limit").default_int(20),
            ])),
            ("requeue", db_verb("put a dead job back on the queue", vec![
                Opt::string("id").required(),
            ])),
            ("untrack", db_verb("stop a queued or running process being counted against the processing queue, without killing it", vec![
                Opt::string("id").required(),
            ])),
            ("enqueue", keyed_verb("queue a job of --type with stdin's JSON payload (key added)", vec![
                Opt::string("type").required().choices(job_types()),
            ])),
        ])),
        ("backup", group(backup_help(env), vec![
            ("run", db_verb("back up now, in this shell (overlordd runs it hourly)", vec![])),
            ("list", db_verb("archives on the target, newest first", vec![])),
            ("status", db_verb("last run, last success, last failure", vec![])),
            ("restore", db_verb("decrypt and unpack an archive into an empty directory; touches nothing live", vec![
                Opt::string("source").flag_name("--from").required().help("archive path, local or host:/path"),
                Opt::string("to").required().help("directory to unpack into (absent or empty)"),
                Opt::string("identity").help("age identity file (default $SOPS_AGE_KEY_FILE, else sops' keys.txt)"),
            ])),
        ])),
        ("plugin", group("plugin: tools for plugin authors", vec![
            ("check", bare_verb("Check a plugin folder: plugin.json and its Overlord block against their schemas, every screen's entry a file in web/. Prints {dir, ok, name, version, state, errors: [{pointer, message}]}; exits 1 unless ok.", vec![
                Opt::positional("dir").help("plugin folder"),
            ])),
            ("lint", bare_verb("Lint a plugin folder: errors are what the sandbox, manifest or permissions refuse; style (colours, lengths, fonts, own CSS) is a warning only. Prints {ok, findings: [{severity, rule, file, line?, message, fix}]}; exits 1 on any error, never on a warning.", vec![
                Opt::positional("dir").help("plugin folder"),
            ])),
            ("screenshot", bare_verb("Render a plugin's screens to PNGs in a headless Chrome, as the dock frames them. Prints {dir, rendered, shots: [{screen, scheme, live, path, rendered}], errors}.", vec![
                Opt::positional("dir").help("plugin folder"),
                Opt::string("screen").help("one screen's id; default: all"),
                Opt::string("scheme").choices(["light", "dark", "both"]).default_str("light").help("colour scheme"),
                Opt::int("width").default_int(420).help("CSS pixels, 200 to 4000"),
                Opt::int("height").default_int(800).help("CSS pixels, 200 to 4000"),
                Opt::string("answers").help("a JSON file of operation name to the value its call answers, e.g. {\"tickets.list\": [...]}; default: every call answers empty"),
                Opt::flag("live").help("open each shot in the other scheme, then switch to --scheme live (a `theme` frame, as the dock sends on a theme switch); the PNG, named <screen>-<scheme>-live, shows whether the screen follows without a reload"),
            ])),
        ])),
        ("api", group("api: a session's read-only look at overlordd's API, for a live check after a deploy", vec![
            ("get", bare_verb("GET one of overlordd's reads as yourself (your client token: a session's reads the live-check list) and print it", vec![
                Opt::string("project").help("workspace key the read names; default: $OVERLORD_KEY, the workspace this session was started in"),
                Opt::positional("path").help("e.g. /api/snapshot or /sessions/<you>/transcript"),
            ])),
        ])),
        ("client", group("overlordd's clients: where this CLI reaches overlordd, and the token it proves itself with", vec![
            ("enroll", db_verb("on overlordd's host: a new token of the user's for one client, written with overlordd's URL to the client file (0600; ~/.config/overlord/client.json), never printed", vec![
                Opt::string("name").required().help("the client, e.g. its host name: names the token in the audit and the panel"),
                Opt::string("url").help("the URL that client reaches overlordd at; default OVERLORD_URL, else overlordd's loopback port"),
                Opt::string("file").help("where to write the client file; default ~/.config/overlord/client.json"),
            ])),
        ])),
        ("node", group("nodes: the machines that run sessions for this central (distributed Overlord)", vec![
            ("enroll", db_verb("Issue a one-time enrollment code for a node: valid 15 minutes, redeemed once by the node with the public key it generates. When it redeems, this central's Mimic hub mints the node its own instance key (named after the node's id), which only the node receives.\n\nA name still waiting for its node gets a new code in place of the earlier one; an enrolled name is refused until revoked. Main session only. Prints {node, code, expires_ts}: the code is the user's to type on the node.", vec![
                Opt::positional("name").help("the node's name, its host name: lowercase letters, digits and -, e.g. laptop-work-fpwffdbk"),
            ])),
            ("list", db_verb("List every node, revoked ones included: {id, name, state (pending, enrolled or revoked), mimic_instance (its Mimic hub instance; on a revoked node, one still to remove), issued_ts, code_expires_ts, enrolled_ts, revoked_ts, keys}. Main session only.", vec![])),
            ("revoke", db_verb("Revoke a node: its public keys are deleted, so its next connection is refused, a pending code stops redeeming, and its Mimic hub instance is removed, so its model key stops working. Main session only.\n\nThe name may enroll again under a new id. When Mimic cannot remove the instance, the node stays revoked and the same verb retries the removal. Prints {revoked, id, mimic_instance}.", vec![
                Opt::positional("name").help("the node's name as `node list` shows it"),
            ])),
            ("spawn", keyed_verb("Start a session on a node, then address it by name like any session. With a prompt, its first message once its agent is ready. Main session only.\n\nThe node must be online, as the node list shows. The session is recorded as a worker of the workspace, gets its home in its replica under the node's home and starts on the node's own omp with its session layer (its name, the workspace and a session token of its own; none of the central's other environment), so it runs under the Overlord extensions and the merge guard and its overlord MCP tools reach this central. Prints {session, node, replica, prompted}.", vec![
                Opt::positional("node").help("the node's name as `node list` shows it, e.g. laptop-work-fpwffdbk"),
                Opt::positional("session").help("the session's name, unique on this central"),
                Opt::string("replica").help("where it runs on the node, relative to the node's home; default folders/<session>"),
                Opt::string("model").help("its model, provider/id; default the node's omp default"),
                Opt::string("prompt").help("its first message, sent once its agent is ready (within 120 s)"),
            ])),
            ("send", db_verb("Send a session on a node a message: a prompt queued after its turn, or as a notice one of overlord's notices (the node's omp mesh, as overlord). Main session only. Prints {sent, node, reply_to}.\n\nA prompt is answered by message: when the node session's turn ends, its final assistant message arrives in your inbox as a `[node-reply]` message naming the session (cut at 16 KiB with a note of where to read the rest), once; you need not poll its chat. Without a calling session (a human's shell) and without `reply_to` no reply comes (`reply_to` is null). A notice starts no turn and has no reply. A restart of overlordd drops a reply still pending; one whose turn end was never seen is told as such.", vec![
                Opt::positional("session").help("the session's name, as `node sessions` lists it"),
                Opt::positional("text").help("the message to send, as the user would type it"),
                Opt::flag("notice").help("as a notice from overlord, not a user's prompt; no reply"),
                Opt::string("reply-to").help("send the reply to this session instead of the calling one"),
            ])),
            ("stop", keyed_verb("Stop a session on a node at its quiet point (its turn ended; killed after 60 s) and retire it: its session token stops proving it. Main session only. Prints {stopped, node}.", vec![
                Opt::positional("session").help("the session's name, as `node sessions` lists it"),
            ])),
            ("choose", db_verb("The user's choice for a session parked on a node: its node went silent (no load for 45 s) or was revoked. Main session only, on the user's word. Prints {session, node, choice, reason, waits_dropped}.\n\n`wait` (the default) keeps it parked until its node is back, where it resumes; refused for a revoked node. `fail` gives it up: it is no longer placed, the `node-online` cards of its tickets are cleared, and its child is stopped on its node once that node is back.", vec![
                Opt::positional("session").help("the session's name, as `node sessions` lists it (parked: non-null)"),
                Opt::string("choice").required().help("wait or fail"),
            ])),
            ("move", keyed_verb("Move a session between holders between turns: transcript copied, started there. Main only.", vec![
                Opt::positional("session").help("the session's name"),
                Opt::string("to").required().help("a node's name, or central"),
            ])),
            ("exec", db_verb("Run one command on a node now, with no session: as the node daemon's user (never root), no terminal, no password prompt. Main session only; audited without its output. Prints {node, exit_code, signal, timed_out, duration_ms, stdout, stdout_truncated, stderr, stderr_truncated, not_run}: each stream's first 256 KiB.\n\nThe guard of a session's own shell commands judges it on the central before it is sent: a command it refuses (a merge, a protected push, a password manager read) never runs, and not_run holds the guard's text.", vec![
                Opt::positional("node").help("the node's name, as `node list` lists it"),
                Opt::string("cmd").help("a shell command, run as /bin/sh -c; or give `argv`"),
                Opt::strings("argv").help("a program and its arguments, no shell; or give `cmd`"),
                Opt::string("cwd").help("an absolute directory on the node; default: its user's home"),
                Opt::int("timeout-s").default_int(60).help("seconds before its process group is stopped, 1 to 600"),
                Opt::string("stdin").help("text for its stdin"),
            ])),
            ("host-exec", keyed_verb("Run one command on macOS itself, as the Mac's user with their login environment (Homebrew, their SSH agent), outside its node's containers, through the Mac's vault node: brew, ssh with the user's keys, macOS files. `node_exec` runs inside a node's container instead. Main session only; audited without its output.\n\n`nodes.host-exec` sets how the Mac confirms: Touch ID on the exact argv each time (the default), one Touch ID for 30 minutes (`node_host_exec_lock` ends it), never, or off. Denied or unanswered in 120 s: refused. Prints {node, mode, window_until_ts, exit_code, timed_out, duration_ms, stdout, stdout_truncated, stderr, stderr_truncated, refused}, 128 KiB per stream; {node, mode, refused, detail} when nothing ran.", vec![
                Opt::positional("node").help("the Mac's vault node"),
                Opt::strings("argv").required().help("the program and its arguments, no shell; a shell line is /bin/zsh -c <line>"),
                Opt::string("cwd").help("an absolute directory on the Mac; default: home"),
                Opt::int("timeout-s").default_int(60).help("seconds it may run, 1 to 600, after the Mac's confirm"),
            ])),
            ("host-exec-lock", keyed_verb("End the Mac's 30-minute host-exec window now: the next `node_host_exec` asks Touch ID again. Main session only. Prints {node, locked}.", vec![
                Opt::positional("node").help("the Mac's vault node"),
            ])),
            ("sessions", db_verb("List the sessions placed on nodes: [{session, node, running, status (working, idle, blocked), pid, file, cwd, parked}], as their nodes report them; `parked` is null, or {since, reason (silent, revoked), choice (wait, fail), events_through} once the node went silent or was revoked. Main session only.", vec![])),
            ("ask-approval", keyed_verb("Ask the user to let this session change the machine it runs on: install something, run a `sudo`, anything outside the replica. The session must run on a node; its request becomes a card in the user's chat on the central, showing the exact command and the why, and nothing runs before they approve it.\n\nApproved, the command runs on the node in the session's directory, once, with no stdin; a `sudo` in it asks for the password in the node's own dialog, and a cancelled dialog runs nothing. The result (its exit code and the end of its output) reaches the session as a notice, as does a denial. Prints {node, command_sha256}.", vec![
                Opt::string("command").required().help("the exact command line the user approves and the node runs, as one shell command (`sh -c`), e.g. `sh -c 'apt-get install -y jq'`"),
                Opt::string("why").required().help("why it is needed, in one sentence the card shows, e.g. the task's build needs jq and brew has no formula for it"),
                Opt::string("scriptSha256").help("the digest of a script the command fetches and runs (64 lowercase hex digits), when it does; the user sees it as the session's own claim"),
            ])),

            ("join", bare_verb("On the machine that becomes a node: enroll it with a central, from the one-time code `node enroll` printed there. Generates the node's Ed25519 key pair, redeems the code with its public key at <central>/node/v1/enroll, and writes the node's identity (its id, the central, the key, the central's Mimic hub) to the state dir, 0600, and the node's Mimic hub key to <state>/mimic-key, 0600; the private key never leaves it. Then writes the node's models.yml from that hub, so its omp calls models there alone, and `overlord daemon --node <central>` runs the node. Prints {node, central, identity, mimic, models, run}.", vec![
                Opt::positional("central").help("the central's URL, as this machine reaches it: https://… (http://… only for a central on this machine's loopback)"),
                Opt::positional("code").help("the one-time code `overlord node enroll <name>` printed on the central (15 minutes, single use)"),
            ])),
        ])),
        ("credential", group("credentials from the user's password manager, through the open window of its vault (1Password, Bitwarden; unlock_vault opens it)", vec![
            ("search", keyed_verb("Find items by title through every open window of a vault your role uses (unlock_vault opens one): their fields' refs, never a value; items on the vault node's blacklist are left out. Prints {windows, items: [{provider, vault, item, id, fields: [{label, type, ref}]}]}.", vec![
                Opt::positional("query").help("words of the item's title"),
            ])),
            ("run", keyed_verb("Run one command with credentials filled from refs into env, files or stdin, never into the command, read through the open window of their vault (unlock_vault opens one); values in its output read [secret].\n\nIt runs on the central: a session placed on a node gives the whole script in the command or a `file` (none of its own files are there). Prints {exit_code, signal, timed_out, stdout, stderr, stdout_truncated, stderr_truncated}, 1 MiB per stream.", vec![
                Opt::string("command").required().help("run by /bin/bash -c; it reads the values from env, files or stdin"),
                Opt::strings("env").help("NAME=<template>, e.g. GH_TOKEN=op://Private/GitHub/token or AUTH=Bearer {{op://Private/API/token}}"),
                Opt::strings("file").help("NAME=<template>: filled into a temporary file whose path is $NAME, removed after"),
                Opt::string("stdin").help("a template fed to stdin, e.g. {{bw://<id>/password}}"),
                Opt::string("cwd").help("an absolute directory on the central; default: the session's worktree, or for a session placed on a node the directory the central keeps for it"),
                Opt::int("timeout").default_int(300).help("seconds, 1 to 540"),
            ])),
            ("get", keyed_verb("Give your session a credential through the open window of its vault (unlock_vault opens one): your bash tool reads it as the placeholder printed, filled only inside bash commands until the window closes, never shown. Prints {ref, placeholder, until_ts}.", vec![
                Opt::positional("ref").help("op://Vault/Item/field or bw://<id>/<field>, as search_credential prints it"),
            ])),
            ("capture", keyed_verb("Hold a value your script read (a page field in your browser) for create_credential, without it reaching you. Prints {handle, source, expires_ts}.\n\nCall it from an eval cell, the value in a variable: `const v = await tab.evaluate(() => document.querySelector(\"#id\").value); print((await overlord.capture_secret({source: \"…\", value: v})).handle)`. Never print the value. Held 15 minutes, for you alone, masked in every output.", vec![
                Opt::string("source").required().help("where the value came from, e.g. \"Google Cloud console, OAuth client secret\""),
                Opt::string("valueFile").required().help(format!("the value, from a script's variable, never typed{}", crate::cli::tools::FILE_HELP_SUFFIX)),
            ])),
            ("create", keyed_verb("Create ONE new item in the user's password manager through its open window (unlock_vault): the user approves it on the Mac with Touch ID. Never an update or a delete. Prints {provider, vault, title, id, node, fields: [{label, type, ref}]}.\n\nThe approval shows the vault, title, field labels and who asks, never a value. Refused `exists` when the vault holds that title, `denied` when the user says no. Tagged created-by-overlord and your tickets. 1Password only.", vec![
                Opt::string("vault").required().help("the vault, by name or id, e.g. Private"),
                Opt::string("title").required().help("the item's title, new in that vault"),
                Opt::string("category").default_str("api_credential").choices(["api_credential", "password", "login", "secure_note", "server", "database"]).help("the kind of item"),
                Opt::strings("field").required().help("<label>=<type>:<source> (1 to 8): type concealed|text|url|email; source a capture_secret handle (cap_…) or paste (the user pastes it on the Mac), never a value"),
                Opt::strings("tag").help("an extra tag (at most 8, no comma)"),
                Opt::string("provider").default_str("1password").choices(["1password", "bitwarden"]).help("the password manager"),
            ])),
        ])),
        ("vault", group("the unlock window of the user's password manager: one per provider, opened on a node with Touch ID (or from the user's phone over SSH), read through by get_credential, search_credential and with_credentials until it closes", vec![
            ("unlock", keyed_verb("Open the window of a vault: Touch ID on a node, its password sheet when Touch ID cannot run. A window open already is returned at once. Prints {provider, node, via, until_ts}; a refusal starts with its code (no_node, cancelled, timed_out, unavailable, role_denied, node_too_old, rekey, sign_in_failed).", vec![
                Opt::string("vault").required().choices(["1password", "bitwarden"]).help("the password manager"),
                Opt::int("duration-s").default_int(3600).help("seconds the window stays open, 1800 to 21600"),
                Opt::string("reason").required().help("why, short and plain, e.g. \"AWS admin for the sesame rollout\": shown on the node (1 to 200)"),
            ])),
            ("lock", keyed_verb("Close the window of a vault now: every credential it gave a session is taken back. The main session or the user. Prints {provider, node, locked}.", vec![
                Opt::string("vault").required().choices(["1password", "bitwarden"]).help("the password manager"),
            ])),
        ])),
        ("config", group("settings: every runtime setting, and how each one changes", vec![
            ("get", keyed_verb("Read every runtime setting: its id, value, where it lives, whether a change applies live or at restart, and the verb that changes it; secrets read null.", vec![])),
            ("set", keyed_verb(&format!("Change one runtime setting that no dedicated verb covers, by its id from `config_get`.\n\nMain session only for {}; a setting a dedicated verb changes is refused naming that verb, and a secret setting is refused unless the main session sets one of the secrets overlord reads itself with the user's authorization (`overlord secret authorize`, one per change, 15 minutes between changes); the user sets any other from a shell. A change to a row under {} waits for the user's click in the panel: call it, and ask no `question` beside it. Returns the setting, never its value.", main_only_list(), user_decides_list()), vec![
                Opt::string("id").required().help("the setting's id as `config_get` lists it, e.g. capacity.scale-in, or guard.rule.<rule> (on|off) for one guard rule's switch"),
                Opt::string("value").help("the new value; empty clears a free-text one"),
                Opt::flag("stdin").help("read the value from stdin instead (a secret setting)"),
            ])),
            ("unset", keyed_verb(&format!("give a setting its default back (the row's `default`); main session only as for set: {}; on one of the secrets overlord reads itself, it clears the secret, under the same authorization and cooldown as set", main_only_list()), vec![
                Opt::string("id").required().help("the setting's id as `config get` lists it"),
            ])),
            ("models", keyed_verb("the catalog's models (what each provider of models.yml serves), sorted, as the settings page's model picker lists them", vec![])),
        ])),
        ("secret", quiet_group("secret: the host's secrets, sealed in overlord.db; only get and env print a value, and only to a pipe", vec![
            ("list", db_verb("the key, and every stored or referenced secret: hint, set / rotated / by / last read, consumers; never a value", vec![
                Opt::flag("json").help("print JSON"),
            ])),
            ("set", db_verb("read the value on stdin (one trailing newline stripped; from a terminal, prompted without echo), seal it and store it; never in argv", vec![
                Opt::string("scope").required().choices(["perso", "work"]).help("perso or work: the list a ${VAR} comes from"),
                Opt::positional("name").help("the secret's name: A-Z, 0-9 and _; the value is read from stdin (one trailing newline stripped; from a terminal, prompted without echo), never from argv"),
            ])),
            ("get", bare_verb("the value on stdout, no trailing newline; refused to a terminal (exit 2); exit 1 when not set", vec![
                Opt::string("scope").required().choices(["perso", "work"]).help("perso or work: the list a ${VAR} comes from"),
                Opt::positional("name").help("the secret's name: A-Z, 0-9 and _"),
            ])),
            ("env", bare_verb("one `export NAME='…'` line per secret, for eval; refused to a terminal (exit 2); exit 1 when one is not set", vec![
                Opt::string("scope").required().choices(["perso", "work"]).help("perso or work: the list a ${VAR} comes from"),
                Opt::strings("env").flag_name("--env").help("a secret to export; repeat for more"),
                Opt::flag("all").help("every secret of the scope"),
            ])),
            ("rm", db_verb("delete a secret; its history stays", vec![
                Opt::string("scope").required().choices(["perso", "work"]).help("perso or work: the list a ${VAR} comes from"),
                Opt::positional("name").help("the secret's name: A-Z, 0-9 and _"),
            ])),
            ("import", db_verb("bring a sops file in (sops -d through a pipe): per key added / unchanged / differs / unreadable / skipped; a stored value is kept unless --overwrite", vec![
                Opt::string("scope").required().choices(["perso", "work"]).help("perso or work: the list a ${VAR} comes from"),
                Opt::positional("file").help("the sops file"),
                Opt::flag("overwrite").help("replace a differing or unreadable stored value"),
            ])),
            ("history", db_verb("the journal, newest first: import / set / rotate / delete, when, by whom, the hint after; never a value", vec![
                Opt::string("scope").choices(["perso", "work"]).help("perso or work"),
                Opt::positional("name").optional().help("the secret's name: A-Z, 0-9 and _"),
                Opt::flag("json").help("print JSON"),
            ])),
            ("authorize", db_verb("let the main session make ONE change to one of the secrets overlord reads itself, through `config set` (or with --clear, `config unset`) of its `secret.<scope>.<NAME>` row; the change spends it, it lapses after 30 minutes, and changes made that way wait 15 minutes between them", vec![
                Opt::string("scope").required().choices(["perso", "work"]).help("perso or work: the list a ${VAR} comes from"),
                Opt::positional("name").help("the secret's name: one overlord reads itself (`secret list`)"),
                Opt::flag("clear").help("authorize clearing it instead of setting it"),
            ])),
            ("audit", db_verb("every change the main session made or tried through `config set|unset`, newest first: when, which secret, applied or refused and why, who authorized it; never a value", vec![
                Opt::flag("json").help("print JSON"),
            ])),
        ])),
        ("role", group("db: the workspace's roles: the built-in profiles and the custom ticket roles the main session makes at runtime", vec![
            ("list", keyed_verb("List the roles: the built-in profiles (lead, worker, documentalist, orchestrator; their shape is fixed) and this workspace's custom ticket roles, each with what it is for. A dispatch's or a schedule's `profile` names a ticket role: worker, documentalist or a custom one.", vec![])),
            ("show", keyed_verb("Read one role: a built-in's description, or a custom role's whole row (placement, tool groups, vault providers, model, prompt).", vec![
                Opt::string("name").required().help("the role's name, as `role_list` shows it"),
            ])),
            ("set", keyed_verb("Create or replace a custom ticket role of this workspace; every session running it is rebriefed.\n\nThe main session (on the user's approval in the panel) or the user. A role picks among the shapes overlord enforces: placement `scratch` (its own directory, no repository, no branch, worktree, merge slot or review; the guard refuses it every commit, push, pull request and merge) or `worktree` (a branch delivered through a pull request, as a worker); its tool groups beyond the ticket verbs (`memory`, `lens`); which vault providers it uses. The hard limits hold for every role: no session merges, a push to a protected branch stays refused. Refused for a built-in's name, a bad name, description or prompt, and a placement change while a session runs the role.", vec![
                Opt::string("name").required().help("lowercase letters, digits and '-', a letter first, at most 32, e.g. generic"),
                Opt::string("description").required().help("one line: what the role is for, shown in the dispatch help and the Schedules picker, e.g. runs a task: no repository, no pull request"),
                Opt::string("placement").required().choices(["scratch", "worktree"]).help("scratch: its own directory, nothing committed, pushed or merged; worktree: a branch delivered through a pull request"),
                Opt::strings("tools").help("tool groups beyond the ticket verbs, one per value: memory (memory_recall, memory_retain), lens (lens_set, lens_remove); default none"),
                Opt::strings("vault").help("the vault providers its sessions use (unlock_vault, search_credential, get_credential, with_credentials): 1password, bitwarden, both comma-separated, or none; default none"),
                Opt::string("icon").help("one emoji its sessions' homes show; default the stored one, else 🧩"),
                Opt::string("model").help("provider/id its sessions start on; default its placement's built-in's model"),
                Opt::string("prompt").required().help("its role prompt, read as the brief after the common prompt and its placement's shared parts: a template, prose, no <rule> tags"),
            ])),
            ("remove", keyed_verb("Remove a custom role of this workspace.\n\nThe main session (on the user's approval in the panel) or the user. Refused for a built-in, and while a live session runs the role or a schedule dispatches to it.", vec![
                Opt::string("name").required().help("the custom role's name"),
            ])),
        ])),
        ("project", group("db: the workspace's projects, each a grouping of tickets across repositories (a ticket's own project is `dispatch --project-key` or `subject set-project`)", vec![
            ("list", keyed_verb("List the projects, open first: key, title, open tickets, repositories, closed.", vec![])),
            ("rename", keyed_verb("Retitle a project; its key stays. The main session or the user. Returns the project.", vec![
                Opt::string("projectKey").required().help("the project's key, as `project_list` shows it"),
                Opt::string("title").required().help("its new title, e.g. Tasks graph"),
            ])),
            ("close", keyed_verb("Close a project for good: its tickets keep it, and no new ticket can join it. The main session or the user. Returns the project.", vec![
                Opt::string("projectKey").required().help("the project's key, as `project_list` shows it"),
            ])),
        ])),
        ("rule", group("db: the session rules, and the main session's amendments", vec![
            ("list", keyed_verb("List every session rule of the brief: its id, its file, whether this workspace amended or added it, and whether the repo's text moved under an amendment.", vec![])),
            ("show", keyed_verb("Read one session rule's text as a session reads it, rendered: this workspace's amendment, else the repo's.\n\nWith `raw`, the template as written, placeholders and `{% if %}` tags kept: the text `rule_set` takes.", vec![
                Opt::string("id").required().help(RULE_ID),
                Opt::flag("raw").help("return the template as written, placeholders and {% if %} tags kept"),
            ])),
            ("set", keyed_verb("Replace one session rule's text for this workspace, or with `new` add a rule the repo lacks before the brief's last rule; every session's brief is rewritten and re-sent.\n\nThe main session or the user (Settings → Roles). Refused for an id that is no rule (unless `new`), `new` on an id the repo has, empty text, text carrying `<rule>` tags, and a template naming a placeholder the brief does not fill.", vec![
                Opt::string("id").required().help("the rule to replace, as `rule_list` shows it; with `new`, the id of the one to add: lowercase words, dots for a role's rules"),
                Opt::string("text").required().help("the rule's body as a template, with no <rule> tags"),
                Opt::flag("new").help("add a rule the repo lacks, before the brief's last rule"),
            ])),
            ("clear", keyed_verb("Drop this workspace's amendment of a session rule, so the repo's text shows again; every session's brief is rewritten.\n\nThe main session or the user (Settings → Roles). Returns whether there was an amendment.", vec![
                Opt::string("id").required().help(RULE_ID),
            ])),
        ])),
        ("prompt", group("db: the default system prompts overlord ships, and the user's overrides of them (Settings → Roles for the prompts a role reads, its Task prompts and Voice for the others)", vec![
            ("list", keyed_verb("every prompt: whether it runs its shipped default or an override, whether the default changed under an override, and where a change reaches", vec![])),
            ("show", keyed_verb("the text that runs for one prompt, as written (placeholders kept): the user's override, else the shipped default", vec![
                Opt::string("id").required().help("the prompt (`overlord prompt list`)"),
                Opt::flag("default").help("the shipped default, whatever is overridden"),
            ])),
            ("set", keyed_verb("User only: override one prompt with this text; a brief's change rewrites every session's brief", vec![
                Opt::string("id").required().help("the prompt (`overlord prompt list`)"),
                Opt::string("text").help("the new text"),
                Opt::flag("stdin").help("read the new text from stdin instead of --text"),
            ])),
            ("unset", keyed_verb("User only: revert one prompt, its shipped default running again", vec![
                Opt::string("id").required().help("the prompt (`overlord prompt list`)"),
            ])),
        ])),
        ("brief", keyed_verb("your prompt as overlordd last wrote it (the common prompt, the merge procedure when you read it, then your brief): re-read it when a notice says it changed", vec![
            Opt::string("session").help("User only: the session whose brief to print (a session prints its own)"),
        ])),
        ("voice", keyed_verb("How to speak for the user: fixed rules for acting on someone's behalf, then the user's own voice text. The text is Settings → Roles → Voice, a neutral default until they write one, read again on every call.\n\nCall it before any message to the outside world in the user's name (chat, e-mail, a comment or review posted as them, a reply draft) and follow its output. Not for messages to other sessions, notes, commits or pull request text.", vec![])),
        ("whoami", keyed_verb("the session this caller runs as, its profile and whether it is the main session (what the merge guard asks)", vec![])),
        ("notify", db_verb("send one ntfy push to the user (scout.json ntfy); exit 1 unless sent", vec![
            Opt::string("title").required().help("the push notification's title, one short line"),
            Opt::string("message").required().help("the push notification's text"),
        ])),
        ("notify-sync", db_verb("fold the user's 👍/👎 verdicts from the ntfy topic into the notification log, as overlordd does every 5 min", vec![])),
    ])
}
