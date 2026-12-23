//! The one place a session's [`Launch`] is built: its brief (its role's own parts, `swarm::stack`; the main session's is
//! written here at its every start), its prompt file (the fixed section, then its role's stack, the brief in place of
//! the role's own parts) and its environment with a fresh token. Every start goes through
//! [`launch_for`] then [`start_session`]: a spawn, a restore, a relaunch, a rebrief, the main session's create and
//! restart.

use std::path::{Path, PathBuf};

use overlord_core::Error;
use overlord_db::Db;

use super::Swarm;
use super::brief::{FixedSection, PromptFields, fixed_section, session_prompt_path, write_atomic};
use super::panes::{brief_dir, kebab};
use super::stack::{RenderedPart, brief_text, render_stack, role_of, session_text};
use crate::bind::session_env;
use crate::profile::Profile;
use crate::session_access::{access_profile, overlay_for};
use crate::session_host::Launch;
use crate::store::sessions::{Session, main_name, node_of_pane, set_brief};
use crate::store::tokens::{issue_session_token, retire_session_tokens};
use crate::store::workspaces::{read_workspace, workspace_label};
use crate::swarm::brief_notice::{brief_version, notice_delivered};
use crate::vocab::{USER_UNNAMED, Vocabulary, vocabulary};

/// What a start needs to know of its session: its row's facts (a spawn has no row yet) and where and on what it runs.
#[derive(Debug, Clone, Default)]
pub struct Starting<'a> {
    pub name: &'a str,
    pub profile: Option<Profile>,
    pub main: bool,
    /// Its profile brief, already written; the main session's Lead prompts are written by [`launch_for`] instead.
    pub brief: Option<&'a str>,
    pub model: Option<String>,
    pub thinking: Option<String>,
    pub model_exact: bool,
    /// The directory it runs in; `None` keeps the one its home was opened in.
    pub cwd: Option<String>,
    /// The session file it resumes.
    pub restore: Option<String>,
}

/// What a session of workspace `key` named `name` renders its parts with: a part read from
/// its prompt file renders before any slot is known.
fn session_fields<'a>(
    key: &'a str,
    name: &'a str,
    main: &'a str,
    label: &'a str,
    vocab: &'a Vocabulary,
    role: Profile,
) -> PromptFields<'a> {
    PromptFields {
        key,
        name,
        main,
        workspace_label: Some(label),
        vocab,
        profile: role,
    }
}

/// Write the session's prompt file from the db: its role's stack filled for it, its brief in place of the role's own
/// parts. `<state>/briefs/<key>/sessions/<kebab(name)>.md`, its path.
pub fn session_prompt(
    db: &Db,
    state: &Path,
    key: &str,
    session: &Session,
) -> Result<PathBuf, Error> {
    write_prompt(
        db,
        state,
        key,
        session.name.as_str(),
        session.main,
        session.profile,
        session.brief.as_deref(),
    )
}

/// The prompt file's text [`session_prompt`] would write with `brief_text` as its brief, no file touched: the fixed
/// section naming every part of the role's stack, then each part but the role's own, filled, the brief in their place.
pub fn render_session_prompt(
    db: &Db,
    key: &str,
    name: &str,
    main_session: bool,
    profile: Option<Profile>,
    brief_text: Option<&str>,
) -> Result<String, Error> {
    let workspace = read_workspace(db, key)?;
    let label = workspace_label(key, workspace.name.as_deref());
    let main = main_name(db, key)?;
    let vocab = vocabulary(db, key)?;
    let role = role_of(main_session, profile);
    let mut parts = render_stack(
        db,
        key,
        role,
        &session_fields(key, name, &main, &label, &vocab, role),
        false,
    )?;
    // A custom role's prompt stands in for its built-in's own parts: the fixed section names it.
    if let Some(custom) = crate::roles::session_role(db, key, name)? {
        for p in parts.iter_mut().filter(|p| p.own) {
            p.title = format!("Role {}", custom.name);
        }
    }
    let fixed = fixed_for(db, key, main_session, &parts)?;
    Ok(session_text(&fixed, &parts, brief_text))
}

/// The fixed section of a prompt file reading `parts`: a main session's real conflicts go to the user, any other's to
/// the main session.
pub fn fixed_for(
    db: &Db,
    key: &str,
    main_session: bool,
    parts: &[RenderedPart],
) -> Result<String, Error> {
    let main = main_name(db, key)?;
    let vocab = vocabulary(db, key)?;
    let layers: Vec<&str> = parts.iter().map(|p| p.title.as_str()).collect();
    Ok(fixed_section(&FixedSection {
        layers: &layers,
        conflict_to: if main_session {
            vocab.user().unwrap_or(USER_UNNAMED)
        } else {
            &main
        },
        version: brief_version(db, key)?,
    }))
}

/// [`session_prompt`] for a session whose row may not carry its brief yet: `brief_path` is the brief file just written
/// (a missing file is no brief). Atomic, so a starting agent never reads half of it.
pub fn write_prompt(
    db: &Db,
    state: &Path,
    key: &str,
    name: &str,
    main_session: bool,
    profile: Option<Profile>,
    brief_path: Option<&str>,
) -> Result<PathBuf, Error> {
    let brief = match brief_path.filter(|b| !b.is_empty()) {
        Some(path) => match std::fs::read_to_string(path) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        },
        None => None,
    };
    let text = render_session_prompt(db, key, name, main_session, profile, brief.as_deref())?;
    let path = session_prompt_path(&brief_dir(key, state), name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    write_atomic(&path, &text)?;
    Ok(path)
}

/// `role`'s brief for these fields, no file touched: its own parts in workspace `key`, filled, joined. A session that
/// runs a custom role (`crate::roles`) reads that role's prompt in their place.
pub fn render_brief(
    db: &Db,
    key: &str,
    role: Profile,
    f: &PromptFields<'_>,
) -> Result<String, Error> {
    if let Some(custom) = crate::roles::session_role(db, key, f.name)? {
        return crate::roles::render_prompt(&custom, f);
    }
    Ok(brief_text(&render_stack(db, key, role, f, true)?).unwrap_or_default())
}

/// Write [`render_brief`]'s text to `<brief_dir>/<kebab(f.name)>.md`, creating the directory; its path.
pub fn write_brief(
    db: &Db,
    state: &Path,
    key: &str,
    role: Profile,
    f: &PromptFields<'_>,
) -> Result<PathBuf, Error> {
    let text = render_brief(db, key, role, f)?;
    let dir = brief_dir(key, state);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.md", kebab(f.name)));
    write_atomic(&path, &text)?;
    Ok(path)
}

/// Write the main session's brief (its Lead System, then its Lead Personality) beside the briefs, record the file as its
/// brief, and return its path.
pub fn write_main_lead(db: &Db, state: &Path, key: &str, name: &str) -> Result<String, Error> {
    let workspace = read_workspace(db, key)?;
    let label = workspace_label(key, workspace.name.as_deref());
    let vocab = vocabulary(db, key)?;
    let path = write_brief(
        db,
        state,
        key,
        Profile::Lead,
        &session_fields(key, name, name, &label, &vocab, Profile::Lead),
    )?
    .to_string_lossy()
    .into_owned();
    set_brief(db, key, name, &path)?;
    Ok(path)
}

/// The launch of one session: its Lead prompts first when it is the main session, its prompt file, its environment with a
/// token issued for this start (its earlier ones stop proving it once [`start_session`] started it).
pub fn launch_for(s: &Swarm, key: &str, who: &Starting<'_>) -> Result<Launch, Error> {
    let state = s.state_dir()?;
    let db = s.db();
    let lead = if who.main {
        Some(write_main_lead(&db, state.path(), key, who.name)?)
    } else {
        None
    };
    let brief = lead.as_deref().or(who.brief);
    let prompt = write_prompt(
        &db,
        state.path(),
        key,
        who.name,
        who.main,
        who.profile,
        brief,
    )?;
    let token = issue_session_token(&db, key, who.name, s.now())?;
    let overlays = overlay_for(&db, &s.env, key, access_profile(who.main, who.profile))?
        .into_iter()
        .chain(crate::browser::overlay_for_session(
            &db,
            &s.env,
            key,
            who.name,
            who.main,
            who.profile,
        )?)
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let plugin_dirs = crate::plugins::personal::session_plugin_dirs(&s.env, &db)
        .iter()
        .map(|dir| dir.to_string_lossy().into_owned())
        .collect();
    drop(db);
    Ok(Launch {
        model: who.model.clone(),
        thinking: who.thinking.clone(),
        model_exact: who.model_exact,
        restore: who.restore.clone(),
        env: session_env(who.name, who.profile, who.main, key, &s.env, &token),
        append_system_prompt: vec![prompt.to_string_lossy().into_owned()],
        config: overlays,
        plugin_dirs,
        cwd: who.cwd.clone(),
    })
}

/// The node `pane`'s session runs on when overlordd no longer reaches it there: its row names a node, and the session
/// host has no placement for it (placements live in memory, so a restart of overlordd drops them until plan T10
/// reconciles the node's sessions). Starting it then would start a second agent of that name on this machine.
pub async fn unreached_node(s: &Swarm, pane: &str) -> Result<Option<String>, Error> {
    let Some(node) = node_of_pane(&s.db(), pane)? else {
        return Ok(None);
    };
    let placed = s.host.status(pane).await?.and_then(|p| p.node).is_some();
    Ok((!placed).then_some(node))
}

/// Start a [`launch_for`] launch on `pane`; once its child runs on the launch's token, the session's earlier tokens stop
/// proving it, and it owes no re-read: it started on the prompt file `launch_for` just wrote. A start the host refuses
/// retires nothing: the session keeps the token it holds, the one its stored launch resumes it on (overlordd stopping its
/// sessions keeps their stored launches), and a running child keeps its. A session of a node overlordd no longer
/// reaches ([`unreached_node`]) is refused, never started here.
pub async fn start_session(s: &Swarm, pane: &str, launch: &Launch) -> Result<(), Error> {
    if let Some(node) = unreached_node(s, pane).await? {
        return Err(Error::refused(format!(
            "{pane} runs on node {node}, and overlordd has not reached it there since overlordd started (plan T10 reconciles it): it is never started on this machine"
        )));
    }
    s.host.start(pane, launch).await?;
    if let (Some(key), Some(name), Some(token)) = (
        launch.env.get("OVERLORD_KEY"),
        launch.env.get("OVERLORD_SESSION"),
        launch.env.get("OVERLORD_TOKEN"),
    ) {
        let db = s.db();
        retire_session_tokens(&db, key, name, token, s.now())?;
        notice_delivered(&db, key, name, None)?;
    }
    Ok(())
}
