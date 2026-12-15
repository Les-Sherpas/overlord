//! What a session waits on, declared with `overlord subject wait` (the master plan's split: layer 10 ported the reads
//! for `subject show`; 12b extends this module with the release).

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_core::github::GithubRepo;
use overlord_core::jobs::USER_SENDER;
use overlord_core::version::RELEASE_REPO;

use crate::github_app::daemon::{DaemonGithub, GhAuth};
use crate::notice::{Notice, OVERLORD, tell};
use crate::upgrade::release;

use crate::session_files::entry::{IrcMessage, irc_messages_after, irc_traffic};
use crate::store::sessions::{live_session_file_of, main_name};
use crate::store::tickets::record_of;
use overlord_core::state::iso;
use overlord_db::Db;
use serde::Serialize;

/// One wait of a ticket, ISO times, as `subject show` prints it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WaitRow {
    pub declared: Option<String>,
    pub evidence: Option<String>,
    pub held: Option<String>,
    pub kind: String,
    pub released: Option<String>,
    pub target: String,
    pub woken: Option<String>,
}

/// The current set of `slug`'s waits, by kind then target.
pub fn waits_of(db: &Db, key: &str, slug: &str) -> Result<Vec<WaitRow>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT kind, target, declared_ts, held_ts, evidence, released_ts, woken_ts FROM waits
          WHERE workspace=? AND slug=? ORDER BY kind, target",
    )?;
    let rows = stmt
        .query_map([key, slug], |r| {
            Ok(WaitRow {
                kind: r.get(0)?,
                target: r.get(1)?,
                declared: iso(r.get(2)?),
                held: iso(r.get(3)?),
                evidence: r.get(4)?,
                released: iso(r.get(5)?),
                woken: iso(r.get(6)?),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The forms a `--on` value takes, as every refusal names them.
const FORMS: &str = "main (the main session's answer), merged:<owner/repo>#<n>, live:<owner/repo>#<n> or live:<sha> \
     (a PR URL or #<n> work too), node:<name> (that node back online)";

static URL_PR: std::sync::LazyLock<Option<regex::Regex>> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"^https://github\.com/([^/\s]+)/([^/\s#]+)/pull/(\d+)(?:[/#?].*)?$").ok()
});
static REPO_PR: std::sync::LazyLock<Option<regex::Regex>> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"^([^/\s#]+)/([^/\s#]+)#(\d+)$").ok());
static OWN_PR: std::sync::LazyLock<Option<regex::Regex>> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"^#?(\d+)$").ok());

/// A 7 to 40 hex digit commit sha (any case).
pub fn is_sha(text: &str) -> bool {
    (7..=40).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// One fact a wait holds on: `kind` is `merged`, `live`, `main` or `node`; `target` a pull request's canonical URL, a
/// lowercase overlord sha (`live` only), a node's name (`node`: held by the nodes pass, `node::offline`, once that node
/// is back), or for `main` (the main session's answer, held by its message or the user's notice) the ISO time of the
/// question a session's own wait waits on ([`require_main_question`]), empty when the main session or the user set it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub kind: &'static str,
    pub target: String,
}

/// `https://github.com/<owner>/<repo>/pull/<n>`, `n` as a number (leading zeros dropped).
fn pr_url(owner: &str, repo: &str, n: &str) -> String {
    let n = n.trim_start_matches('0');
    format!(
        "https://github.com/{owner}/{repo}/pull/{}",
        if n.is_empty() { "0" } else { n }
    )
}

fn caps3(
    re: &std::sync::LazyLock<Option<regex::Regex>>,
    text: &str,
) -> Option<(String, String, String)> {
    let c = re.as_ref()?.captures(text)?;
    Some((
        c.get(1)?.as_str().to_owned(),
        c.get(2)?.as_str().to_owned(),
        c.get(3)?.as_str().to_owned(),
    ))
}

/// A pull request reference as its canonical URL; none when `reference` names none.
fn pr_ref(reference: &str, own: Option<&GithubRepo>) -> Result<Option<String>, Error> {
    if let Some((owner, repo, n)) = caps3(&URL_PR, reference).or_else(|| caps3(&REPO_PR, reference))
    {
        return Ok(Some(pr_url(&owner, &repo, &n)));
    }
    let own_n = OWN_PR
        .as_ref()
        .and_then(|re| re.captures(reference))
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_owned());
    if let Some(n) = own_n {
        let Some(own) = own else {
            return Err(Error::refused(format!(
                "no repository for `{reference}`: write <owner/repo>#{n}"
            )));
        };
        return Ok(Some(pr_url(&own.owner, &own.repo, &n)));
    }
    Ok(None)
}

/// One `--on` value; a bare `#n` or `n` is pull request `n` of `own` (`origin_repo_of` the worktree).
pub fn parse_fact(text: &str, own: Option<&GithubRepo>) -> Result<Fact, Error> {
    let value = text.trim();
    if value == "main" {
        return Ok(Fact {
            kind: "main",
            target: String::new(),
        });
    }
    let (kind, reference) = value
        .split_once(':')
        .map_or(("", ""), |(k, r)| (k, r.trim()));
    if kind == crate::node::offline::WAIT_KIND {
        crate::node::enroll::check_name(reference)?;
        return Ok(Fact {
            kind: crate::node::offline::WAIT_KIND,
            target: reference.to_owned(),
        });
    }
    let kind = match kind {
        "merged" => Some("merged"),
        "live" => Some("live"),
        _ => None,
    };
    if let Some(kind) = kind {
        if let Some(url) = pr_ref(reference, own)? {
            return Ok(Fact { kind, target: url });
        }
        if kind == "live" && is_sha(reference) {
            return Ok(Fact {
                kind,
                target: reference.to_lowercase(),
            });
        }
        if kind == "merged" && is_sha(reference) {
            return Err(Error::refused(format!(
                "`{text}`: a sha is never merged; wait on live:<sha> or merged:<owner/repo>#<n>"
            )));
        }
    }
    Err(Error::refused(format!(
        "`{text}` is no fact overlord can wait on: {FORMS}"
    )))
}

/// Whether Les-Sherpas/overlord has `sha` as a commit (GitHub's commits API), read as `app` first when given: the only
/// shas a `live:<sha>` wait can ever see.
pub fn sha_in_overlord(
    exec: &dyn Exec,
    env: &overlord_core::Env,
    app: Option<&GhAuth>,
    sha: &str,
) -> bool {
    release::commit_exists(exec, env, app, sha)
}

/// Refused unless `agent` holds the open ticket `slug` (TS's `startSubject` claim, under the light model).
fn require_holder(db: &Db, key: &str, slug: &str, session: &str) -> Result<(), Error> {
    let r = record_of(db, key, slug)?;
    if r.session.as_deref() != Some(session) {
        return Err(Error::refused(format!(
            "{slug} is assigned to {}, not {session}",
            r.session.as_deref().unwrap_or("nobody")
        )));
    }
    if !r.is_open() {
        return Err(Error::refused(format!(
            "{slug} is closed: a closed ticket never reopens; dispatch a new one"
        )));
    }
    Ok(())
}

/// Replace `slug`'s wait set with `facts`. A sha fact is checked first (`sha`: whether Les-Sherpas/overlord has
/// it), and a node fact against the registry, so a fact overlord can never see is refused loudly instead of waiting
/// forever; `agent` must hold the ticket.
pub fn declare_wait(
    db: &Db,
    key: &str,
    slug: &str,
    session: &str,
    facts: &[Fact],
    now: f64,
    sha: &dyn Fn(&str) -> bool,
) -> Result<Vec<WaitRow>, Error> {
    let declared = declare_wait_here(db, key, slug, session, facts, now, sha)?;
    // The declared wait is a fact the `waits` and `reconcile` passes weigh: they run now, not at the round's own
    // wait, so a wait released by a merge a moment later is seen a minute earlier (`daemon::events`).
    crate::daemon::events::publish(db, crate::daemon::events::DaemonEvent::WaitMoved);
    Ok(declared)
}

fn declare_wait_here(
    db: &Db,
    key: &str,
    slug: &str,
    session: &str,
    facts: &[Fact],
    now: f64,
    sha: &dyn Fn(&str) -> bool,
) -> Result<Vec<WaitRow>, Error> {
    if facts.is_empty() {
        return Err(Error::refused(format!(
            "a wait needs at least one --on fact: {FORMS}"
        )));
    }
    for f in facts {
        if f.kind == "live" && is_sha(&f.target) && !sha(&f.target) {
            return Err(Error::refused(format!(
                "`live:{}`: {RELEASE_REPO} has no such commit on GitHub, and a sha fact is only ever read there. Wait on live:<owner/repo>#<n> instead",
                f.target
            )));
        }
    }
    for f in facts
        .iter()
        .filter(|f| f.kind == crate::node::offline::WAIT_KIND)
    {
        if !crate::node::registry::is_live_name(db, &f.target)? {
            return Err(Error::refused(format!(
                "`node:{}`: no node of that name is enrolled (`overlord node list`), so it never comes online",
                f.target
            )));
        }
    }
    require_holder(db, key, slug, session)?;
    let mut unique: Vec<&Fact> = Vec::new();
    for f in facts {
        if !unique
            .iter()
            .any(|u| u.kind == f.kind && u.target == f.target)
        {
            unique.push(f);
        }
    }
    db.tx(|conn| -> Result<(), Error> {
        // A fact declared again unchanged while still open keeps the time it was first declared: its age, its stall
        // and its one reminder to the main session (`supervisor::tickets`) run from there, not from each re-declaration.
        let open: std::collections::HashMap<(String, String), f64> = {
            let mut stmt = conn.prepare(
                "SELECT kind, target, declared_ts FROM waits
                  WHERE workspace=? AND slug=? AND session=? AND held_ts IS NULL",
            )?;
            stmt.query_map([key, slug, session], |r| {
                Ok(((r.get(0)?, r.get(1)?), r.get(2)?))
            })?
            .collect::<rusqlite::Result<_>>()?
        };
        conn.execute(
            "DELETE FROM waits WHERE workspace=? AND slug=?",
            [key, slug],
        )?;
        for f in &unique {
            let declared = open
                .get(&(f.kind.to_owned(), f.target.clone()))
                .copied()
                .unwrap_or(now);
            conn.execute(
                "INSERT INTO waits (workspace, slug, session, kind, target, declared_ts) VALUES (?,?,?,?,?,?)",
                rusqlite::params![key, slug, session, f.kind, f.target, declared],
            )?;
            crate::store::history::append(
                conn,
                key,
                slug,
                &overlord_core::ticket_history::wait_declared_entry(
                    now,
                    f.kind,
                    &f.target,
                    session,
                    format!("wait:{}:{}:{now}", f.kind, f.target),
                ),
            )?;
        }
        Ok(())
    })?;
    waits_of(db, key, slug)
}

/// The question the session whose file is `file` has open with the main session `main`: the first message it sent
/// `main`, delivered, after the newest answer `main` (or the user) gave it, by its time; none when it sent nothing since.
/// Any message counts: the brief allows a session to write the main session only a `QUESTION:`, `BLOCKED:` or `USER:`,
/// never progress. Later messages before an answer are the same question, so its time names it.
pub fn open_main_question(file: &std::path::Path, main: &str) -> Option<f64> {
    let traffic = irc_traffic(file);
    let answered = traffic
        .received
        .iter()
        .filter(|m| lead_answer(m, main).is_some())
        .map(|m| m.ts)
        .reduce(f64::max);
    traffic
        .sent
        .iter()
        .filter(|s| s.to_label == main && answered.is_none_or(|a| s.ts > a))
        .map(|s| s.ts)
        .reduce(f64::min)
}

/// The `main` fact `session` may declare for its own wait: it names the question it has open with the main session
/// ([`open_main_question`], read from the file the session runs now: its live pane's, as [`live_session_file_of`]
/// resolves it), so a wait re-declared on the same question keeps its age and its one reminder. Refused when it has
/// none: a wait on main with nothing asked shows the ticket blocked on the main session while nobody owes it anything.
pub fn require_main_question(
    db: &Db,
    key: &str,
    session: &str,
    live: &std::collections::BTreeMap<String, String>,
) -> Result<Fact, Error> {
    let main = main_name(db, key)?;
    let question = live_session_file_of(db, key, session, live)?
        .and_then(|file| open_main_question(std::path::Path::new(&file), &main));
    if let Some(asked) = question {
        return Ok(Fact {
            kind: "main",
            target: iso(Some(asked)).unwrap_or_default(),
        });
    }
    Err(Error::refused(format!(
        "`main`: you sent {main} nothing since its last answer, so it owes you none. Wait on main only after a \
         QUESTION:, BLOCKED: or USER: message to {main} it has not answered yet; send it first if one is due. Your \
         review verdict, merge slot call, a red check and a merge reach you as notices by themselves: end your turn \
         with no wait for those, or wait on merged:<owner/repo>#<n> or live:… for another pull request."
    )))
}

/// Drop `slug`'s wait set; refused unless `agent` holds the ticket. How many waits it dropped.
pub fn clear_wait(db: &Db, key: &str, slug: &str, session: &str, now: f64) -> Result<usize, Error> {
    let r = record_of(db, key, slug)?;
    if r.session.as_deref() != Some(session) {
        return Err(Error::refused(format!(
            "{slug} is assigned to {}, not {session}",
            r.session.as_deref().unwrap_or("nobody")
        )));
    }
    let before = waits_of(db, key, slug)?.len();
    db.atomically(|| -> Result<(), Error> {
        db.conn().execute(
            "DELETE FROM waits WHERE workspace=? AND slug=?",
            [key, slug],
        )?;
        if before > 0 {
            crate::store::history::append(
                db.conn(),
                key,
                slug,
                &overlord_core::ticket_history::NewEntry::new(
                    now,
                    overlord_core::ticket_history::Kind::Unblocked,
                    overlord_core::ticket_history::Tier::Routine,
                    &format!("{session} cleared its wait."),
                    format!("wait-clear:{now}"),
                ),
            )?;
        }
        Ok(())
    })?;
    crate::daemon::events::publish(db, crate::daemon::events::DaemonEvent::WaitMoved);
    Ok(before)
}

/// Who answered a wait on the main session with `m`: the main session `main` by its own message, or the user by overlord's
/// notice `from the user` (its header's second line, which only overlord writes); none for anyone else, and none for a
/// progress note (`agent://<id>?progress`), which tells the waiting session the answer is still to come.
fn lead_answer<'a>(m: &IrcMessage, main: &'a str) -> Option<&'a str> {
    if m.progress {
        return None;
    }
    if m.from_label == main {
        return Some(main);
    }
    // `from the user` is the header notices carried before the sender became `the user`.
    let from_user = m.from_label == OVERLORD
        && matches!(m.message.lines().nth(1), Some(h) if h == format!("from {USER_SENDER}") || h == "from the user");
    from_user.then_some(USER_SENDER)
}

/// Hold every open `main` fact whose session received the main session's message (or the user's notice) after it declared
/// the wait, read from its session file (`live`: pane → session file, as the session host shows them). A set of that
/// fact alone is released and counted told at once: the message itself started the session's turn. A set with other
/// facts is the waits pass's to release and tell once they hold too. Answers the slugs released.
pub fn release_main_waits(
    db: &Db,
    key: &str,
    live: &std::collections::BTreeMap<String, String>,
) -> Result<Vec<String>, Error> {
    let open: Vec<(String, String, f64)> = {
        let mut stmt = db.conn().prepare(
            "SELECT w.slug, w.session, w.declared_ts FROM waits w
               JOIN subjects s ON s.workspace=w.workspace AND s.slug=w.slug AND s.session=w.session
              WHERE w.workspace=? AND w.kind='main' AND w.held_ts IS NULL AND s.closed_ts IS NULL
              ORDER BY w.slug",
        )?;
        stmt.query_map([key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    if open.is_empty() {
        return Ok(Vec::new());
    }
    let main = main_name(db, key)?;
    let mut released = Vec::new();
    for (slug, session, declared) in open {
        let Some(file) = live_session_file_of(db, key, &session, live)? else {
            continue;
        };
        let Some((ts, who)) = irc_messages_after(std::path::Path::new(&file), declared)
            .iter()
            .find_map(|m| lead_answer(m, &main).map(|who| (m.ts, who)))
        else {
            continue;
        };
        let evidence = format!("{who} answered");
        let alone = db.tx(|conn| -> Result<bool, Error> {
            conn.execute(
                "UPDATE waits SET held_ts=?, evidence=? WHERE workspace=? AND slug=? AND session=? AND kind='main'",
                rusqlite::params![ts, evidence, key, slug, session],
            )?;
            let alone = conn.execute(
                "UPDATE waits SET released_ts=?1, woken_ts=?1 WHERE workspace=?2 AND slug=?3 AND session=?4
                   AND NOT EXISTS (SELECT 1 FROM waits o WHERE o.workspace=?2 AND o.slug=?3 AND o.session=?4
                                   AND o.kind<>'main')",
                rusqlite::params![ts, key, slug, session],
            )?;
            if alone > 0 {
                record_releases(conn, key, &slug, &session)?;
            }
            Ok(alone > 0)
        })?;
        if alone {
            released.push(slug);
        }
    }
    Ok(released)
}

// The release (`releaseWaits`, `releaseAll`): each pass reads the facts of every open wait and tells the session once
// they all hold. Light ticket model: a wait stands while its ticket is open and still its session's (TS: `assigned` to
// it). Whether a merge runs where it ships is TS's `shaLive`/`mergeLive`, ported below as private
// helpers: the ship phases themselves are the dropped pipeline's.

/// How often a fact is read for one wait: a release within a minute of the merge is the point.
pub const WAIT_TTL_SECONDS: f64 = 60.0;

/// At most this many reads per pass, pull requests then shas: each `gh` call takes about a second inside overlordd's
/// minute loop.
pub const PR_BATCH: usize = 8;

/// What one pass released and told, by slug.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Released {
    pub released: Vec<String>,
    pub woken: Vec<String>,
}

/// One fact of an open wait, with its ticket's title.
#[derive(Debug, Clone)]
struct ReleaseRow {
    slug: String,
    session: String,
    kind: String,
    target: String,
    checked_ts: Option<f64>,
    held_ts: Option<f64>,
    evidence: Option<String>,
    released_ts: Option<f64>,
    woken_ts: Option<f64>,
    title: String,
}

/// `o/r#n` of a canonical pull request URL; the URL itself otherwise.
fn pr_label(url: &str) -> String {
    let parts: Vec<&str> = url
        .strip_prefix("https://github.com/")
        .map_or_else(Vec::new, |rest| rest.split('/').collect());
    match parts.as_slice() {
        [owner, repo, "pull", n]
            if !owner.is_empty()
                && !repo.is_empty()
                && !n.is_empty()
                && n.bytes().all(|b| b.is_ascii_digit())
                && !owner.contains(char::is_whitespace)
                && !repo.contains(char::is_whitespace) =>
        {
            format!("{owner}/{repo}#{n}")
        }
        _ => url.to_owned(),
    }
}

#[allow(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "TS's `^[^/]+\\.md$` is case-sensitive"
)]
/// Files no deploy carries: tests, docs, CI and lint config.
fn runs_nowhere(file: &str) -> bool {
    ["test/", "tests/", "docs/", ".github/"]
        .iter()
        .any(|dir| file.starts_with(dir))
        || (file.ends_with(".md") && !file.contains('/'))
        || file.ends_with(".test.ts")
        || file.ends_with(".test.tsx")
        || file == ".gitignore"
        || file == "biome.jsonc"
}

/// Where an overlord commit runs once merged (`ship.ts`'s `classify`): `none` when it only changes files no deploy
/// carries, else the installed image.
fn ships_in_image(files: &[String]) -> bool {
    !files.iter().all(|file| runs_nowhere(file))
}

/// `owner/repo`, lowercased: two spellings of one repository are one repository here.
fn folded(repo: Option<&GithubRepo>) -> Option<String> {
    repo.map(|r| format!("{}/{}", r.owner, r.repo).to_lowercase())
}

/// Where a commit runs: the commit the installed release was built from (`ShipDeps`), read once per pass; GitHub
/// answers what a commit changes and whether that commit is in it, read as overlordd's GitHub App when it is installed
/// on overlord's repository, else with the tokens `env` gives.
#[derive(Debug, Clone)]
struct Ship {
    pin: Option<String>,
    env: overlord_core::Env,
    app: Option<GhAuth>,
}

impl Ship {
    async fn of(env: &overlord_core::Env, github: &DaemonGithub) -> Ship {
        let app = match github.app_auth(RELEASE_REPO).await {
            Ok(app) => app,
            Err(e) => {
                tracing::info!("waits: GitHub App: {}", e.message());
                None
            }
        };
        Ship {
            pin: overlord_core::version::read_pin(&overlord_core::version::version_file(env))
                .commit,
            env: env.clone(),
            app,
        }
    }

    /// Whether `sha` runs where it ships: an image commit once the installed release contains it (GitHub's compare
    /// of `sha` with the installed commit), anything else at once.
    fn runs_at(&self, exec: &dyn Exec, image: bool, sha: &str) -> bool {
        if !image {
            return true;
        }
        let Some(pin) = &self.pin else {
            return false;
        };
        release::contains(exec, &self.env, self.app.as_ref(), pin, sha) == Some(true)
    }

    /// Whether an overlord commit runs where it ships; none when GitHub cannot say what it changes. Blocking: GitHub
    /// is asked through `exec`.
    fn sha_live(&self, exec: &dyn Exec, sha: &str) -> Option<bool> {
        let files = release::files_of(exec, &self.env, self.app.as_ref(), sha)?;
        Some(self.runs_at(exec, ships_in_image(&files), sha))
    }

    /// Whether a merged pull request's merge commit runs where it ships: another repository's at its merge (overlord
    /// cannot see where it runs); an overlord one as [`Ship::sha_live`].
    fn merge_live(&self, exec: &dyn Exec, pr_url: &str, merge_sha: &str) -> Option<bool> {
        let base = pr_url
            .trim_end_matches('/')
            .rsplit_once("/pull/")
            .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            .map_or(pr_url, |(base, _)| base);
        if let Some(repo) = folded(overlord_core::github::repo_of(base).as_ref())
            && repo != RELEASE_REPO.to_lowercase()
        {
            return Some(true);
        }
        self.sha_live(exec, merge_sha)
    }
}

/// A pull request as one wait read it: its state and merge commit; none when `gh` refused.
type PrRead = Option<(overlord_core::github::PrState, Option<String>)>;

/// What this pass read of each due target.
#[derive(Debug, Default)]
struct Probes {
    attempted: std::collections::HashMap<String, PrRead>,
    sha_held: std::collections::HashMap<String, bool>,
}

/// The evidence `row`'s fact is held by, or none while it is not.
async fn held_by(
    row: &ReleaseRow,
    probes: &Probes,
    ship: &Ship,
    exec: &std::sync::Arc<dyn Exec>,
) -> Option<String> {
    use overlord_core::github::PrState;
    // The main session's answer and a node's return are no facts a probe reads: `release_main_waits` holds the first
    // from the session's own file, the nodes pass (`node::offline`) the second from the uplinks.
    if is_held_elsewhere(&row.kind) {
        return None;
    }
    if row.kind == "live" && is_sha(&row.target) {
        return (probes.sha_held.get(&row.target) == Some(&true)).then(|| {
            format!(
                "{} runs where it ships",
                row.target.get(..7).unwrap_or(&row.target)
            )
        });
    }
    let (state, merge_sha) = probes.attempted.get(&row.target)?.as_ref()?;
    let label = pr_label(&row.target);
    if *state == PrState::Closed {
        return Some(format!("{label} closed without merge"));
    }
    let merge_sha = merge_sha.as_deref().filter(|_| *state == PrState::Merged)?;
    let sha7 = merge_sha.get(..7).unwrap_or(merge_sha);
    if row.kind == "merged" {
        return Some(format!("{label} merged ({sha7})"));
    }
    let (ship, exec, url, merge) = (
        ship.clone(),
        std::sync::Arc::clone(exec),
        row.target.clone(),
        merge_sha.to_owned(),
    );
    let live = tokio::task::spawn_blocking(move || ship.merge_live(exec.as_ref(), &url, &merge))
        .await
        .ok()
        .flatten();
    (live == Some(true)).then(|| format!("{label} ({sha7}) runs where it ships"))
}

/// Whether a fact of `kind` is held by something other than this pass's probes: `main`, `node`.
fn is_held_elsewhere(kind: &str) -> bool {
    kind == "main" || kind == crate::node::offline::WAIT_KIND
}

/// The release notice: `[<slug>] <title>` from overlord.
async fn release_notice(
    s: &super::Swarm,
    first: &ReleaseRow,
    evidence: &[String],
) -> Result<(), Error> {
    let mut lines = vec![format!("Your wait on `{}` is released:", first.slug)];
    lines.extend(evidence.iter().map(|e| format!("- {e}")));
    lines.push(String::new());
    lines.push(
        "Continue it. Message the main session only with a `QUESTION:` or `BLOCKED:` line (brief rule \
         `ask`); Overlord reads when it is done."
            .to_owned(),
    );
    let body = lines.join("\n");
    let notice = Notice {
        tag: &first.slug,
        subject: if first.title.is_empty() {
            &first.slug
        } else {
            &first.title
        },
        from: OVERLORD,
        body: &body,
    };
    tell(s.notify.as_ref(), &first.session, &notice).await
}

/// Target names, the longest unchecked first; a target never checked sorts before one checked at all.
fn oldest_first(m: Vec<(String, Option<f64>)>) -> Vec<String> {
    let mut m = m;
    m.sort_by(|a, b| {
        a.1.unwrap_or(f64::NEG_INFINITY)
            .total_cmp(&b.1.unwrap_or(f64::NEG_INFINITY))
    });
    m.into_iter().map(|(target, _)| target).collect()
}

/// What is due a read this pass, the longest unchecked first, `PR_BATCH` in all: pull requests, then shas.
fn due_targets(rows: &[ReleaseRow], now: f64) -> (Vec<String>, Vec<String>) {
    let mut due_pr: Vec<(String, Option<f64>)> = Vec::new();
    let mut due_sha: Vec<(String, Option<f64>)> = Vec::new();
    for r in rows {
        if r.held_ts.is_some() || r.released_ts.is_some() || is_held_elsewhere(&r.kind) {
            continue;
        }
        if r.checked_ts
            .is_some_and(|checked| now - checked < WAIT_TTL_SECONDS)
        {
            continue;
        }
        let into = if r.kind == "live" && is_sha(&r.target) {
            &mut due_sha
        } else {
            &mut due_pr
        };
        match into.iter_mut().find(|(t, _)| *t == r.target) {
            None => into.push((r.target.clone(), r.checked_ts)),
            Some(seen) => {
                if let Some(checked) = r.checked_ts
                    && seen.1.is_none_or(|s| checked > s)
                {
                    seen.1 = Some(checked);
                }
            }
        }
    }
    let batch = PR_BATCH;
    let pr: Vec<String> = oldest_first(due_pr).into_iter().take(batch).collect();
    let sha = oldest_first(due_sha)
        .into_iter()
        .take(batch.saturating_sub(pr.len()))
        .collect();
    (pr, sha)
}

/// What each due target holds now: a pull request's state, a sha's presence where it ships; a failed read holds
/// nothing.
async fn probe_targets(
    key: &str,
    pr_targets: Vec<String>,
    sha_targets: Vec<String>,
    exec: &std::sync::Arc<dyn Exec>,
    github: &crate::github_app::daemon::DaemonGithub,
    ship: &Ship,
) -> Probes {
    let mut probes = Probes::default();
    for target in pr_targets {
        match github.url_pr(exec, &target).await {
            Ok(pr) => {
                probes
                    .attempted
                    .insert(target, Some((pr.state, pr.merge_sha)));
            }
            Err(e) => {
                tracing::info!("waits: {key} {}: {}", pr_label(&target), e.message());
                probes.attempted.insert(target, None);
            }
        }
    }
    for sha in sha_targets {
        let (ship, reader, target) = (ship.clone(), std::sync::Arc::clone(exec), sha.clone());
        let live = tokio::task::spawn_blocking(move || ship.sha_live(reader.as_ref(), &target))
            .await
            .ok()
            .flatten();
        probes.sha_held.insert(sha, live == Some(true));
    }
    probes
}

/// Append the release of every wait of `session`'s set on `slug` (they all carry `released_ts` now) to the history.
fn record_releases(
    conn: &rusqlite::Connection,
    key: &str,
    slug: &str,
    session: &str,
) -> Result<(), Error> {
    let mut stmt = conn.prepare(
        "SELECT kind, target, declared_ts, released_ts, evidence FROM waits
          WHERE workspace=? AND slug=? AND session=? AND released_ts IS NOT NULL",
    )?;
    let rows: Vec<(String, String, f64, f64, Option<String>)> = stmt
        .query_map([key, slug, session], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (kind, target, declared, released, evidence) in rows {
        crate::store::history::append(
            conn,
            key,
            slug,
            &overlord_core::ticket_history::wait_released_entry(
                released,
                &kind,
                &target,
                evidence.as_deref().unwrap_or(""),
                format!("wait:{kind}:{target}:{declared}:released"),
            ),
        )?;
    }
    Ok(())
}

/// Stamp every fact of `first`'s wait set with `column` at `ts`.
fn stamp_set(db: &Db, key: &str, first: &ReleaseRow, column: &str, ts: f64) -> Result<(), Error> {
    db.atomically(|| -> Result<(), Error> {
        db.conn().execute(
            &format!("UPDATE waits SET {column}=? WHERE workspace=? AND slug=? AND session=?"),
            rusqlite::params![ts, key, first.slug, first.session],
        )?;
        if column == "released_ts" {
            record_releases(db.conn(), key, &first.slug, &first.session)?;
        }
        Ok(())
    })
}

/// One session's wait set on one ticket: tell it again when released but not told; else record which facts hold now,
/// and release and tell it once all do. Its slug joins `out` as each step lands, so a failed notice still counts the
/// release.
async fn settle_group(
    s: &super::Swarm,
    key: &str,
    group: &[ReleaseRow],
    probes: &Probes,
    ship: &Ship,
    exec: &std::sync::Arc<dyn Exec>,
    out: &mut Released,
) -> Result<(), Error> {
    let Some(first) = group.first() else {
        return Ok(());
    };
    if group.iter().all(|r| r.woken_ts.is_some()) {
        return Ok(());
    }
    let now = s.now();
    if group.iter().any(|r| r.released_ts.is_some()) {
        let evidence: Vec<String> = group
            .iter()
            .map(|r| r.evidence.clone().unwrap_or_default())
            .collect();
        release_notice(s, first, &evidence).await?;
        stamp_set(&s.db(), key, first, "woken_ts", now)?;
        out.woken.push(first.slug.clone());
        return Ok(());
    }
    for r in group.iter().filter(|r| r.held_ts.is_none()) {
        let evidence = held_by(r, probes, ship, exec).await;
        let db = s.db();
        let set = |assignments: &str, values: &[&dyn rusqlite::ToSql]| -> Result<(), Error> {
            let mut params: Vec<&dyn rusqlite::ToSql> = values.to_vec();
            let key: &dyn rusqlite::ToSql = &key;
            params.extend([key, &r.slug, &r.session, &r.kind, &r.target]);
            db.conn().execute(
                &format!(
                    "UPDATE waits SET {assignments} WHERE workspace=? AND slug=? AND session=? AND kind=? AND target=?"
                ),
                params.as_slice(),
            )?;
            Ok(())
        };
        if let Some(evidence) = evidence {
            set("held_ts=?, evidence=?", &[&now, &evidence])?;
        } else if probes.attempted.contains_key(&r.target)
            || probes.sha_held.contains_key(&r.target)
        {
            set("checked_ts=?", &[&now])?;
        }
    }
    let all: Vec<(Option<f64>, Option<String>)> = {
        let db = s.db();
        let mut stmt = db.conn().prepare(
            "SELECT held_ts, evidence FROM waits WHERE workspace=? AND slug=? AND session=?",
        )?;
        stmt.query_map([key, first.slug.as_str(), first.session.as_str()], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    if all.iter().any(|(held, _)| held.is_none()) {
        return Ok(());
    }
    stamp_set(&s.db(), key, first, "released_ts", now)?;
    out.released.push(first.slug.clone());
    let evidence: Vec<String> = all
        .into_iter()
        .map(|(_, e)| e.unwrap_or_default())
        .collect();
    release_notice(s, first, &evidence).await?;
    stamp_set(&s.db(), key, first, "woken_ts", now)?;
    out.woken.push(first.slug.clone());
    Ok(())
}

/// One workspace's waits: drop the sets of a ticket that is closed, gone or held by someone else; read each unheld
/// fact at most once per `WAIT_TTL_SECONDS`, `PR_BATCH` of them a pass; release, then tell, every set whose facts all
/// hold. A set already released and not yet told is told again: an earlier notice failed.
pub async fn release_waits(
    s: &super::Swarm,
    key: &str,
    exec: &std::sync::Arc<dyn Exec>,
) -> Result<Released, Error> {
    let now = s.now();
    let ship = Ship::of(&s.env, &s.github).await;
    let rows: Vec<ReleaseRow> = {
        let db = s.db();
        db.conn().execute(
            "DELETE FROM waits WHERE workspace=? AND NOT EXISTS (
               SELECT 1 FROM subjects s WHERE s.workspace=waits.workspace AND s.slug=waits.slug
                 AND s.session=waits.session AND s.closed_ts IS NULL)",
            [key],
        )?;
        let mut stmt = db.conn().prepare(
            "SELECT w.slug, w.session, w.kind, w.target, w.checked_ts, w.held_ts, w.evidence,
                    w.released_ts, w.woken_ts, s.title
               FROM waits w JOIN subjects s ON s.workspace=w.workspace AND s.slug=w.slug
              WHERE w.workspace=? AND s.closed_ts IS NULL AND s.session=w.session
              ORDER BY w.slug, w.kind, w.target",
        )?;
        stmt.query_map([key], |r| {
            Ok(ReleaseRow {
                slug: r.get(0)?,
                session: r.get(1)?,
                kind: r.get(2)?,
                target: r.get(3)?,
                checked_ts: r.get(4)?,
                held_ts: r.get(5)?,
                evidence: r.get(6)?,
                released_ts: r.get(7)?,
                woken_ts: r.get(8)?,
                title: r.get(9)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?
    };
    let (pr_targets, sha_targets) = due_targets(&rows, now);
    let mut probes = probe_targets(key, pr_targets, sha_targets, exec, &s.github, &ship).await;
    // A pull request merged in a train is closed on GitHub with a comment: it is merged all the same.
    let in_trains = crate::merge::train::merged_in_train_commits(&s.db(), key)?;
    for (target, read) in &mut probes.attempted {
        let closed = read
            .as_ref()
            .is_some_and(|(state, _)| *state == overlord_core::github::PrState::Closed);
        if let Some(sha) = in_trains.get(&target.to_lowercase()).filter(|_| closed) {
            *read = Some((overlord_core::github::PrState::Merged, Some(sha.clone())));
        }
    }
    let mut groups: Vec<Vec<ReleaseRow>> = Vec::new();
    for row in rows {
        match groups.iter_mut().find(|g| {
            g.first()
                .is_some_and(|f| f.session == row.session && f.slug == row.slug)
        }) {
            Some(group) => group.push(row),
            None => groups.push(vec![row]),
        }
    }
    let mut out = Released::default();
    for group in &groups {
        if let Err(e) = settle_group(s, key, group, &probes, &ship, exec, &mut out).await {
            let slug = group.first().map_or("", |f| f.slug.as_str());
            tracing::info!("waits: {key} {slug}: {}", e.message());
        }
    }
    Ok(out)
}

/// Every workspace's waits, in the boot loop's order.
pub async fn release_all(
    s: &super::Swarm,
    exec: &std::sync::Arc<dyn Exec>,
) -> Result<Released, Error> {
    let mut all = Released::default();
    let keys = crate::store::workspaces::workspace_keys(&s.db())?;
    for key in keys {
        let out = release_waits(s, &key, exec).await?;
        all.released.extend(out.released);
        all.woken.extend(out.woken);
    }
    Ok(all)
}

/// The boot loop's `waits` pass: `gh` and `git` through `exec`.
#[derive(Debug, Clone)]
pub struct WaitsPass {
    exec: std::sync::Arc<dyn Exec>,
}

impl WaitsPass {
    pub fn new(exec: std::sync::Arc<dyn Exec>) -> WaitsPass {
        WaitsPass { exec }
    }
}

impl crate::daemon::boot::Pass for WaitsPass {
    fn run<'a>(&'a mut self, s: &'a super::Swarm) -> crate::rpc::backend::BoxFuture<'a, ()> {
        Box::pin(async move {
            let out = release_all(s, &self.exec).await?;
            if !out.released.is_empty() {
                tracing::info!("overlordd: waits: {}", out.released.join(", "));
            }
            Ok(())
        })
    }
}
