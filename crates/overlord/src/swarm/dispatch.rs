//! Send a `[slug]` ticket to a session and record it.
//!
//! One session per ticket: a dispatch with no `--to` spawns a fresh worker session for the ticket, and `--to` names
//! only a session that holds no open ticket. A ticket is never queued behind another on a session. The ticket records
//! the dispatch body as its own; `--follows` appends the handoff of the ticket it follows (`swarm::handoff`).

use std::path::Path;
use std::sync::Mutex;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::github::{origin_repo_of, repo_name};
use overlord_core::json::{repr, slice_utf16};
use overlord_core::placement::PlacementInputs;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use serde_json::{Map, Value, json};

use super::Swarm;
use super::brief_notice::{Notice, brief_notice, notice_delivered};
use super::follow_overlap::{Continuation, continuation, tell_predecessor, warning};
use super::fresh::{between_tickets, fresh_for_ticket};
use super::handoff::handoff;
use super::panes::session_dir;
use super::repo::{clone_of, workspace_repo};
use super::sessions_life::{TicketPlacing, retire, spawn_ticket_session};
use super::spawn::NodePlace;
use super::start::{clear_starting, mark_starting, set_pending, start_prompt, undelivered};
use super::worktree::{Worktree, discard_worktree, ticket_worktree};
use crate::locks::lock;
use crate::merge::policy::gh_account;
use crate::profile::Profile;
use crate::session_files::session::SessionModel;
use crate::store::projects::{ProjectPick, check_pick, project_of_ticket};
use crate::store::sessions::{require_live, session_load};
use crate::store::tickets::{NewTicket, Ticket, add_with, record_placement};
use crate::store::workspaces::read_workspace;

/// How much of a dispatched brief's body, in UTF-16 units, the memory context query reads beside its title.
const BRIEF_EXCERPT_UTF16: usize = 500;

/// What a dispatch sends.
#[derive(Debug, Clone, Copy)]
pub struct Dispatch<'a> {
    /// A session holding no open ticket to start it on; none spawns a fresh one.
    pub to: Option<&'a str>,
    pub slug: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    /// The clone the ticket works in (`clone_of`); none, the workspace's repository.
    pub repo: Option<&'a str>,
    /// Todos the ticket carries (ids or unique prefixes), linked once it is recorded.
    pub todos: &'a [String],
    /// The session dispatching (the main session); none from the user's shell or the panel.
    pub opened_by: Option<&'a str>,
    /// The ticket this one follows: its handoff rides at the end of the start prompt, and the ticket records it.
    pub follows: Option<&'a str>,
    /// The ticket's project (`store::projects`); none inherits the open project of the ticket it `follows`, if any.
    pub project: Option<ProjectPick<'a>>,
    /// The profile of the session that works it: the worker (the default) delivers through a pull request; the
    /// documentalist produces an artifact and has no worktree, branch or pull request.
    pub profile: Profile,
    /// The custom role the ticket is for (`crate::roles`), run on `profile`, its placement's built-in; none for a
    /// built-in's ticket.
    pub custom: Option<&'a crate::roles::CustomRole>,
    /// The model the session this dispatch spawns runs on (no `to`); none, the custom role's, else the workspace's.
    pub model: Option<&'a str>,
    /// Where the session this dispatch spawns runs (no `to`): what placement reads, and what the ticket records.
    pub placement: &'a PlacementInputs,
}

/// The dispatch line naming the `gh` account that sees the ticket's repository; empty when no account is known.
/// The db is locked only once the clone's origin is read, never across that `git` call.
fn gh_line(db: &Mutex<Db>, exec: &dyn Exec, key: &str, clone: &str) -> Result<String, Error> {
    let Some(github) = origin_repo_of(exec, Path::new(clone)) else {
        return Ok(String::new());
    };
    let repo = repo_name(&github);
    let Some(account) = gh_account(&lock(db), key, &repo)? else {
        return Ok(String::new());
    };
    // The account switch is named, never run: the line forbids it.
    let switch = ["gh", "auth", "switch"].join(" ");
    Ok(format!(
        "`gh` on `{repo}` runs as {account}: start every `gh` call there with `GH_TOKEN=$(gh auth token -u {account})`, and never `{switch}`.\n\n"
    ))
}

/// Every refusal a dispatch can meet before anything is sent, spawned or created: its slug and its clone once checked;
/// returns the clone. A caller that pays for something before its dispatch (a catalog read) checks here first. The
/// todo ids are Vigie's: [`resolved_todos`] checks them.
pub fn validate_dispatch(
    s: &Swarm,
    exec: &dyn Exec,
    key: &str,
    d: &Dispatch<'_>,
) -> Result<String, Error> {
    if d.to.is_some() && !d.placement.is_empty() {
        return Err(Error::refused(
            "--on, --estimate-minutes, --durable and --needs place the fresh session a dispatch spawns: dispatch with no --to",
        ));
    }
    let cwd = {
        let db = s.db();
        let exists: Option<i64> = db
            .conn()
            .query_row(
                "SELECT 1 AS one FROM subjects WHERE workspace=? AND slug=?",
                [key, d.slug],
                |r| r.get(0),
            )
            .optional()?;
        if exists.is_some() {
            return Err(Error::refused(format!(
                "subject {} already exists in workspace {}: pick another slug",
                repr(d.slug),
                repr(key)
            )));
        }
        if let Some(pick) = d.project {
            check_pick(&db, key, pick)?;
        }
        read_workspace(&db, key)?.cwd
    };
    ticket_repo(exec, &s.env, key, cwd.as_deref(), d.repo, d.profile)
}

/// The clone a ticket of `profile` works in: `given` (`clone_of`: a path, `owner/name` or a name), else the repository
/// the workspace's directory `cwd` is. A worker's repo that resolves to no clone, or to several, or none at all, is
/// refused. A profile that does not deliver needs none: it only reads the one it is given, or the workspace's; empty
/// when neither names one. Schedules check theirs here too (`cron::user`), so a bad repo is refused when the schedule
/// is written, in the words a dispatch uses.
pub fn ticket_repo(
    exec: &dyn Exec,
    env: &overlord_core::Env,
    key: &str,
    cwd: Option<&str>,
    given: Option<&str>,
    profile: Profile,
) -> Result<String, Error> {
    let repo = match given {
        None => workspace_repo(exec, cwd),
        Some(given) => Some(clone_of(exec, env, given)?),
    };
    if !profile.delivers() {
        return Ok(repo.unwrap_or_default());
    }
    repo.ok_or_else(|| {
        Error::refused(format!(
            "workspace {key} names no repository: pass --repo <path|owner/name|name> for the clone this ticket works in"
        ))
    })
}

/// The ids Vigie holds `given` (ids or unique prefixes, old ids too) under, each asked of `GET /v1/todos/{id}` and
/// listed once: an unknown one refuses the dispatch before anything is sent, and so do todo ids while Vigie is off.
async fn resolved_todos(s: &Swarm, key: &str, given: &[String]) -> Result<Vec<String>, Error> {
    let mut ids: Vec<String> = Vec::new();
    for id in given {
        let todo = crate::vigie::verbs::todo(
            &s.env,
            &crate::vigie::client::Caller::Service,
            key,
            crate::vigie::verbs::bare_todo(id),
        )
        .await
        .map_err(|e| match e {
            Error::NotFound(message) => Error::refused(message),
            other => other,
        })?;
        let found = todo
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::internal("Vigie's to-do carries no id"))?;
        if !ids.iter().any(|known| known == found) {
            ids.push(found.to_owned());
        }
    }
    Ok(ids)
}

/// Where a documentalist's ticket runs: the session's own scratch directory under overlord's state, no branch and no
/// worktree. `repo` (empty when none) is the clone it may read in place.
fn scratch_place(s: &Swarm, to: &str, repo: &str) -> Result<Worktree, Error> {
    Ok(Worktree {
        base: String::new(),
        branch: String::new(),
        path: session_dir(to, s.state_dir()?.path())?
            .to_string_lossy()
            .into_owned(),
        repo: repo.to_owned(),
    })
}

/// Whether `worktree` is a scratch directory ([`scratch_place`]): it has no branch.
fn is_scratch(worktree: &Worktree) -> bool {
    worktree.branch.is_empty()
}

/// Remove a worker's worktree and branch; a scratch directory is the session's own and stays.
fn discard(exec: &dyn Exec, worktree: &Worktree) {
    if !is_scratch(worktree) {
        discard_worktree(exec, worktree);
    }
}

/// The prompt's head: a rewritten brief's notice (the rules before the work they govern), then the directory the
/// session runs in once the ticket starts: on a node, its replica under the node's home.
fn compose_head(
    s: &Swarm,
    exec: &dyn Exec,
    key: &str,
    worktree: &Worktree,
    on_node: Option<&NodePlace>,
    notice: &str,
) -> Result<String, Error> {
    let directory = on_node.map_or_else(
        || format!("`{}`", worktree.path),
        |on| {
            format!(
                "`{}` under the home of node `{}`, your working directory",
                on.replica, on.node
            )
        },
    );
    if is_scratch(worktree) {
        let reads = if worktree.repo.is_empty() {
            String::new()
        } else {
            format!(" The repository to read is `{}`.", worktree.repo)
        };
        return Ok(format!(
            "{notice}Your directory: {directory}, a scratch directory of your own: no repository, no branch, no worktree. Read repositories in place, read only; write your drafts here.{reads} Nothing in this ticket is committed, pushed or merged.\n\n"
        ));
    }
    let base = Path::new(&worktree.repo)
        .file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned());
    let replica_of = if on_node.is_some() {
        format!(
            ", the replica of the central's worktree `{}`",
            worktree.path
        )
    } else {
        String::new()
    };
    Ok(format!(
        "{notice}Your directory: {directory}{replica_of} (repository `{base}`, branch {}). Your session runs in it once this ticket starts. Never touch `{}`, the shared checkout: nobody edits it.\n\n{}",
        worktree.branch,
        worktree.repo,
        gh_line(&s.db, exec, key, &worktree.repo)?
    ))
}

/// Whether a `move_session` error proves the session did not move: refused before `/move` was sent (not running, a
/// form held, mid-turn), or after its cwd was read back elsewhere. Any other error (a timeout, a dropped link) leaves
/// the move unknown.
fn surely_unmoved(e: &Error) -> bool {
    let m = e.message();
    ["is not running", "holds a form", "mid-turn", "did not take"]
        .iter()
        .any(|w| m.contains(w))
}

/// Take `to` home, out of a worktree it may run in: whether it went, so the worktree can go.
async fn go_home(s: &Swarm, to: &str, pane: &str, worktree: &str) -> bool {
    let moved = match s.state_dir().and_then(|d| session_dir(to, d.path())) {
        Ok(home) => s.host.move_session(pane, &home.to_string_lossy()).await,
        Err(e) => Err(e),
    };
    match moved {
        Ok(_) => true,
        Err(e) => {
            tracing::info!("dispatch: {to} may stay in {worktree}: {}", e.message());
            false
        }
    }
}

/// Whether `to` can start a ticket now: it runs, is idle, and holds no other open ticket.
async fn ready_now(s: &Swarm, key: &str, to: &str, pane: &str, slug: &str) -> bool {
    if !between_tickets(&s.db(), key, to, slug).unwrap_or(false) {
        return false;
    }
    matches!(
        s.host.status(pane).await,
        Ok(Some(p)) if p.status.as_deref() == Some("idle")
    )
}

/// Send a ticket to a session and record it. The worktree first; then the session: `--to`'s, which must hold no other
/// open ticket, else a freshly spawned one. When the session can start the ticket now, it is moved into that worktree
/// and prompted with its [`start_prompt`]. When it
/// cannot yet (a spawned session still booting), the ticket's text waits in the ticket (`swarm::start`) and the
/// supervisor's pass starts it. The session is marked starting (`swarm::start::mark_starting`) from before the move
/// until the prompt was tried or the text stored, and on every error. A failed move or context leaves no worktree, and
/// no session this dispatch spawned.
pub async fn dispatch(
    s: &Swarm,
    exec: &dyn Exec,
    key: &str,
    d: &Dispatch<'_>,
) -> Result<Value, Error> {
    dispatch_with_model(s, exec, key, d, None).await
}

pub(crate) async fn dispatch_with_model(
    s: &Swarm,
    exec: &dyn Exec,
    key: &str,
    d: &Dispatch<'_>,
    model: Option<&SessionModel>,
) -> Result<Value, Error> {
    let repo = validate_dispatch(s, exec, key, d)?;
    let todos = if d.todos.is_empty() {
        Vec::new()
    } else {
        crate::vigie::config::require_enabled(&s.env)?;
        resolved_todos(s, key, d.todos).await?
    };
    if let Some(to) = d.to {
        let db = s.db();
        let held = session_load(&db, key, to, s.now())?
            .session
            .profile
            .unwrap_or(Profile::Worker);
        let held_role = crate::roles::session_role_name(&db, key, to)?;
        let wanted_role = d.custom.map(|c| c.name.as_str());
        if held != d.profile || held_role.as_deref() != wanted_role {
            return Err(Error::refused(format!(
                "{to} is a {} session and this ticket is for a {} one: dispatch with no --to for a fresh session",
                held_role.as_deref().unwrap_or(held.name()),
                wanted_role.unwrap_or(d.profile.name())
            )));
        }
        require_live(&db, key, to)?;
        if !between_tickets(&db, key, to, d.slug)? {
            return Err(Error::refused(format!(
                "{to} holds another open ticket: a session holds one ticket. Dispatch with no --to for a fresh session"
            )));
        }
    }
    let handoff = match d.follows {
        Some(follows) => handoff(&s.db(), key, follows, s.now())?,
        None => String::new(),
    };
    let continuation = match d.follows {
        Some(follows) => Some(continuation(&s.db(), key, follows, d.body)?),
        None => None,
    };
    let job = Job {
        s,
        exec,
        key,
        d,
        model,
        todos: &todos,
        handoff: &handoff,
    };
    let mut out = dispatch_assigned(job, &repo).await?;
    if let (Some(follows), Some(continuation)) = (d.follows, continuation) {
        answer_continuation(s, d.slug, follows, &continuation, &mut out).await;
    }
    Ok(out)
}

/// A dispatch that follows a ticket: its answer gains `overlaps` (empty when none) and, when some, a `warning`; the
/// predecessor's session, when it is open and has one, is told once that this ticket follows it. A notice that cannot
/// be delivered is logged: the ticket already started.
async fn answer_continuation(
    s: &Swarm,
    slug: &str,
    follows: &str,
    continuation: &Continuation,
    out: &mut Value,
) {
    if let Some(session) = &continuation.session
        && let Err(e) = tell_predecessor(
            s.notify.as_ref(),
            session,
            follows,
            slug,
            &continuation.overlaps,
        )
        .await
    {
        tracing::info!("dispatch {slug}: {session} not told: {}", e.message());
    }
    out["overlaps"] = json!(continuation.overlaps);
    if let Some(warning) = warning(follows, &continuation.overlaps) {
        out["warning"] = warning.into();
    }
}

/// One dispatch under way: the swarm, the runner and the workspace, what is sent, and what rides with it.
#[derive(Clone, Copy)]
struct Job<'j> {
    s: &'j Swarm,
    exec: &'j dyn Exec,
    key: &'j str,
    d: &'j Dispatch<'j>,
    model: Option<&'j SessionModel>,
    /// The Vigie todos the ticket links ([`resolved_todos`]).
    todos: &'j [String],
    /// The handoff of the ticket it follows, at the end of the start prompt.
    handoff: &'j str,
}

/// A dispatch from its worktree on; `repo` is the clone it works in.
async fn dispatch_assigned(job: Job<'_>, repo: &str) -> Result<Value, Error> {
    let Job {
        s, exec, key, d, ..
    } = job;
    // A worker's worktree first, then the prompt: a body naming a directory that does not exist yet would send a
    // session nowhere. A documentalist has none: it works in its own scratch directory, and reads the repository in
    // place.
    let worktree = if d.profile.delivers() {
        Some(ticket_worktree(
            exec,
            &s.env,
            repo,
            d.slug,
            d.repo.is_some(),
        )?)
    } else {
        None
    };
    // On a node, the ticket's directory is the replica of the same relative path under the node's home (README
    // section 6): `worktrees/<slug>` for a worker, `folders/<slug>` for a documentalist's scratch directory.
    let replica = if d.profile.delivers() {
        format!("worktrees/{}", d.slug)
    } else {
        format!("folders/{}", d.slug)
    };
    let (to, spawned, on_node) = session_for(job, worktree.as_ref(), &replica).await?;
    let worktree = match worktree {
        Some(worktree) => worktree,
        None => scratch_place(s, &to, repo)?,
    };
    let placed = Placed {
        worktree: &worktree,
        on_node: on_node.as_ref(),
    };
    let out = dispatch_to(job, &to, placed).await;
    if out.is_err() && spawned {
        // Nothing was sent to it: the session this dispatch spawned ends with it.
        if let Err(e) = retire(s, key, &to).await {
            tracing::info!("dispatch {key} {}: {to} stays: {}", d.slug, e.message());
        }
    }
    out
}

/// The session the ticket goes to: `--to`'s, else one spawned for it (`true`), with the node it runs on and its
/// `replica` there. A spawn that fails takes the worker's fresh `worktree` with it.
async fn session_for(
    job: Job<'_>,
    worktree: Option<&Worktree>,
    replica: &str,
) -> Result<(String, bool, Option<NodePlace>), Error> {
    let Job {
        s, exec, key, d, ..
    } = job;
    if let Some(to) = d.to {
        return Ok((to.to_owned(), false, None));
    }
    let placing = TicketPlacing {
        inputs: d.placement,
        replica,
    };
    let model = job.model.cloned().or_else(|| {
        d.model
            .or_else(|| d.custom.and_then(|c| c.model.as_deref()))
            .map(|model| SessionModel {
                model: model.to_owned(),
                thinking: None,
            })
    });
    match spawn_ticket_session(s, key, model, d.profile, d.custom, Some(placing)).await {
        Ok(spawned) => {
            let on_node = spawned.node.map(|node| NodePlace {
                node,
                replica: replica.to_owned(),
            });
            Ok((spawned.name, true, on_node))
        }
        Err(e) => {
            if let Some(worktree) = worktree {
                discard_worktree(exec, worktree);
            }
            Err(e)
        }
    }
}

/// Where a dispatch's ticket goes, once its worktree and session are known.
#[derive(Clone, Copy)]
struct Placed<'p> {
    worktree: &'p Worktree,
    /// Set when the session runs on a node.
    on_node: Option<&'p NodePlace>,
}

/// What [`start`] sends and records: the [`Placed`] ticket, with the session's pane, the brief notice it carries and
/// the head of its start prompt.
struct Prepared<'p> {
    worktree: &'p Worktree,
    /// The session runs on a node: it started in its replica and is never moved.
    on_node: bool,
    pane: Option<String>,
    notice: Option<Notice>,
    head: String,
}

/// The dispatch onto `to`, from its worktree on.
async fn dispatch_to(job: Job<'_>, to: &str, placed: Placed<'_>) -> Result<Value, Error> {
    let Job {
        s, exec, key, d, ..
    } = job;
    let Placed { worktree, on_node } = placed;
    let prepared = || -> Result<_, Error> {
        let session = session_load(&s.db(), key, to, s.now())?.session;
        let notice = brief_notice(&s.db(), key, to)?;
        let head = compose_head(
            s,
            exec,
            key,
            worktree,
            on_node,
            &notice
                .as_ref()
                .map_or_else(String::new, |n| format!("{}\n\n", n.text)),
        )?;
        Ok((session.pane, notice, head))
    };
    let (pane, notice, head) = match prepared() {
        Ok(p) => p,
        Err(e) => {
            discard(exec, worktree);
            return Err(e);
        }
    };
    // Before the move: the minute pass leaves a session marked starting where it is (`swarm::start`), so it never
    // takes this one home between the move and the ticket's record.
    if let Err(e) = mark_starting(&s.db(), key, to, d.slug, s.now()) {
        discard(exec, worktree);
        return Err(e);
    }
    let prepared = Prepared {
        worktree,
        on_node: on_node.is_some(),
        pane,
        notice,
        head,
    };
    let started = start(job, to, &prepared).await;
    let cleared = clear_starting(&s.db(), key, to, d.slug);
    let out = started?;
    cleared?;
    Ok(out)
}

/// Nothing reached the agent: it goes home, and the worktree and branch go too, so the same dispatch can run again. A
/// session that cannot leave keeps its worktree: its session runs there.
async fn undo(s: &Swarm, exec: &dyn Exec, to: &str, moved: Option<&str>, worktree: &Worktree) {
    let home = match moved {
        Some(pane) => go_home(s, to, pane, &worktree.path).await,
        None => true,
    };
    if home {
        discard(exec, worktree);
    }
}

/// `result`, once [`undo`] ran when it is an error.
async fn or_undo<T>(
    job: Job<'_>,
    to: &str,
    moved: Option<&str>,
    worktree: &Worktree,
    result: Result<T, Error>,
) -> Result<T, Error> {
    if result.is_err() {
        undo(job.s, job.exec, to, moved, worktree).await;
    }
    result
}

/// The ticket's record: the ticket, the `ticket.opened` event that links its todos in Vigie, the brief notice it carried
/// as delivered. The ticket goes first,
/// the one step that can be refused.
fn record(
    job: Job<'_>,
    to: &str,
    worktree: &Worktree,
    notice: Option<&Notice>,
) -> Result<Ticket, Error> {
    let Job {
        s, key, d, todos, ..
    } = job;
    let db = s.db();
    // No project named: the followed ticket's, while it is open.
    let inherited = match (d.project, d.follows) {
        (None, Some(follows)) => match project_of_ticket(db.conn(), key, follows)? {
            Some(p) if crate::store::projects::is_open(&db, key, &p)? => Some(p),
            _ => None,
        },
        _ => None,
    };
    let project = d.project.or(inherited
        .as_deref()
        .map(|key| ProjectPick { key, title: None }));
    // The links are Vigie's: `ticket.opened` lands with the ticket, in its transaction, or not at all.
    let new = NewTicket {
        slug: d.slug,
        title: d.title,
        body: d.body,
        session: Some(to),
        repo: Some(worktree.repo.as_str()).filter(|r| !r.is_empty()),
        worktree: (!is_scratch(worktree)).then_some(worktree.path.as_str()),
        branch: Some(worktree.branch.as_str()).filter(|b| !b.is_empty()),
        opened_by: d.opened_by,
        project,
        follows: d.follows,
    };
    let subject = add_with(&db, key, &new, s.now(), |conn| {
        record_placement(conn, key, d.slug, d.placement)?;
        if !todos.is_empty() {
            crate::vigie::outbox::ticket_opened(conn, &s.env, s.now(), key, d.slug, todos)?;
        }
        Ok(())
    })?;
    if let Some(notice) = notice {
        notice_delivered(&db, key, to, Some(notice))?;
    }
    Ok(subject)
}

/// Move `to` into its worktree before anything is typed. A move that does not take leaves it where it was, so nothing
/// goes out and the worktree goes too; one that may have taken and cannot be undone keeps the worktree.
async fn move_into_worktree(
    job: Job<'_>,
    to: &str,
    pane: &str,
    worktree: &Worktree,
) -> Result<(), Error> {
    let Err(e) = job.s.host.move_session(pane, &worktree.path).await else {
        return Ok(());
    };
    if !surely_unmoved(&e) && !go_home(job.s, to, pane, &worktree.path).await {
        return Err(Error::refused(format!(
            "{to}'s move into {} may have taken ({}), and it could not be taken home. Nothing sent; the worktree stays, since the session may run in it: move the session home, remove the worktree and its branch, then dispatch again",
            worktree.path,
            e.message()
        )));
    }
    discard(job.exec, worktree);
    Err(Error::refused(format!(
        "{to} could not be moved into {}: {}. Nothing sent, and the worktree is removed: dispatch again",
        worktree.path,
        e.message()
    )))
}

/// A dispatch from its [`mark_starting`] on: the move, the ticket's record and its prompt. Every error leaves the
/// session at home and no worktree, but a session that cannot leave one it may run in. A session on a node
/// (`p.on_node`) started in its replica: it is never moved.
async fn start(job: Job<'_>, to: &str, p: &Prepared<'_>) -> Result<Value, Error> {
    let Job {
        s,
        key,
        d,
        todos,
        handoff,
        ..
    } = job;
    let worktree = p.worktree;
    // Started now: a worker is moved into its worktree before anything is typed. A documentalist is already in its own
    // directory.
    let ready = match p.pane.as_deref() {
        Some(pane) if ready_now(s, key, to, pane, d.slug).await => {
            fresh_for_ticket(s, key, to, Some(pane), d.slug).await;
            if !is_scratch(worktree) && !p.on_node {
                move_into_worktree(job, to, pane, worktree).await?;
            }
            Some(pane)
        }
        _ => None,
    };
    let moved = ready.filter(|_| !p.on_node);
    let body = async {
        let context = s
            .hooks
            .context_block(
                key,
                &format!("{}\n{}", d.title, slice_utf16(d.body, BRIEF_EXCERPT_UTF16)),
            )
            .await?;
        Ok::<_, Error>(format!("{}{}{handoff}{context}", p.head, d.body))
    }
    .await;
    let body = or_undo(job, to, moved, worktree, body).await?;
    let text = start_prompt(d.slug, d.title, &body);
    let recorded = record(job, to, worktree, p.notice.as_ref());
    let subject = or_undo(job, to, moved, worktree, recorded).await?;
    let started = deliver_start(job, to, ready, &text).await?;
    start_result(subject, started, to, todos)
}

/// Prompt the session on `ready`'s pane with the start `text`: whether it started. Not started now, or a prompt refused
/// (a turn began in between): it waits, and the minute pass starts it. A lost answer may hide a delivered prompt, so
/// that one never waits: a second start would drop the first's session.
async fn deliver_start(
    job: Job<'_>,
    to: &str,
    ready: Option<&str>,
    text: &str,
) -> Result<bool, Error> {
    let Job { s, key, d, .. } = job;
    let tried = match ready {
        Some(pane) => Some(s.host.prompt(pane, text).await),
        None => None,
    };
    let started = matches!(tried, Some(Ok(())));
    let waits = match &tried {
        Some(Ok(())) => false,
        Some(Err(e)) => {
            tracing::info!(
                "dispatch {key} {}: {to}: the start {}: {}",
                d.slug,
                if undelivered(e) {
                    "waits"
                } else {
                    "may have taken"
                },
                e.message()
            );
            undelivered(e)
        }
        None => true,
    };
    if waits {
        set_pending(&s.db(), key, d.slug, text)?;
    }
    Ok(started)
}

/// What a dispatch answers: the ticket, whether it started, the session, and the todos it links.
fn start_result(
    subject: Ticket,
    started: bool,
    to: &str,
    todos: &[String],
) -> Result<Value, Error> {
    let mut out = Map::new();
    out.insert("subject".to_owned(), serde_json::to_value(subject)?);
    out.insert("started".to_owned(), started.into());
    out.insert("session".to_owned(), to.into());
    if !todos.is_empty() {
        out.insert("todos".to_owned(), json!(todos));
    }
    Ok(Value::Object(out))
}
