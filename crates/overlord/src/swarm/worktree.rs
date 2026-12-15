//! Ticket worktrees, without `removeWorktree` (the cut `subject worktree-rm`): one git worktree per ticket on
//! `feat/<slug>`, made by the host's worktree command (`worktree.command`, `OVERLORD_WORKTREE_COMMAND` in
//! overlordd.json) when it names one, else by `git worktree add` under `<worktree.root>/<repo>/<slug>`. A ticket lives
//! in its own checkout, so two tickets never meet in one tree and the shared checkout is nobody's cwd.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::Duration;

use overlord_core::exec::{Call, Exec};
use overlord_core::json::{js_trim, repr};
use overlord_core::physical_path::physical_path;
use overlord_core::{Env, Error};
use regex::Regex;

use super::repo::{GIT_TIMEOUT, run_git};
use crate::config::daemon::daemon_setting;
use crate::locks::lock;

/// The fetch refspec that maps every branch: a normal clone has it, a `--single-branch` one (overlord's) does not.
const ALL_BRANCHES: &str = "+refs/heads/*:refs/remotes/origin/*";

static SLUG: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"^[a-z0-9][a-z0-9._-]*$").ok());

/// The exact refspec an older overlord wrote for a ticket branch, `+refs/heads/feat/<slug>:refs/remotes/origin/…`.
static EXACT_TICKET_REFSPEC: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"^\+refs/heads/(feat/[^*:]+):refs/remotes/origin/(feat/[^*:]+)$").ok()
});

/// One lock per repository (by its physical path): every git call that writes the shared clone's `.git/config` or
/// refs for a ticket's worktree runs under it, so parallel dispatches on one repo never meet git's own
/// `could not lock config file`. Process-wide, as git's own lock is: every [`super::Swarm`] of the process shares it. An
/// entry lives while a [`RepoLock`] of it does.
static REPO_LOCKS: LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// A handle on one repository's lock; the last handle dropped takes its entry out of [`REPO_LOCKS`].
struct RepoLock {
    key: PathBuf,
    mutex: Arc<Mutex<()>>,
}

impl RepoLock {
    fn hold(&self) -> MutexGuard<'_, ()> {
        lock(&self.mutex)
    }
}

impl Drop for RepoLock {
    fn drop(&mut self) {
        let mut locks = lock(&REPO_LOCKS);
        // Under REPO_LOCKS no handle is being made: two references are the map's and this one.
        if Arc::strong_count(&self.mutex) == 2 {
            locks.remove(&self.key);
        }
    }
}

fn repo_lock(repo: &str) -> RepoLock {
    let key = physical_path(Path::new(repo));
    let mutex = Arc::clone(lock(&REPO_LOCKS).entry(key.clone()).or_default());
    RepoLock { key, mutex }
}

/// One git call's answer, trimmed.
struct Git {
    code: i32,
    out: String,
    err: String,
}

fn git(exec: &dyn Exec, dir: &str, args: &[&str]) -> Git {
    let ran = run_git(exec, dir, args, GIT_TIMEOUT);
    Git {
        code: ran.code,
        out: js_trim(&ran.out).to_owned(),
        err: js_trim(&ran.err).to_owned(),
    }
}

/// Where the built-in puts worktrees: `worktree.root` (`OVERLORD_WORKTREES`, overlordd.json, else the environment),
/// else `~/.herdr/worktrees`.
pub fn worktrees_root(env: &Env) -> Result<PathBuf, Error> {
    Ok(daemon_setting(env, WORKTREES_ROOT)?
        .map_or_else(|| env.home().join(WORKTREES_ROOT_DEFAULT), PathBuf::from))
}

/// The variable `worktree.root` stands for.
pub const WORKTREES_ROOT: &str = "OVERLORD_WORKTREES";
/// `worktree.root` unset, under the home directory.
pub const WORKTREES_ROOT_DEFAULT: &str = ".herdr/worktrees";
/// The variable `worktree.command` stands for.
pub const WORKTREE_COMMAND: &str = "OVERLORD_WORKTREE_COMMAND";
/// Ceiling on one run of the worktree command: a hung command costs a dispatch this, never a hang.
pub const WORKTREE_COMMAND_TIMEOUT: Duration = Duration::from_secs(120);
/// The words a worktree command may hold; `{branch}` is required.
pub const PLACEHOLDERS: [&str; 5] = ["branch", "base", "repo", "slug", "path"];

/// A worktree command's words, checked: split on white space (no shell, no quoting), every `{name}` one of
/// [`PLACEHOLDERS`], `{branch}` among them.
pub fn parse_command(text: &str) -> Result<Vec<String>, Error> {
    let words: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
    if words.is_empty() {
        return Err(Error::refused("worktree.command is empty"));
    }
    let mut has_branch = false;
    for word in &words {
        let mut rest = word.as_str();
        while let Some(open) = rest.find('{') {
            let after = rest.get(open + 1..).unwrap_or("");
            let Some(close) = after.find('}') else {
                return Err(Error::refused(format!(
                    "worktree.command: {} opens a {{ it never closes",
                    repr(word)
                )));
            };
            let name = after.get(..close).unwrap_or("");
            if !PLACEHOLDERS.contains(&name) {
                return Err(Error::refused(format!(
                    "worktree.command: {{{name}}} is none of {}",
                    PLACEHOLDERS.map(|p| format!("{{{p}}}")).join(" ")
                )));
            }
            has_branch |= name == "branch";
            rest = after.get(close + 1..).unwrap_or("");
        }
    }
    if !has_branch {
        return Err(Error::refused(
            "worktree.command must name {branch}, the branch the worktree checks out",
        ));
    }
    Ok(words)
}

/// `words` with each placeholder replaced by its value.
fn fill(words: &[String], values: &[(&str, &str)]) -> Vec<String> {
    words
        .iter()
        .map(|word| {
            values.iter().fold(word.clone(), |acc, (name, value)| {
                acc.replace(&format!("{{{name}}}"), value)
            })
        })
        .collect()
}

/// The path a worktree command printed: its last non-empty stdout line, a relative one against the repo.
pub fn printed_path(out: &str, repo: &str) -> Option<PathBuf> {
    let line = out.lines().map(str::trim).rfind(|l| !l.is_empty())?;
    let path = Path::new(line);
    Some(if path.is_absolute() {
        path.to_path_buf()
    } else {
        Path::new(repo).join(path)
    })
}

/// The last lines of a command's stderr, for a refusal.
fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines
        .get(lines.len().saturating_sub(5)..)
        .unwrap_or_default()
        .join("\n")
}

/// `path` inside `root`, or equal to it, links resolved: the check that keeps a session out of the shared checkout.
pub fn inside(path: &Path, root: &Path) -> bool {
    physical_path(path).starts_with(physical_path(root))
}

/// The work tree root of `given`, refused unless it is one: never the caller's directory, never a bare folder.
pub fn work_tree_root(exec: &dyn Exec, given: &str) -> Result<String, Error> {
    let top = git(exec, given, &["rev-parse", "--show-toplevel"]);
    if top.code != 0 {
        return Err(Error::refused(format!(
            "{given} is not a git work tree: {}",
            top.err
        )));
    }
    Ok(top.out)
}

/// A ticket's worktree: where it is, its branch, the shared checkout it belongs to, and the commit it was cut from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Worktree {
    /// The commit the branch was cut from: the remote's default branch, `origin/HEAD`, as fetched.
    pub base: String,
    pub branch: String,
    pub path: String,
    pub repo: String,
}

/// The remote's default branch (`origin/HEAD`) and its commit. With `fetch`, the remote is asked which branch that is
/// and that branch is fetched; a failed fetch keeps what was last fetched. Refused when `origin/HEAD` does not
/// resolve: a ticket is never cut from whatever branch the checkout sits on.
fn origin_default(exec: &dyn Exec, repo: &str, fetch: bool) -> Result<(String, String), Error> {
    if fetch {
        git(exec, repo, &["remote", "set-head", "origin", "--auto"]);
    }
    let r = git(exec, repo, &["rev-parse", "--abbrev-ref", "origin/HEAD"]);
    if r.code != 0 || !r.out.starts_with("origin/") || r.out == "origin/HEAD" {
        return Err(Error::refused(format!(
            "{repo} has no origin/HEAD, so its default branch is unknown: run `git -C {repo} remote set-head origin --auto`"
        )));
    }
    if fetch && let Some(branch) = r.out.strip_prefix("origin/") {
        git(exec, repo, &["fetch", "--quiet", "origin", branch]);
    }
    let sha = git(
        exec,
        repo,
        &["rev-parse", "--verify", &format!("{}^{{commit}}", r.out)],
    );
    if sha.code != 0 {
        return Err(Error::refused(format!(
            "{repo}'s default branch {} names no commit: {}",
            r.out, sha.err
        )));
    }
    Ok((r.out, sha.out))
}

/// The fetch refspec that maps `branch`: a pattern (`feat/<slug>*`), never the exact one `git remote set-branches`
/// writes, since git fails a whole fetch when an exact refspec's branch is missing (the merge queue deletes it).
fn branch_refspec(branch: &str) -> String {
    format!("+refs/heads/{branch}*:refs/remotes/origin/{branch}*")
}

/// Run each git step, refusing at the first one git refuses with `what`'s words.
fn steps(exec: &dyn Exec, repo: &str, all: &[Vec<String>], what: &str) -> Result<(), Error> {
    for step in all {
        let args: Vec<&str> = step.iter().map(String::as_str).collect();
        let done = git(exec, repo, &args);
        if done.code != 0 {
            return Err(Error::refused(format!(
                "{what}: git {}: {}",
                step.join(" "),
                done.err
            )));
        }
    }
    Ok(())
}

fn owned(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

/// Rewrite each exact ticket refspec an older overlord left to [`branch_refspec`]'s pattern; every other refspec is
/// the owner's, left as it is.
fn heal_ticket_refspecs(exec: &dyn Exec, repo: &str, refspecs: &[String]) -> Result<(), Error> {
    let Some(exact) = EXACT_TICKET_REFSPEC.as_ref() else {
        return Ok(());
    };
    let mut seen: Vec<&String> = Vec::new();
    for refspec in refspecs {
        if seen.contains(&refspec) {
            continue;
        }
        seen.push(refspec);
        let Some(caps) = exact.captures(refspec) else {
            continue;
        };
        let (Some(branch), Some(tracking)) = (caps.get(1), caps.get(2)) else {
            continue;
        };
        if branch.as_str() != tracking.as_str() {
            continue;
        }
        let branch = branch.as_str();
        let mut all = vec![owned(&[
            "config",
            "--fixed-value",
            "--unset-all",
            "remote.origin.fetch",
            refspec,
        ])];
        if !refspecs.contains(&branch_refspec(branch)) {
            all.push(owned(&[
                "config",
                "--add",
                "remote.origin.fetch",
                &branch_refspec(branch),
            ]));
        }
        steps(exec, repo, &all, &format!("cannot heal {refspec}"))?;
    }
    Ok(())
}

/// Make `branch` track `origin/<branch>` before it is ever pushed, so a bare `git push --force-with-lease` works in
/// its worktree: the branch's own refspec (unless every branch is mapped already) and its upstream. A clone with no
/// `origin` has nothing to track.
fn track_remote_branch(exec: &dyn Exec, repo: &str, branch: &str) -> Result<(), Error> {
    if git(exec, repo, &["remote", "get-url", "origin"]).code != 0 {
        return Ok(());
    }
    let fetched = git(exec, repo, &["config", "--get-all", "remote.origin.fetch"]);
    let refspecs: Vec<String> = fetched.out.split('\n').map(str::to_owned).collect();
    heal_ticket_refspecs(exec, repo, &refspecs)?;
    let mut all = Vec::new();
    if !(refspecs.iter().any(|r| r == ALL_BRANCHES) || refspecs.contains(&branch_refspec(branch))) {
        all.push(owned(&[
            "config",
            "--add",
            "remote.origin.fetch",
            &branch_refspec(branch),
        ]));
    }
    all.push(owned(&[
        "config",
        &format!("branch.{branch}.remote"),
        "origin",
    ]));
    all.push(owned(&[
        "config",
        &format!("branch.{branch}.merge"),
        &format!("refs/heads/{branch}"),
    ]));
    steps(
        exec,
        repo,
        &all,
        &format!("cannot make {branch} track origin/{branch}"),
    )
}

/// Undo [`track_remote_branch`] once the branch is gone. Best effort.
fn untrack_remote_branch(exec: &dyn Exec, repo: &str, branch: &str) {
    for refspec in [
        branch_refspec(branch),
        format!("+refs/heads/{branch}:refs/remotes/origin/{branch}"),
    ] {
        git(
            exec,
            repo,
            &[
                "config",
                "--fixed-value",
                "--unset-all",
                "remote.origin.fetch",
                &refspec,
            ],
        );
    }
    git(
        exec,
        repo,
        &["update-ref", "-d", &format!("refs/remotes/origin/{branch}")],
    );
}

/// The branch a ticket's work is on, in its worktree and on GitHub.
pub fn ticket_branch(slug: &str) -> String {
    format!("feat/{slug}")
}

/// The old name, kept for importers another ticket is editing (`cli/merge.rs`, `swarm/pr_facts.rs`).
pub use self::ticket_branch as subject_branch;

/// Create the ticket's worktree and branch, cut from the remote's default branch, tracking `origin/<branch>`: by the
/// host's `worktree.command` when it names one, else `git worktree add` under [`worktrees_root`]. With `fetch`, the
/// default branch is fetched first. Refused, leaving no worktree or branch behind, when the branch already exists,
/// when the command fails, or when what it printed is not a worktree of this repo on that branch at that base.
pub fn ticket_worktree(
    exec: &dyn Exec,
    env: &Env,
    repo_given: &str,
    slug: &str,
    fetch: bool,
) -> Result<Worktree, Error> {
    if !SLUG.as_ref().is_some_and(|re| re.is_match(slug)) {
        return Err(Error::refused(format!(
            "refusing slug {}: a directory name is letters, digits, . _ -",
            serde_json::Value::from(slug)
        )));
    }
    let command = daemon_setting(env, WORKTREE_COMMAND)?
        .map(|text| parse_command(&text))
        .transpose()?;
    let repo = work_tree_root(exec, repo_given)?;
    let repo_handle = repo_lock(&repo);
    let _held = repo_handle.hold();
    let base_name = Path::new(&repo)
        .file_name()
        .map_or_default(|n| n.to_string_lossy().into_owned());
    let path = worktrees_root(env)?.join(base_name).join(slug);
    let path_text = path.to_string_lossy().into_owned();
    if command.is_none() && inside(&path, Path::new(&repo)) {
        return Err(Error::refused(format!(
            "the worktree of {slug} would be {path_text}, inside the shared checkout {repo}: set worktree.root outside it"
        )));
    }
    let (_, base) = origin_default(exec, &repo, fetch)?;
    let branch = ticket_branch(slug);
    if git(
        exec,
        &repo,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )
    .code
        == 0
    {
        return Err(Error::refused(format!(
            "branch {branch} already exists in {repo}: pick another slug, or delete the branch"
        )));
    }
    let path_text = match command {
        None => add_with_git(exec, &repo, &branch, &base, path_text)?,
        Some(words) => add_with_command(exec, &repo, &words, slug, &branch, &base, path_text)?,
    };
    let worktree = Worktree {
        base,
        branch,
        path: path_text,
        repo,
    };
    if let Err(e) = track_remote_branch(exec, &worktree.repo, &worktree.branch) {
        discard_worktree_held(exec, &worktree);
        return Err(e);
    }
    Ok(worktree)
}

/// `git worktree add` of `branch` at `path`, cut from `base`. The path.
fn add_with_git(
    exec: &dyn Exec,
    repo: &str,
    branch: &str,
    base: &str,
    path: String,
) -> Result<String, Error> {
    let added = git(exec, repo, &["worktree", "add", "-b", branch, &path, base]);
    if added.code != 0 {
        return Err(Error::refused(format!(
            "cannot create {path}: {}",
            added.err
        )));
    }
    Ok(path)
}

/// The host's worktree command `words`, filled for this ticket, makes the worktree. The path it printed; a refusal
/// leaves no worktree or branch of its own behind.
fn add_with_command(
    exec: &dyn Exec,
    repo: &str,
    words: &[String],
    slug: &str,
    branch: &str,
    base: &str,
    path: String,
) -> Result<String, Error> {
    let argv = fill(
        words,
        &[
            ("branch", branch),
            ("base", base),
            ("repo", repo),
            ("slug", slug),
            ("path", &path),
        ],
    );
    // The worktrees there before: the printed path must not be one, and a refused command takes back only what is
    // provably its own (the `{path}` it was given or the path it printed, when new) and the ticket's branch, never a
    // worktree or branch another dispatch or session made meanwhile.
    let Some(before) = worktrees_of(exec, repo) else {
        return Err(Error::refused(format!(
            "cannot list the worktrees of {repo}, so a worktree command could not be checked"
        )));
    };
    run_command(exec, repo, &argv, branch, base, &before).map_err(|(e, printed)| {
        take_back(exec, repo, &before, &[Some(path), printed]);
        drop_branch(exec, repo, branch, &before);
        e
    })
}

/// Run the worktree command `argv` in `repo` and check what it printed: a directory that is the top of a worktree of
/// `repo` not among `before`, outside it, on `branch` at `base`. The path, absolute; a refusal names the path printed,
/// when there was one.
fn run_command(
    exec: &dyn Exec,
    repo: &str,
    argv: &[String],
    branch: &str,
    base: &str,
    before: &[String],
) -> Result<String, (Error, Option<String>)> {
    let shown = argv.join(" ");
    let ran = exec.run(
        &Call::new(argv.to_vec())
            .cwd(repo)
            .timeout(WORKTREE_COMMAND_TIMEOUT),
    );
    if ran.timed_out {
        return Err((
            Error::refused(format!(
                "worktree.command `{shown}` did not finish within {}s",
                WORKTREE_COMMAND_TIMEOUT.as_secs()
            )),
            None,
        ));
    }
    if ran.code != 0 {
        return Err((
            Error::refused(format!(
                "worktree.command `{shown}` failed (exit {}): {}",
                ran.code,
                tail(&ran.err)
            )),
            None,
        ));
    }
    let Some(path) = printed_path(&ran.out, repo) else {
        return Err((
            Error::refused(format!(
                "worktree.command `{shown}` printed no path: its last stdout line must be the worktree's"
            )),
            None,
        ));
    };
    let path_text = path.to_string_lossy().into_owned();
    match verify_printed(exec, repo, &shown, &path, branch, base, before) {
        Ok(()) => Ok(path_text),
        Err(e) => Err((e, Some(path_text))),
    }
}

/// What [`run_command`] checks of the path its command printed.
fn verify_printed(
    exec: &dyn Exec,
    repo: &str,
    shown: &str,
    path: &Path,
    branch: &str,
    base: &str,
    before: &[String],
) -> Result<(), Error> {
    let path_text = path.to_string_lossy().into_owned();
    let wrong = |why: &str| {
        Error::refused(format!(
            "worktree.command `{shown}` printed {path_text}, {why}"
        ))
    };
    if !path.is_dir() {
        return Err(wrong("which is no directory"));
    }
    if inside(path, Path::new(repo)) {
        return Err(wrong(&format!("inside the shared checkout {repo}")));
    }
    if before.iter().any(|w| same_path(w, &path_text)) {
        return Err(wrong("which was a worktree already"));
    }
    let top = git(exec, &path_text, &["rev-parse", "--show-toplevel"]);
    if top.code != 0 || physical_path(Path::new(&top.out)) != physical_path(path) {
        return Err(wrong("which is not the top of a git work tree"));
    }
    let common = |dir: &str| {
        let c = git(
            exec,
            dir,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        );
        (c.code == 0).then(|| physical_path(Path::new(&c.out)))
    };
    if common(&path_text).is_none() || common(&path_text) != common(repo) {
        return Err(wrong(&format!("which is not a worktree of {repo}")));
    }
    let head = git(exec, &path_text, &["symbolic-ref", "--quiet", "HEAD"]);
    if head.out != format!("refs/heads/{branch}") {
        return Err(wrong(&format!("which is not on {branch}")));
    }
    if git(exec, &path_text, &["rev-parse", "HEAD"]).out != base {
        return Err(wrong(&format!(
            "whose {branch} is not at the default branch's {base}"
        )));
    }
    Ok(())
}

/// Remove `branch` and every worktree of `repo` checked out on it that is not among `before`: what a failed worktree
/// command left. A worktree of `before` on the branch (one the command reused) stays, and so does the branch it holds.
/// Best effort.
fn drop_branch(exec: &dyn Exec, repo: &str, branch: &str, before: &[String]) {
    let listed = git(exec, repo, &["worktree", "list", "--porcelain"]);
    let want = format!("branch refs/heads/{branch}");
    let mut at: Option<&str> = None;
    let mut kept = false;
    for line in listed.out.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            at = Some(path);
        } else if line == want
            && let Some(path) = at
        {
            if before.iter().any(|w| same_path(w, path)) {
                kept = true;
            } else {
                git(exec, repo, &["worktree", "remove", "--force", path]);
            }
        }
    }
    if !kept {
        git(exec, repo, &["branch", "-D", branch]);
    }
}

/// The worktree paths `git worktree list` shows for `repo`; `None` when git cannot list them.
fn worktrees_of(exec: &dyn Exec, repo: &str) -> Option<Vec<String>> {
    let listed = git(exec, repo, &["worktree", "list", "--porcelain"]);
    (listed.code == 0).then(|| {
        listed
            .out
            .lines()
            .filter_map(|l| l.strip_prefix("worktree ").map(str::to_owned))
            .collect()
    })
}

/// Whether two paths name one directory, links resolved.
fn same_path(a: &str, b: &str) -> bool {
    physical_path(Path::new(a)) == physical_path(Path::new(b))
}

/// Remove each of `candidates` that is a worktree of `repo` now and was not in `before`: the worktree a refused command
/// provably made, never another. Best effort: an unreadable list takes back nothing.
fn take_back(exec: &dyn Exec, repo: &str, before: &[String], candidates: &[Option<String>; 2]) {
    let now = worktrees_of(exec, repo).unwrap_or_default();
    for path in candidates.iter().flatten() {
        if now.iter().any(|w| same_path(w, path)) && !before.iter().any(|w| same_path(w, path)) {
            git(exec, repo, &["worktree", "remove", "--force", path]);
        }
    }
}

/// Take back a worktree [`ticket_worktree`] just made, branch included, when the dispatch that asked for it sent
/// nothing. Best effort: the caller's own error is the one to report.
pub fn discard_worktree(exec: &dyn Exec, w: &Worktree) {
    let repo_handle = repo_lock(&w.repo);
    let _held = repo_handle.hold();
    discard_worktree_held(exec, w);
}

/// [`discard_worktree`] for a caller that holds the repo's lock.
fn discard_worktree_held(exec: &dyn Exec, w: &Worktree) {
    git(exec, &w.repo, &["worktree", "remove", "--force", &w.path]);
    drop_branch(exec, &w.repo, &w.branch, &[]);
    untrack_remote_branch(exec, &w.repo, &w.branch);
}

/// What [`remove_clean_worktree`] did with a closed ticket's worktree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorktreeRemoval {
    /// Clean, so removed (`git worktree remove`); its branch and commits stay.
    Removed,
    /// Kept: it holds uncommitted or untracked changes, the first few of `git status --porcelain` here.
    Dirty(String),
    /// Kept: not a linked worktree `repo` lists (the repository's own checkout, another repository's, already gone).
    NotLinked,
    /// Kept: git could not say or could not remove it, why here.
    Failed(String),
}

/// How many `git status` lines [`WorktreeRemoval::Dirty`] names.
const DIRTY_LINES: usize = 3;

/// Remove `path`, a linked worktree of `repo`, when it is clean: nothing uncommitted and nothing untracked (ignored
/// files, the build output among them, do not count). Never forced: git itself refuses a dirty one too. The branch is
/// kept, so its commits stay reachable. Under the repository's lock, as every other worktree change.
pub fn remove_clean_worktree(exec: &dyn Exec, repo: &str, path: &str) -> WorktreeRemoval {
    let repo_handle = repo_lock(repo);
    let _held = repo_handle.hold();
    let Some(listed) = worktrees_of(exec, repo) else {
        return WorktreeRemoval::Failed(format!("git lists no worktree of {repo}"));
    };
    if same_path(path, repo) || !listed.iter().any(|w| same_path(w, path)) {
        return WorktreeRemoval::NotLinked;
    }
    let status = git(
        exec,
        path,
        &["status", "--porcelain", "--untracked-files=all"],
    );
    if status.code != 0 {
        return WorktreeRemoval::Failed(format!("git status: {}", tail(&status.err)));
    }
    if !status.out.is_empty() {
        let lines: Vec<&str> = status.out.lines().take(DIRTY_LINES).collect();
        return WorktreeRemoval::Dirty(lines.join(", "));
    }
    let removed = git(exec, repo, &["worktree", "remove", path]);
    if removed.code != 0 {
        return WorktreeRemoval::Failed(format!("git worktree remove: {}", tail(&removed.err)));
    }
    WorktreeRemoval::Removed
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use std::sync::Mutex;

    use overlord_core::RealExec;
    use overlord_core::exec::Ran;

    use super::*;

    #[test]
    fn a_repository_s_lock_entry_lives_while_a_handle_does_and_handles_share_one_lock() {
        let repo = "/nonexistent/overlord-repo-lock-entry-test";
        let key = physical_path(Path::new(repo));
        let first = repo_lock(repo);
        let second = repo_lock(repo);
        assert!(Arc::ptr_eq(&first.mutex, &second.mutex));
        drop(first);
        assert!(lock(&REPO_LOCKS).contains_key(&key));
        drop(second);
        assert!(!lock(&REPO_LOCKS).contains_key(&key));
    }

    /// What [`Faulty`] does to the call whose argv holds its needle.
    enum Fault {
        /// Answers exit 1 saying `injected`, without running it.
        Fail,
    }

    /// A real exec that records every call and misbehaves on the one whose joined argv holds `needle`.
    struct Faulty {
        real: RealExec,
        needle: &'static str,
        fault: Fault,
        calls: Mutex<Vec<String>>,
    }

    impl Faulty {
        fn new(f: &Fx, needle: &'static str, fault: Fault) -> Faulty {
            Faulty {
                real: RealExec::new(f.env.clone()),
                needle,
                fault,
                calls: Mutex::new(Vec::new()),
            }
        }

        fn called(&self, part: &str) -> bool {
            self.calls.lock().unwrap().iter().any(|c| c.contains(part))
        }
    }

    impl std::fmt::Debug for Faulty {
        fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            out.write_str("Faulty")
        }
    }

    impl Exec for Faulty {
        fn run(&self, call: &Call) -> Ran {
            let joined = call.argv.join(" ");
            self.calls.lock().unwrap().push(joined.clone());
            if !joined.contains(self.needle) {
                return self.real.run(call);
            }
            match self.fault {
                Fault::Fail => Ran {
                    code: 1,
                    err: "injected".to_owned(),
                    ..Ran::default()
                },
            }
        }

        fn run_async<'a>(
            &'a self,
            call: &'a Call,
        ) -> std::pin::Pin<Box<dyn Future<Output = Ran> + Send + 'a>> {
            Box::pin(std::future::ready(self.run(call)))
        }
    }

    struct Fx {
        _tmp: tempfile::TempDir,
        dir: PathBuf,
        repo: String,
        env: Env,
        exec: RealExec,
    }

    fn sh(exec: &RealExec, dir: &str, args: &[&str]) -> String {
        let g = git(exec, dir, args);
        assert_eq!(g.code, 0, "git {args:?}: {}", g.err);
        g.out
    }

    fn commit(exec: &RealExec, dir: &str, msg: &str) {
        sh(
            exec,
            dir,
            &[
                "-c",
                "user.email=t@w",
                "-c",
                "user.name=t",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                msg,
            ],
        );
    }

    fn fx() -> Fx {
        let tmp = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(tmp.path()).unwrap();
        let repo = dir.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        // Its own overlordd.json, absent: the host's worktree command never reaches a test.
        let env = Env::for_tests()
            .with(
                "OVERLORD_WORKTREES",
                dir.join("worktrees").to_string_lossy(),
            )
            .with(
                "OVERLORD_DAEMON_CONFIG",
                dir.join("overlordd.json").to_string_lossy(),
            )
            .without(WORKTREE_COMMAND);
        let exec = RealExec::new(env.clone());
        let r = repo.to_string_lossy().into_owned();
        // `main` whatever the host's `init.defaultBranch`: a CI runner's git starts on `master`.
        sh(&exec, &r, &["init", "-q", "-b", "main"]);
        commit(&exec, &r, "init");
        sh(
            &exec,
            &r,
            &["update-ref", "refs/remotes/origin/main", "HEAD"],
        );
        sh(
            &exec,
            &r,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        );
        Fx {
            _tmp: tmp,
            dir,
            repo: r,
            env,
            exec,
        }
    }

    #[test]
    fn cuts_feat_slug_from_origin_main_under_the_worktrees_root() {
        let f = fx();
        let wt = ticket_worktree(&f.exec, &f.env, &f.repo, "fix-panel", false).unwrap();
        assert_eq!(wt.branch, "feat/fix-panel");
        assert_eq!(
            wt.path,
            f.dir.join("worktrees/repo/fix-panel").to_string_lossy()
        );
        assert_eq!(wt.base, sh(&f.exec, &f.repo, &["rev-parse", "origin/main"]));
        assert_eq!(
            sh(&f.exec, &wt.path, &["rev-parse", "--abbrev-ref", "HEAD"]),
            "feat/fix-panel"
        );
        // A second cut of the same slug is refused.
        assert!(ticket_worktree(&f.exec, &f.env, &f.repo, "fix-panel", false).is_err());
    }

    fn no_branch(f: &Fx, branch: &str) -> bool {
        sh(&f.exec, &f.repo, &["branch", "--list", branch]).is_empty()
    }

    #[test]
    fn a_worktree_command_answers_the_path_it_printed_and_a_refused_one_leaves_nothing_behind() {
        use std::os::unix::fs::PermissionsExt as _;
        let f = fx();
        let base = sh(&f.exec, &f.repo, &["rev-parse", "origin/main"]);
        let script = f.dir.join("mk.sh");
        std::fs::write(
            &script,
            "#!/bin/sh\ngit worktree add -q -b \"$1\" \"$2\" \"$3\" >&2 && echo \"$2\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let printed = f.dir.join("wt/printed").to_string_lossy().into_owned();
        let words = parse_command(&format!(
            "{} {{branch}} {{path}} {{base}}",
            script.display()
        ))
        .unwrap();
        let path = add_with_command(
            &f.exec,
            &f.repo,
            &words,
            "printed",
            "feat/printed",
            &base,
            printed.clone(),
        )
        .unwrap();
        assert_eq!(path, printed);
        assert!(!no_branch(&f, "feat/printed"));
        // The same worktree, made by a command that prints nothing: refused, and its worktree and branch taken back.
        let silent = f.dir.join("wt/silent").to_string_lossy().into_owned();
        let words = parse_command("git worktree add -q -b {branch} {path} {base}").unwrap();
        let refused = add_with_command(
            &f.exec,
            &f.repo,
            &words,
            "silent",
            "feat/silent",
            &base,
            silent.clone(),
        )
        .unwrap_err();
        assert!(
            refused.message().contains("printed no path"),
            "{}",
            refused.message()
        );
        assert!(!Path::new(&silent).exists());
        assert!(no_branch(&f, "feat/silent"));
    }

    #[test]
    fn a_command_parses_its_placeholders_and_refuses_unknown_ones() {
        assert_eq!(
            parse_command("  wt --no-cd {branch}   {base} ").unwrap(),
            ["wt", "--no-cd", "{branch}", "{base}"]
        );
        assert!(parse_command("mk {path}:{branch}").is_ok());
        for bad in ["", "   ", "wt {base}", "wt {branch} {nope}", "wt {branch"] {
            assert!(parse_command(bad).is_err(), "{bad}");
        }
        assert_eq!(
            fill(
                &parse_command("mk {repo}/x {branch}").unwrap(),
                &[("repo", "/r s"), ("branch", "feat/a")]
            ),
            ["mk", "/r s/x", "feat/a"]
        );
    }

    #[test]
    fn the_printed_path_is_the_last_non_empty_line_against_the_repo() {
        assert_eq!(
            printed_path("noise\n/w/a\n\n", "/r"),
            Some(PathBuf::from("/w/a"))
        );
        assert_eq!(printed_path("rel/a", "/r"), Some(PathBuf::from("/r/rel/a")));
        assert_eq!(printed_path(" \n", "/r"), None);
    }

    #[test]
    fn the_root_is_worktree_root_from_overlordd_json_else_the_env_else_herdr() {
        let f = fx();
        let home = f.env.clone().without(WORKTREES_ROOT).with("HOME", "/h");
        assert_eq!(
            worktrees_root(&home).unwrap(),
            PathBuf::from("/h/.herdr/worktrees")
        );
        std::fs::write(
            f.dir.join("overlordd.json"),
            r#"{"OVERLORD_WORKTREES": "/from/file"}"#,
        )
        .unwrap();
        assert_eq!(worktrees_root(&f.env).unwrap(), PathBuf::from("/from/file"));
    }

    #[test]
    fn refuses_a_bad_slug_a_root_inside_the_checkout_and_a_missing_origin_head() {
        let f = fx();
        for slug in ["../elsewhere", "a/b", ""] {
            assert!(ticket_worktree(&f.exec, &f.env, &f.repo, slug, false).is_err());
        }
        let env = f
            .env
            .clone()
            .with("OVERLORD_WORKTREES", format!("{}/.worktrees", f.repo));
        let err = ticket_worktree(&f.exec, &env, &f.repo, "inside", false).unwrap_err();
        assert!(err.message().contains("inside the shared checkout"));
        sh(
            &f.exec,
            &f.repo,
            &["symbolic-ref", "--delete", "refs/remotes/origin/HEAD"],
        );
        let err = ticket_worktree(&f.exec, &f.env, &f.repo, "no-default", false).unwrap_err();
        assert!(err.message().contains("origin/HEAD"));
        assert!(!f.dir.join("worktrees/repo/no-default").exists());
        assert_eq!(
            sh(&f.exec, &f.repo, &["branch", "--list", "feat/no-default"]),
            ""
        );
    }

    #[test]
    fn adds_no_refspec_where_every_branch_is_mapped_and_takes_back_the_one_it_added() {
        let f = fx();
        let remote = f.dir.join("remote.git").to_string_lossy().into_owned();
        sh(
            &f.exec,
            &f.dir.to_string_lossy(),
            &["clone", "-q", "--bare", &f.repo, &remote],
        );
        sh(&f.exec, &f.repo, &["remote", "add", "origin", &remote]);
        ticket_worktree(&f.exec, &f.env, &f.repo, "wide", false).unwrap();
        assert_eq!(
            sh(
                &f.exec,
                &f.repo,
                &["config", "--get-all", "remote.origin.fetch"]
            ),
            ALL_BRANCHES
        );
        assert_eq!(
            sh(&f.exec, &f.repo, &["config", "branch.feat/wide.merge"]),
            "refs/heads/feat/wide"
        );
        sh(
            &f.exec,
            &f.repo,
            &[
                "config",
                "--replace-all",
                "remote.origin.fetch",
                "+refs/heads/main:refs/remotes/origin/main",
            ],
        );
        let narrow = ticket_worktree(&f.exec, &f.env, &f.repo, "narrow", false).unwrap();
        assert!(
            sh(
                &f.exec,
                &f.repo,
                &["config", "--get-all", "remote.origin.fetch"]
            )
            .contains("+refs/heads/feat/narrow*:refs/remotes/origin/feat/narrow*")
        );
        discard_worktree(&f.exec, &narrow);
        assert_eq!(
            sh(
                &f.exec,
                &f.repo,
                &["config", "--get-all", "remote.origin.fetch"]
            ),
            "+refs/heads/main:refs/remotes/origin/main"
        );
        assert!(!Path::new(&narrow.path).exists());
    }

    #[test]
    fn parallel_dispatches_on_one_repo_all_get_their_worktree() {
        let f = fx();
        let remote = f.dir.join("remote.git").to_string_lossy().into_owned();
        sh(
            &f.exec,
            &f.dir.to_string_lossy(),
            &["clone", "-q", "--bare", &f.repo, &remote],
        );
        sh(&f.exec, &f.repo, &["remote", "add", "origin", &remote]);
        sh(
            &f.exec,
            &f.repo,
            &[
                "config",
                "--replace-all",
                "remote.origin.fetch",
                "+refs/heads/main:refs/remotes/origin/main",
            ],
        );
        let slugs: Vec<String> = (0..12).map(|i| format!("par-{i}")).collect();
        let made: Vec<Result<Worktree, Error>> = std::thread::scope(|scope| {
            let threads: Vec<_> = slugs
                .iter()
                .map(|slug| scope.spawn(|| ticket_worktree(&f.exec, &f.env, &f.repo, slug, false)))
                .collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        for (slug, made) in slugs.iter().zip(&made) {
            let wt = made
                .as_ref()
                .unwrap_or_else(|e| panic!("{slug}: {}", e.message()));
            assert_eq!(
                sh(
                    &f.exec,
                    &f.repo,
                    &["config", &format!("branch.{}.merge", wt.branch)]
                ),
                format!("refs/heads/{}", wt.branch)
            );
        }
    }

    #[test]
    fn heals_an_exact_refspec_an_older_overlord_wrote() {
        let f = fx();
        let remote = f.dir.join("remote.git").to_string_lossy().into_owned();
        sh(
            &f.exec,
            &f.dir.to_string_lossy(),
            &["clone", "-q", "--bare", &f.repo, &remote],
        );
        sh(&f.exec, &f.repo, &["remote", "add", "origin", &remote]);
        sh(
            &f.exec,
            &f.repo,
            &[
                "config",
                "remote.origin.fetch",
                "+refs/heads/main:refs/remotes/origin/main",
            ],
        );
        sh(
            &f.exec,
            &f.repo,
            &[
                "config",
                "--add",
                "remote.origin.fetch",
                "+refs/heads/feat/old:refs/remotes/origin/feat/old",
            ],
        );
        assert_ne!(git(&f.exec, &f.repo, &["fetch", "-q"]).code, 0);
        ticket_worktree(&f.exec, &f.env, &f.repo, "next", false).unwrap();
        sh(&f.exec, &f.repo, &["fetch", "-q"]);
        assert!(
            sh(
                &f.exec,
                &f.repo,
                &["config", "--get-all", "remote.origin.fetch"]
            )
            .starts_with("+refs/heads/main:refs/remotes/origin/main\n")
        );
    }

    #[test]
    fn a_branch_that_cannot_track_origin_takes_back_its_worktree_and_branch() {
        let f = fx();
        let remote = f.dir.join("remote.git").to_string_lossy().into_owned();
        sh(
            &f.exec,
            &f.dir.to_string_lossy(),
            &["clone", "-q", "--bare", &f.repo, &remote],
        );
        sh(&f.exec, &f.repo, &["remote", "add", "origin", &remote]);
        let exec = Faulty::new(&f, "config branch.feat/x.remote origin", Fault::Fail);
        let err = ticket_worktree(&exec, &f.env, &f.repo, "x", false).unwrap_err();
        assert!(
            err.message()
                .contains("cannot make feat/x track origin/feat/x"),
            "{}",
            err.message()
        );
        assert!(exec.called("worktree remove --force"));
        assert!(exec.called("branch -D feat/x"));
        assert!(!f.dir.join("worktrees/repo/x").exists());
        assert!(no_branch(&f, "feat/x"));
    }

    #[test]
    fn a_failing_worktree_add_is_refused_naming_the_path() {
        let f = fx();
        let exec = Faulty::new(&f, "worktree add", Fault::Fail);
        let err = ticket_worktree(&exec, &f.env, &f.repo, "nope", false).unwrap_err();
        let path = f.dir.join("worktrees/repo/nope");
        assert!(
            err.message()
                .contains(&format!("cannot create {}: injected", path.display())),
            "{}",
            err.message()
        );
        assert!(no_branch(&f, "feat/nope"));
    }

    #[test]
    fn only_a_clean_linked_worktree_is_removed_never_the_repository_itself() {
        let f = fx();
        let wt = ticket_worktree(&f.exec, &f.env, &f.repo, "tidy", false).unwrap();
        std::fs::write(Path::new(&wt.path).join("draft.txt"), "x\n").unwrap();
        assert_eq!(
            remove_clean_worktree(&f.exec, &f.repo, &wt.path),
            WorktreeRemoval::Dirty("?? draft.txt".to_owned())
        );
        assert!(Path::new(&wt.path).is_dir());
        assert_eq!(
            remove_clean_worktree(&f.exec, &f.repo, &f.repo),
            WorktreeRemoval::NotLinked
        );
        std::fs::remove_file(Path::new(&wt.path).join("draft.txt")).unwrap();
        assert_eq!(
            remove_clean_worktree(&f.exec, &f.repo, &wt.path),
            WorktreeRemoval::Removed
        );
        assert!(!Path::new(&wt.path).exists());
        assert!(!no_branch(&f, "feat/tidy"));
        assert_eq!(
            remove_clean_worktree(&f.exec, &f.repo, &wt.path),
            WorktreeRemoval::NotLinked
        );
    }

    #[test]
    fn inside_is_true_for_the_root_and_below_false_for_a_sibling() {
        assert!(inside(Path::new("/a/b"), Path::new("/a/b")));
        assert!(inside(Path::new("/a/b/c"), Path::new("/a/b")));
        assert!(!inside(Path::new("/a/bc"), Path::new("/a/b")));
    }
}
