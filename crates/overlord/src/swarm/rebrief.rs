//! Rewriting every session's prompt from the current prompts and rules, and telling the sessions whose rules changed.
//! What a session read is its prompt file (`launch::session_prompt`: the common prompt, the merge procedure when it
//! reads it, then its brief), the one its agent appended at start and `overlord brief` prints: an edit of any of its
//! parts is a change it is told of.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use overlord_core::Error;
use overlord_core::state::open_lock_file;
use overlord_db::Db;
use serde::Serialize;

use super::launch::{
    Starting, launch_for, render_brief, render_session_prompt, session_prompt, start_session,
    write_brief, write_main_lead, write_prompt,
};
use crate::notice::{Notice, OVERLORD, tell};
use crate::profile::Profile;
use crate::role_models::RoleLaunch;
use crate::session_files::session::SessionModel;
use crate::session_host::PROGRAM;
use crate::store::sessions::{
    ListOptions, ListScope, Session, list_sessions, main_session, sessions, set_brief,
    standing_sessions,
};
use crate::store::workspaces::{Workspace, read_workspace, workspace_label};
use crate::swarm::Swarm;
use crate::swarm::brief::{PromptFields, session_prompt_path};
use crate::swarm::brief_notice::{
    brief_notice, brief_version, bump_brief_version, content_of, map_of, notice_delivered,
    rewrite_noticed,
};
use crate::swarm::panes::{brief_dir, session_dir};
use crate::swarm::rules::{RuleMap, diff_rules};
use crate::vocab::vocabulary;

/// One session whose prompt was just rewritten: who it is, where it runs, and its brief.
#[derive(Debug, Clone)]
struct RebriefTarget {
    session: String,
    profile: Profile,
    main: bool,
    pane: Option<String>,
    model: Option<SessionModel>,
    model_exact: bool,
    brief: String,
    /// A session's own directory, where its agent starts; none for a special role, which stays in the workspace's.
    cwd: Option<String>,
}

/// A pane the host no longer knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PaneGone {
    pub name: String,
    pub pane: Option<String>,
}

/// What one rebrief did; fields in TS's serialised order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RebriefOut {
    /// Whether any session read other rules than the templates render now.
    pub changed: bool,
    pub pane_gone: Vec<PaneGone>,
    /// Owed a re-read, which their next dispatch or nudge carries.
    pub pending: Vec<String>,
    /// Told now: sessions holding a ticket whose rules changed.
    pub rebriefed: Vec<String>,
    pub started: Vec<String>,
    /// The workspace's brief version after the pass.
    pub version: i64,
}

/// What `w`'s prompts render with: a bare session's profile is the worker's.
fn session_fields<'a>(
    key: &'a str,
    w: &'a Session,
    main: &'a str,
    label: &'a str,
    vocab: &'a crate::vocab::Vocabulary,
) -> PromptFields<'a> {
    PromptFields {
        key,
        name: &w.name,
        main,
        workspace_label: Some(label),
        vocab,
        profile: w.profile.unwrap_or(Profile::Worker),
    }
}

fn path_string(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// The file `name` last read: its prompt file; a session with none yet read its brief file alone.
fn read_file(dir: &Path, name: &str, brief: Option<&str>) -> Option<String> {
    let prompt = session_prompt_path(dir, name);
    if prompt.is_file() {
        Some(path_string(&prompt))
    } else {
        brief.map(str::to_owned)
    }
}

/// Write one session's brief from the current template and its prompt file around it, and point its row at the brief.
fn rewrite_session_brief(
    s: &Swarm,
    key: &str,
    r: &Workspace,
    main: &str,
    worker: &Session,
) -> Result<RebriefTarget, Error> {
    let state = s.state_dir()?;
    let dir = brief_dir(key, state.path());
    let now = s.now();
    let db = s.db();
    let vocab = vocabulary(&db, key)?;
    let label = workspace_label(key, r.name.as_deref());
    let fields = session_fields(key, worker, main, &label, &vocab);
    let profile = worker.profile.unwrap_or(Profile::Worker);
    let read = read_file(&dir, &worker.name, worker.brief.as_deref());
    let mut brief = String::new();
    rewrite_noticed(
        &db,
        key,
        &worker.name,
        read.as_deref(),
        || {
            let written = path_string(&write_brief(&db, state.path(), key, profile, &fields)?);
            let prompt = write_prompt(
                &db,
                state.path(),
                key,
                &worker.name,
                false,
                worker.profile,
                Some(&written),
            )?;
            brief = written;
            Ok(path_string(&prompt))
        },
        now,
    )?;
    set_brief(&db, key, &worker.name, &brief)?;
    drop(db);
    Ok(RebriefTarget {
        session: worker.name.clone(),
        profile,
        main: false,
        brief,
        cwd: Some(path_string(&session_dir(&worker.name, state.path())?)),
        model: worker.model.clone().map(|model| SessionModel {
            model,
            thinking: worker.model_effort.clone(),
        }),
        model_exact: worker.model_exact || worker.model_effort.is_some(),
        pane: worker.pane.clone(),
    })
}

/// Rewrite one standing session's brief from its profile's own template and its prompt file around it, and point its row
/// at the brief.
fn rewrite_special_brief(
    s: &Swarm,
    key: &str,
    main: &str,
    agent: &Session,
) -> Result<RebriefTarget, Error> {
    let profile = agent.profile.unwrap_or(Profile::Worker);
    let state = s.state_dir()?;
    let dir = brief_dir(key, state.path());
    let now = s.now();
    let db = s.db();
    let vocab = vocabulary(&db, key)?;
    let label = workspace_label(key, read_workspace(&db, key)?.name.as_deref());
    let fields = session_fields(key, agent, main, &label, &vocab);
    let read = read_file(&dir, &agent.name, agent.brief.as_deref());
    let mut brief = String::new();
    rewrite_noticed(
        &db,
        key,
        &agent.name,
        read.as_deref(),
        || {
            let written = path_string(&write_brief(&db, state.path(), key, profile, &fields)?);
            let prompt = write_prompt(
                &db,
                state.path(),
                key,
                &agent.name,
                false,
                agent.profile,
                Some(&written),
            )?;
            brief = written;
            Ok(path_string(&prompt))
        },
        now,
    )?;
    set_brief(&db, key, &agent.name, &brief)?;
    drop(db);
    Ok(RebriefTarget {
        session: agent.name.clone(),
        brief,
        model: agent.model.clone().map(|model| SessionModel {
            model,
            thinking: agent.model_effort.clone(),
        }),
        model_exact: agent.model_exact || agent.model_effort.is_some(),
        pane: agent.pane.clone(),
        profile,
        main: false,
        cwd: None,
    })
}

/// Rewrite the main session's Lead file (its Lead System, then its Lead Personality) and its prompt file around it. A
/// main session with no prompt file yet never started on one: its Lead file is written, its prompt file is the last
/// step's, and it owes nothing, since it starts on the newest.
fn rewrite_main_prompt(
    s: &Swarm,
    key: &str,
    main_session: &Session,
) -> Result<Option<RebriefTarget>, Error> {
    let state = s.state_dir()?;
    let now = s.now();
    let db = s.db();
    let prompt = session_prompt_path(&brief_dir(key, state.path()), &main_session.name);
    if !prompt.is_file() {
        write_main_lead(&db, state.path(), key, &main_session.name)?;
        return Ok(None);
    }
    let read = path_string(&prompt);
    let mut lead = String::new();
    rewrite_noticed(
        &db,
        key,
        &main_session.name,
        Some(&read),
        || {
            lead = write_main_lead(&db, state.path(), key, &main_session.name)?;
            let written = write_prompt(
                &db,
                state.path(),
                key,
                &main_session.name,
                true,
                main_session.profile,
                Some(&lead),
            )?;
            Ok(path_string(&written))
        },
        now,
    )?;
    Ok(Some(RebriefTarget {
        session: main_session.name.clone(),
        profile: Profile::Lead,
        main: true,
        pane: main_session.pane.clone(),
        model: None,
        model_exact: false,
        brief: lead,
        cwd: None,
    }))
}

/// How [`deliver_brief`] delivers one session's changed prompt.
#[derive(Debug, Clone, Copy)]
struct Delivery {
    /// An agent running in the pane is told its notice now; otherwise the re-read stays owed.
    tell_now: bool,
    /// A plain shell in the pane gets the agent started on the new prompt; otherwise its re-read stays owed.
    start_shells: bool,
}

/// Get a changed prompt read without starting a turn for anyone who has no use for it yet. A session holding a ticket,
/// a standing session and the main session are told their notice at once (their rules bind now, and no dispatch would
/// carry it); an idle ticket session owes a re-read its next dispatch or nudge carries. A plain shell gets the agent
/// started on the new prompt unless the caller says not to; a gone pane is reported.
async fn deliver_brief(
    s: &Swarm,
    key: &str,
    target: RebriefTarget,
    out: &mut RebriefOut,
    delivery: Delivery,
) -> Result<(), Error> {
    let status = match &target.pane {
        Some(pane) if !pane.is_empty() => match s.host.status(pane).await {
            Ok(status) => status,
            Err(e) => {
                tracing::info!(
                    "rebrief {key}: {}: its pane is unread, its notice stays owed: {}",
                    target.session,
                    e.message()
                );
                return owe_notice(s, key, target.session, out);
            }
        },
        _ => None,
    };
    let (Some(p), Some(pane)) = (status, target.pane.as_deref()) else {
        out.pane_gone.push(PaneGone {
            name: target.session,
            pane: target.pane,
        });
        return Ok(());
    };
    if p.session.as_deref() == Some(PROGRAM) {
        return tell_running_agent(s, key, target.session, out, delivery.tell_now).await;
    }
    if !delivery.start_shells {
        return owe_notice(s, key, target.session, out);
    }
    start_in_shell(s, key, &target, pane).await?;
    out.started.push(target.session);
    Ok(())
}

/// `session` joins the owed re-reads when its brief notice is still owed.
fn owe_notice(s: &Swarm, key: &str, session: String, out: &mut RebriefOut) -> Result<(), Error> {
    if brief_notice(&s.db(), key, &session)?.is_some() {
        out.pending.push(session);
    }
    Ok(())
}

/// The agent runs in `session`'s pane: its owed notice is told now (`tell_now`), else it stays owed; a notice that
/// could not be told stays owed too.
async fn tell_running_agent(
    s: &Swarm,
    key: &str,
    session: String,
    out: &mut RebriefOut,
    tell_now: bool,
) -> Result<(), Error> {
    let notice = brief_notice(&s.db(), key, &session)?;
    let Some(notice) = notice else {
        return Ok(());
    };
    if !tell_now {
        out.pending.push(session);
        return Ok(());
    }
    let told = Notice {
        tag: "brief",
        subject: "Re-read your brief",
        from: OVERLORD,
        body: &notice.text,
    };
    if let Err(e) = tell(s.notify.as_ref(), &session, &told).await {
        tracing::info!(
            "rebrief {key}: {}: its notice stays owed: {}",
            session,
            e.message()
        );
        out.pending.push(session);
        return Ok(());
    }
    notice_delivered(&s.db(), key, &session, Some(&notice))?;
    out.rebriefed.push(session);
    Ok(())
}

/// A plain shell runs in `pane`: start the agent there on `target`'s new prompt.
async fn start_in_shell(
    s: &Swarm,
    key: &str,
    target: &RebriefTarget,
    pane: &str,
) -> Result<(), Error> {
    let (model, model_exact) = if let Some(model) = &target.model {
        if target.model_exact {
            s.models.validate_choice(model).await?;
        }
        (Some(model.clone()), target.model_exact)
    } else {
        let launch = RoleLaunch::read(&s.db(), key, target.profile)?;
        launch.launch_with_provenance(&s.env).await?
    };
    let (model, thinking) = model.map_or((None, None), |m| (Some(m.model), m.thinking));
    let launch = launch_for(
        s,
        key,
        &Starting {
            name: &target.session,
            profile: Some(target.profile),
            main: target.main,
            brief: Some(&target.brief),
            model,
            thinking,
            model_exact,
            cwd: target.cwd.clone(),
            restore: None,
        },
    )?;
    start_session(s, pane, &launch).await
}

/// The lock one rebrief of `key` holds: a rule change from the CLI and overlordd's pass never interleave.
pub fn rebrief_lock(key: &str, state_dir: &Path) -> PathBuf {
    brief_dir(key, state_dir).join(".rebrief.lock")
}

/// Whether two maps name the same rules, hashes and ids alike.
fn same_rules(a: Option<&RuleMap>, b: Option<&RuleMap>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => diff_rules(a, b).is_empty(),
        (None, None) => true,
        _ => false,
    }
}

/// Whether the file `session` last read ([`read_file`]) holds other rules than it would read now, `brief` its brief's text now:
/// its prompt file against the prompt it would be given, else its brief file against `brief`.
fn drifted(db: &Db, dir: &Path, key: &str, session: &Session, brief: &str) -> Result<bool, Error> {
    let prompt = path_string(&session_prompt_path(dir, &session.name));
    let (read, next) = match content_of(Some(&prompt))? {
        Some(read) => {
            let next = render_session_prompt(
                db,
                key,
                &session.name,
                session.main,
                session.profile,
                Some(brief),
            )?;
            (map_of(Some(&read))?, map_of(Some(&next))?)
        }
        None => (
            map_of(content_of(session.brief.as_deref())?.as_deref())?,
            map_of(Some(brief))?,
        ),
    };
    Ok(!same_rules(read.as_ref(), next.as_ref()))
}

/// Whether any session of `key` would read other rules than its files hold: an upgrade, a setting, an amendment, an
/// edit of any prompt its prompt file is assembled from.
pub fn brief_drift(s: &Swarm, key: &str) -> Result<bool, Error> {
    let db = s.db();
    let dir = brief_dir(key, s.state_dir()?.path());
    let r = read_workspace(&db, key)?;
    let vocab = vocabulary(&db, key)?;
    let label = workspace_label(key, r.name.as_deref());
    let main = main_session(&db, key)?;
    for w in list_sessions(&db, key, s.now(), ListOptions::default())? {
        let w = w.session;
        let fields = session_fields(key, &w, &main.name, &label, &vocab);
        let brief = render_brief(&db, key, fields.profile, &fields)?;
        if drifted(&db, &dir, key, &w, &brief)? {
            return Ok(true);
        }
    }
    for a in standing_sessions(&db, key)? {
        let fields = session_fields(key, &a, &main.name, &label, &vocab);
        let brief = render_brief(&db, key, fields.profile, &fields)?;
        if drifted(&db, &dir, key, &a, &brief)? {
            return Ok(true);
        }
    }
    // A main session with no prompt file never started on one: it reads the newest at its start.
    if session_prompt_path(&dir, &main.name).is_file() {
        let lead = render_brief(
            &db,
            key,
            Profile::Lead,
            &PromptFields {
                profile: Profile::Lead,
                ..session_fields(key, &main, &main.name, &label, &vocab)
            },
        )?;
        if drifted(&db, &dir, key, &main, &lead)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The rebrief body, the workspace's lock already held: bump the version once if any session's rules would change,
/// rewrite every session's prompt, and tell those whose rules changed.
pub async fn rebrief_held(s: &Swarm, key: &str, start_shells: bool) -> Result<RebriefOut, Error> {
    let (r, main) = {
        let db = s.db();
        (read_workspace(&db, key)?, main_session(&db, key)?)
    };
    let changed = brief_drift(s, key)?;
    let version = {
        let db = s.db();
        if changed {
            bump_brief_version(&db, key)?
        } else {
            brief_version(&db, key)?
        }
    };
    let mut out = RebriefOut {
        changed,
        pane_gone: Vec::new(),
        pending: Vec::new(),
        rebriefed: Vec::new(),
        started: Vec::new(),
        version,
    };
    let mut rewritten = HashSet::new();
    let workers = list_sessions(&s.db(), key, s.now(), ListOptions::default())?;
    for w in workers {
        let target = rewrite_session_brief(s, key, &r, &main.name, &w.session)?;
        rewritten.insert(w.session.name);
        deliver_brief(
            s,
            key,
            target,
            &mut out,
            Delivery {
                tell_now: !w.idle,
                start_shells,
            },
        )
        .await?;
    }
    let specials = standing_sessions(&s.db(), key)?;
    for a in specials {
        let target = rewrite_special_brief(s, key, &main.name, &a)?;
        rewritten.insert(a.name);
        deliver_brief(
            s,
            key,
            target,
            &mut out,
            Delivery {
                tell_now: true,
                start_shells,
            },
        )
        .await?;
    }
    // The main session is never started from here: its start is `restart_main`'s.
    if let Some(target) = rewrite_main_prompt(s, key, &main)? {
        rewritten.insert(main.name);
        deliver_brief(
            s,
            key,
            target,
            &mut out,
            Delivery {
                tell_now: true,
                start_shells: false,
            },
        )
        .await?;
    }
    // Every other session's prompt file (a bare one, a main session with none yet) is rewritten for its next start.
    let all = ListOptions {
        scope: ListScope::Every,
        include_main: true,
        ..ListOptions::default()
    };
    let state = s.state_dir()?;
    let db = s.db();
    for session in sessions(&db, key, all)? {
        if !rewritten.contains(&session.name) {
            session_prompt(&db, state.path(), key, &session)?;
        }
    }
    Ok(out)
}

/// Rewrite every brief from the current rules under the workspace's lock: one version bump if any session's rules
/// changed, and one notice to each session holding a ticket. Idle sessions read it on their next dispatch or nudge; a
/// shell pane gets the agent started when `start_shells` (TS's default: true).
pub async fn rebrief(s: &Swarm, key: &str, start_shells: bool) -> Result<RebriefOut, Error> {
    let fd = lock_rebrief(s, key).await?;
    let out = rebrief_held(s, key, start_shells).await;
    drop(fd);
    out
}

/// Workspace `key`'s rebrief lock, held until the returned file drops. The blocking `flock` waits on a blocking thread,
/// so a rebrief queued behind another parks no runtime worker.
async fn lock_rebrief(s: &Swarm, key: &str) -> Result<std::fs::File, Error> {
    let fd = open_lock_file(&rebrief_lock(key, s.state_dir()?.path()))?;
    tokio::task::spawn_blocking(move || fd.lock().map(|()| fd))
        .await
        .map_err(Error::internal)?
        .map_err(Error::from)
}

/// A rule change, then the one rebrief it owes, under the workspace's lock so overlordd's pass skips it. Shells are never
/// started from here. `write` runs on the db; its answer comes back with the rebrief's.
pub async fn rebrief_after<T>(
    s: &Swarm,
    key: &str,
    write: impl FnOnce(&overlord_db::Db) -> Result<T, Error>,
) -> Result<(T, RebriefOut), Error> {
    let fd = lock_rebrief(s, key).await?;
    let out = async {
        let written = write(&s.db())?;
        Ok((written, rebrief_held(s, key, false).await?))
    }
    .await;
    drop(fd);
    out
}

/// A prompt change, then the rebrief it owes, under the workspace's lock: the change's answer, and what the rebrief did
/// or why it failed. The change stands either way (the Prompts & Roles study §15): a failed rebrief is named, never
/// thrown, and the sessions it did not reach read the change at the next rebrief or their next start.
pub async fn rebrief_after_write<T, E: From<Error>>(
    s: &Swarm,
    key: &str,
    write: impl FnOnce(&overlord_db::Db) -> Result<T, E>,
) -> Result<(T, Result<RebriefOut, Error>), E> {
    let fd = lock_rebrief(s, key).await?;
    let written = write(&s.db());
    let out = match written {
        Ok(t) => Ok((t, rebrief_held(s, key, false).await)),
        Err(e) => Err(e),
    };
    drop(fd);
    out
}
