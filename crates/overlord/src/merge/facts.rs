//! What a head of a pull request changes, read once per head off GitHub's three-dot diff and kept in
//! `merge_head_facts`: its patch id, its changed files and its changed lines.
//!
//! Three readers: a verdict keeps its value across a clean rebase that leaves the patch unchanged (`verdict_heads`); a
//! base calls two slots at once only when their files are disjoint (`overlap`); and a low-risk head merges before
//! its verdict lands (`AsyncReview::low_risk`).
//!
//! The patch id hashes what the PR changes (file names, modes, each added or removed line) and nothing around it: hunk
//! positions and context lines move when the base moves, and a rebase is expected to move them.
//!
//! A rebase is clean when the patch replays onto the new head's base point without meeting what the base changed
//! meanwhile (`rebase_conflicts`, git's 3-way rule: changed spans that overlap or touch conflict). A same patch reached
//! through a conflict was resolved by hand next to the base's changes, so its review is asked again.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use overlord_core::Error;
use overlord_core::exec::{Call, Exec};
use overlord_core::json::js_trim;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};
use sha2::{Digest as _, Sha256};

use super::gh::gh_env;
use super::policy::gh_account;
use crate::store::stored::{stored_int, stored_text};

/// `merge.async_review.repos`: the repos whose low-risk heads merge before their review (`owner/repo`, comma
/// separated; `*` for every repository that does not deploy; empty for none).
pub const ASYNC_REPOS: &str = "merge.async_review.repos";
/// `merge.async_review.allow`: globs of paths that carry no risk by themselves (docs, tests, styling).
pub const ASYNC_ALLOW: &str = "merge.async_review.allow";
/// `merge.async_review.protected`: globs of paths no head touches and merges before its review (auth, guard, merge,
/// secrets, migrations, packaging).
pub const ASYNC_PROTECTED: &str = "merge.async_review.protected";
/// `merge.async_review.max_lines`: the changed lines under which a head outside the allowed paths is still low-risk.
pub const ASYNC_MAX_LINES: &str = "merge.async_review.max_lines";

pub const ASYNC_ALLOW_DEFAULT: &str =
    "docs/**, **/*.md, **/tests/**, **/*.test.ts, **/*.spec.ts, web/**/*.css";
/// Directories, then file names anywhere (a pattern without `/`): a gate file is protected by what it is named after
/// (`cli/merge.rs`, `overlord-merge-guard.ts`, `cli/review.rs`), not only by the directory it sits in.
pub const ASYNC_PROTECTED_DEFAULT: &str = "**/guard/**, **/merge/**, **/reviewer/**, **/secrets/**, **/auth/**, \
     **/mcp_auth/**, **/api/**, **/rpc/**, **/mimic/**, **/templates/**, skills/**, packaging/**, .github/**, \
     scripts/**, *merge*, *guard*, *review*, *auth*, *secret*, *token*, *allowlist*, *gate*, *verbs*, mcp*.rs, \
     caller.rs, access.rs, tools.rs, migrations.rs, schema.sql, Cargo.toml, Cargo.lock, package.json, bun.lock, \
     justfile";
pub const ASYNC_MAX_LINES_DEFAULT: i64 = 100;

/// What one head changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadFacts {
    pub patch_id: String,
    pub files: Vec<String>,
    pub changed_lines: i64,
}

/// The facts of a unified diff (`git diff`, GitHub's diff media type).
pub fn parse_diff(diff: &str) -> HeadFacts {
    let mut hasher = Sha256::new();
    let mut files: Vec<String> = Vec::new();
    let mut changed_lines = 0_i64;
    let mut in_hunk = false;
    let mut binary = false;
    for line in diff.lines() {
        if let Some(names) = line.strip_prefix("diff --git ") {
            in_hunk = false;
            binary = false;
            // The header names the file even when no `---`/`+++` line follows: a mode change, an empty file added or
            // deleted.
            for name in header_names(names) {
                if !files.contains(&name) {
                    files.push(name);
                }
            }
            hasher.update(format!("F\t{names}\n"));
        } else if !in_hunk
            && let Some(name) = line
                .strip_prefix("--- ")
                .or_else(|| line.strip_prefix("+++ "))
                .or_else(|| line.strip_prefix("rename from "))
                .or_else(|| line.strip_prefix("rename to "))
        {
            let name = side_name(name);
            if name != "/dev/null" && !files.iter().any(|f| f == name) {
                files.push(name.to_owned());
            }
            if line.starts_with("rename") {
                hasher.update(line.as_bytes());
                hasher.update(b"\n");
            }
        } else if let Some(names) = line.strip_prefix("Binary files ") {
            binary = true;
            for side in names.trim_end_matches(" differ").split(" and ") {
                let name = side_name(side);
                if name != "/dev/null" && !files.iter().any(|f| f == name) {
                    files.push(name.to_owned());
                }
            }
            hasher.update(line.as_bytes());
            hasher.update(b"\n");
        } else if in_hunk {
            if line.starts_with('+') || line.starts_with('-') {
                changed_lines += 1;
                hasher.update(line.as_bytes());
                hasher.update(b"\n");
            }
        } else if line.starts_with("@@") {
            in_hunk = true;
        } else if line.starts_with("GIT binary patch") {
            binary = true;
            hasher.update(line.as_bytes());
            hasher.update(b"\n");
        } else if line.starts_with("new file mode")
            || line.starts_with("deleted file mode")
            || line.starts_with("old mode")
            || line.starts_with("new mode")
            || (binary && line.starts_with("index "))
        {
            hasher.update(line.as_bytes());
            hasher.update(b"\n");
        }
    }
    HeadFacts {
        patch_id: hex(&hasher.finalize()),
        files,
        changed_lines,
    }
}

/// The added and removed lines of a diff, in order, by the file they change: what a patch identity compares. GitHub
/// cannot answer `git cherry` by ancestry for a carriage whose commits were rewritten (a squash, or a rebase onto the
/// base): a commit's added and removed lines survive the rewrite, its sha does not.
pub fn changed_lines_by_file(diff: &str) -> HashMap<String, Vec<String>> {
    let mut out: HashMap<String, Vec<String>> = HashMap::new();
    let mut file = String::new();
    let mut in_hunk = false;
    for line in diff.lines() {
        if let Some(names) = line.strip_prefix("diff --git ") {
            in_hunk = false;
            // The name the patch is compared under: the new side when it exists, else the old one.
            file = header_names(names).last().cloned().unwrap_or_default();
        } else if !in_hunk
            && let Some(name) = line
                .strip_prefix("+++ ")
                .or_else(|| line.strip_prefix("--- "))
        {
            let name = side_name(name);
            if name != "/dev/null" {
                name.clone_into(&mut file);
            }
        } else if line.starts_with("@@") {
            in_hunk = true;
        } else if in_hunk && (line.starts_with('+') || line.starts_with('-')) {
            out.entry(file.clone()).or_default().push(line.to_owned());
        }
    }
    out
}

/// Whether `outer` changes every line `inner` changes, file by file: `inner`'s patch is in `outer`'s. Each line is
/// counted, so a line `outer` changes once does not stand for one `inner` changes twice. An `inner` with no changed
/// line is held by nothing: an empty or unreadable patch never proves a carriage landed.
pub fn holds_patch(outer: &str, inner: &str) -> bool {
    let outer = changed_lines_by_file(outer);
    let inner = changed_lines_by_file(inner);
    if inner.is_empty() {
        return false;
    }
    for (file, lines) in inner {
        let Some(have) = outer.get(&file) else {
            return false;
        };
        let mut left: Vec<&str> = have.iter().map(String::as_str).collect();
        for line in &lines {
            let Some(at) = left.iter().position(|have| *have == line.as_str()) else {
                return false;
            };
            left.remove(at);
        }
    }
    true
}

/// A span of a file's lines in its old side's numbering, `[start, end)`: removed lines are a run, an insertion before
/// line `n` is `[n, n)`.
type Span = (i64, i64);

/// A file a diff changes with no hunk to place it (a rename, a mode change, a binary, an empty file): every line.
const WHOLE_FILE: Span = (0, i64::MAX);

/// The spans a diff changes, by the file's old-side name (the header's `a/` side, which a new file shares with its new
/// side): what a 3-way merge compares two changes of one ancestor by.
pub fn changed_spans(diff: &str) -> HashMap<String, Vec<Span>> {
    fn close(out: &mut HashMap<String, Vec<Span>>, file: &str, run: &mut Option<i64>, at: i64) {
        if let Some(start) = run.take() {
            out.entry(file.to_owned()).or_default().push((start, at));
        }
    }
    let mut out: HashMap<String, Vec<Span>> = HashMap::new();
    let mut file = String::new();
    let mut placed = true;
    let mut in_hunk = false;
    let mut run: Option<i64> = None;
    let mut at = 0_i64;
    for line in diff.lines() {
        if let Some(names) = line.strip_prefix("diff --git ") {
            close(&mut out, &file, &mut run, at);
            if !placed {
                out.entry(file.clone()).or_default().push(WHOLE_FILE);
            }
            file = header_names(names).first().cloned().unwrap_or_default();
            placed = false;
            in_hunk = false;
        } else if let Some(header) = line.strip_prefix("@@ -") {
            close(&mut out, &file, &mut run, at);
            // `@@ -start,count +…`: an empty old side (`count` 0) inserts after `start`, so before `start + 1`.
            let old = header.split(' ').next().unwrap_or_default();
            let (start, count) = old.split_once(',').unwrap_or((old, "1"));
            let start = start.parse::<i64>().unwrap_or(0);
            at = if count == "0" { start + 1 } else { start };
            placed = true;
            in_hunk = true;
        } else if in_hunk {
            match line.as_bytes().first() {
                Some(b'-') => {
                    run.get_or_insert(at);
                    at += 1;
                }
                Some(b'+') => {
                    run.get_or_insert(at);
                }
                Some(b'\\') => {}
                _ => {
                    close(&mut out, &file, &mut run, at);
                    at += 1;
                }
            }
        }
    }
    close(&mut out, &file, &mut run, at);
    if !placed {
        out.entry(file).or_default().push(WHOLE_FILE);
    }
    out
}

/// Whether replaying `patch` onto a base whose changes since their common ancestor are `base` conflicts: both diffs
/// read from that one ancestor, a file both change with spans that overlap or touch (no unchanged line between them),
/// as git's merge refuses them.
pub fn rebase_conflicts(patch: &str, base: &str) -> bool {
    let base = changed_spans(base);
    changed_spans(patch).into_iter().any(|(file, ours)| {
        base.get(&file).is_some_and(|theirs| {
            ours.iter()
                .any(|&(a, b)| theirs.iter().any(|&(c, d)| a <= d && c <= b))
        })
    })
}

/// The paths a `diff --git` header names: `a/<x> b/<y>`, either side quoted when its name needs it. An unquoted name
/// with spaces is split where both halves name the same file (every header but a rename's), else at the last ` b/`.
fn header_names(names: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = names.trim();
    while !rest.is_empty() {
        if let Some(quoted) = rest.strip_prefix('"') {
            // Git escapes a `"` inside a quoted name as `\"`: the name ends at the first quote not escaped.
            let bytes = quoted.as_bytes();
            let end = (0..bytes.len())
                .find(|&i| {
                    bytes.get(i) == Some(&b'"') && (i == 0 || bytes.get(i - 1) != Some(&b'\\'))
                })
                .unwrap_or(quoted.len());
            out.push(side_name(quoted.get(..end).unwrap_or(quoted)).to_owned());
            rest = quoted.get(end + 1..).unwrap_or("").trim_start();
        } else if out.is_empty() {
            let (a, b) = unquoted_halves(rest);
            out.push(side_name(a).to_owned());
            if let Some(b) = b {
                out.push(side_name(b).to_owned());
            }
            break;
        } else {
            out.push(side_name(rest).to_owned());
            break;
        }
    }
    out.dedup();
    out
}

/// `a/<x> b/<y>` unquoted: the two halves, or the whole when it is one quoted-less side followed by a quoted one.
fn unquoted_halves(text: &str) -> (&str, Option<&str>) {
    if let Some(at) = text.find(" \"") {
        return (text.get(..at).unwrap_or(text), None);
    }
    let n = text.len();
    if n % 2 == 1
        && let (Some(a), Some(b)) = (text.get(..n / 2), text.get(n / 2 + 1..))
        && a.strip_prefix("a/")
            .is_some_and(|x| Some(x) == b.strip_prefix("b/"))
    {
        return (a, Some(b));
    }
    text.rsplit_once(" b/").map_or((text, None), |(a, b)| {
        (a, text.get(text.len() - b.len() - 2..))
    })
}

/// One side's path in a `---`, `+++`, `rename` or `Binary files` line: unquoted, without its `a/` or `b/` prefix.
fn side_name(raw: &str) -> &str {
    let raw = raw.trim().trim_matches('"');
    raw.strip_prefix("a/")
        .or_else(|| raw.strip_prefix("b/"))
        .unwrap_or(raw)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// `sha`'s diff against its merge base with `base`, through `account`'s token.
pub fn read_head_facts(
    exec: &dyn Exec,
    account: Option<&str>,
    repo: &str,
    base: &str,
    sha: &str,
) -> Result<HeadFacts, Error> {
    let env = gh_env(exec, account)?;
    compare_diff(exec, &env, repo, base, sha).map(|diff| parse_diff(&diff))
}

/// GitHub's three-dot diff `from...to`: what `to` changes since its merge base with `from`.
fn compare_diff(
    exec: &dyn Exec,
    env: &[(String, String)],
    repo: &str,
    from: &str,
    to: &str,
) -> Result<String, Error> {
    let range = format!("repos/{repo}/compare/{from}...{to}");
    gh_api(
        exec,
        env,
        &["-H", "Accept: application/vnd.github.diff", &range],
    )
}

/// The merge base of `base` and `sha`: the commit `sha`'s diff is read from.
fn merge_base(
    exec: &dyn Exec,
    env: &[(String, String)],
    repo: &str,
    base: &str,
    sha: &str,
) -> Result<String, Error> {
    let range = format!("repos/{repo}/compare/{base}...{sha}");
    let out = gh_api(exec, env, &[&range, "--jq", ".merge_base_commit.sha"])?;
    let mb = js_trim(&out);
    if !crate::sha::is_sha40(mb) {
        return Err(Error::internal(format!(
            "gh api {range}: merge base {mb:?} is no full sha"
        )));
    }
    Ok(mb.to_owned())
}

fn gh_api(exec: &dyn Exec, env: &[(String, String)], args: &[&str]) -> Result<String, Error> {
    let call = env.iter().fold(
        Call::new(["gh", "api"].iter().chain(args).copied()),
        |call, (name, value)| call.env_add(name, value.clone()),
    );
    let read = exec.run(&call);
    if read.code != 0 {
        return Err(Error::internal(format!(
            "gh api {}: {}",
            args.join(" "),
            js_trim(&read.err)
        )));
    }
    Ok(read.out)
}

/// The heads of `from` whose patch replays onto `sha`'s base point without a conflict (`rebase_conflicts`): `from`
/// diffed against that point, and that point against `from`, share one ancestor, so their spans compare as git's merge
/// compares them.
pub fn clean_rebases_onto(
    exec: &dyn Exec,
    account: Option<&str>,
    t: &HeadOf<'_>,
    from: &[String],
) -> Result<Vec<String>, Error> {
    let env = gh_env(exec, account)?;
    let onto = merge_base(exec, &env, t.repo, t.base, t.sha)?;
    let mut clean = Vec::new();
    for earlier in from {
        let patch = compare_diff(exec, &env, t.repo, &onto, earlier)?;
        let base = compare_diff(exec, &env, t.repo, earlier, &onto)?;
        if !rebase_conflicts(&patch, &base) {
            clean.push(earlier.clone());
        }
    }
    Ok(clean)
}

/// Read and keep what `sha` of the PR changes unless it is kept already, with the earlier heads of the same patch it
/// is a clean rebase of: the `gh` reads a verdict's carry, a parallel call and the low-risk rule all rest on. A diff
/// that cannot be read keeps nothing, so the next round tries again.
pub async fn ensure_head_facts(
    db: &Arc<Mutex<Db>>,
    exec: &Arc<dyn Exec>,
    key: &str,
    t: &HeadOf<'_>,
    now: f64,
) -> Result<(), Error> {
    let account = {
        let db = db.lock().unwrap_or_else(PoisonError::into_inner);
        if head_facts(&db, key, t.repo, t.pr, t.sha)?.is_some() {
            return Ok(());
        }
        gh_account(&db, key, t.repo)?
    };
    let reader = Arc::clone(exec);
    let (repo, base, sha) = (t.repo.to_owned(), t.base.to_owned(), t.sha.to_owned());
    let facts = tokio::task::spawn_blocking(move || {
        read_head_facts(reader.as_ref(), account.as_deref(), &repo, &base, &sha)
    })
    .await
    .map_err(Error::internal)??;
    let same_patch = {
        let db = db.lock().unwrap_or_else(PoisonError::into_inner);
        heads_of_patch(&db, key, t.repo, t.pr, &facts.patch_id)?
    };
    let clean_rebase_of = if same_patch.is_empty() {
        Vec::new()
    } else {
        let reader = Arc::clone(exec);
        let account = {
            let db = db.lock().unwrap_or_else(PoisonError::into_inner);
            gh_account(&db, key, t.repo)?
        };
        let (repo, base, sha, pr) = (t.repo.to_owned(), t.base.to_owned(), t.sha.to_owned(), t.pr);
        let read = tokio::task::spawn_blocking(move || {
            let head = HeadOf {
                repo: &repo,
                pr,
                base: &base,
                sha: &sha,
            };
            clean_rebases_onto(reader.as_ref(), account.as_deref(), &head, &same_patch)
        })
        .await
        .map_err(Error::internal)?;
        // The files and lines stand on their own: a base GitHub cannot diff (too large, unreadable) carries no
        // verdict, and the head's review is asked again, which is the safe side.
        read.unwrap_or_else(|e| {
            tracing::info!(
                "merge facts {key}: {}#{} {}: clean rebase not read, no verdict carried: {}",
                t.repo,
                t.pr,
                crate::sha::short(t.sha),
                e.message()
            );
            Vec::new()
        })
    };
    let db = db.lock().unwrap_or_else(PoisonError::into_inner);
    save_head_facts(&db, key, t.repo, t.pr, t.sha, &facts, &clean_rebase_of, now)
}

/// A head of a PR, with the base its diff is read against.
#[derive(Debug, Clone, Copy)]
pub struct HeadOf<'a> {
    pub repo: &'a str,
    pub pr: i64,
    pub base: &'a str,
    pub sha: &'a str,
}

/// Keep what a head changes and the earlier heads it is a clean rebase of; the same head read again is the same row.
#[allow(clippy::too_many_arguments)]
pub fn save_head_facts(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    sha: &str,
    facts: &HeadFacts,
    clean_rebase_of: &[String],
    now: f64,
) -> Result<(), Error> {
    let files = serde_json::to_string(&facts.files).map_err(Error::internal)?;
    let clean = serde_json::to_string(clean_rebase_of).map_err(Error::internal)?;
    db.conn().execute(
        "INSERT INTO merge_head_facts (workspace, repo, pr, sha, patch_id, files, changed_lines, clean_rebase_of, ts)
         VALUES (?1, lower(?2), ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT (workspace, repo, pr, sha) DO NOTHING",
        params![
            key,
            repo,
            pr,
            sha,
            facts.patch_id,
            files,
            facts.changed_lines,
            clean,
            now
        ],
    )?;
    Ok(())
}

/// The heads of the PR whose facts are kept with `patch_id`.
fn heads_of_patch(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    patch_id: &str,
) -> Result<Vec<String>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT sha FROM merge_head_facts WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 AND patch_id=?4",
    )?;
    let heads = stmt
        .query_map(params![key, repo, pr, patch_id], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    Ok(heads)
}

/// What `sha` of the PR changes, when it was read.
pub fn head_facts(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    sha: &str,
) -> Result<Option<HeadFacts>, Error> {
    let row = db
        .conn()
        .query_row(
            "SELECT patch_id, files, changed_lines FROM merge_head_facts
             WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 AND sha=?4",
            params![key, repo, pr, sha],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            },
        )
        .optional()?;
    row.map(|(patch_id, files, changed_lines)| {
        let files = serde_json::from_str(&files).map_err(Error::internal)?;
        Ok(HeadFacts {
            patch_id,
            files,
            changed_lines,
        })
    })
    .transpose()
}

/// The heads of the PR whose verdict counts on `sha`: `sha` itself, then each earlier head it was read as a clean
/// rebase of (same patch, no conflict); just `[sha]` while `sha` has no facts or was read before step 103.
pub fn verdict_heads(
    db: &Db,
    key: &str,
    repo: &str,
    pr: i64,
    sha: &str,
) -> Result<Vec<String>, Error> {
    let clean: Option<String> = db
        .conn()
        .query_row(
            "SELECT clean_rebase_of FROM merge_head_facts
             WHERE workspace=?1 AND repo=lower(?2) AND pr=?3 AND sha=?4",
            params![key, repo, pr, sha],
            |r| r.get(0),
        )
        .optional()?;
    let clean: Vec<String> = match clean {
        Some(text) => serde_json::from_str(&text).map_err(Error::internal)?,
        None => Vec::new(),
    };
    Ok(std::iter::once(sha.to_owned()).chain(clean).collect())
}

/// Whether two heads' file sets share a file.
pub fn overlap(a: &HeadFacts, b: &HeadFacts) -> bool {
    a.files.iter().any(|f| b.files.contains(f))
}

// ---- low risk ----

/// `merge.async_review.*`, read from the workspace's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsyncReview {
    repos: Vec<String>,
    allow: Vec<String>,
    protected: Vec<String>,
    max_lines: i64,
}

pub(crate) fn list(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

impl AsyncReview {
    pub fn load(db: &Db, key: &str) -> Result<AsyncReview, Error> {
        Ok(AsyncReview {
            repos: list(&stored_text(db, key, ASYNC_REPOS, "")?),
            allow: list(&stored_text(db, key, ASYNC_ALLOW, ASYNC_ALLOW_DEFAULT)?),
            protected: list(&stored_text(
                db,
                key,
                ASYNC_PROTECTED,
                ASYNC_PROTECTED_DEFAULT,
            )?),
            max_lines: stored_int(db, key, ASYNC_MAX_LINES, ASYNC_MAX_LINES_DEFAULT)?,
        })
    }

    /// Whether `repo` may merge before its review: named in `repos` (or `*`), and its merges deploy nothing.
    pub fn covers(&self, repo: &str, deploys: bool) -> bool {
        !deploys
            && self
                .repos
                .iter()
                .any(|r| r == "*" || r.eq_ignore_ascii_case(repo))
    }

    /// A head that touches no protected path and is either all allowed paths or at most `max_lines` changed lines.
    pub fn low_risk(&self, facts: &HeadFacts) -> bool {
        !facts.files.is_empty()
            && !facts
                .files
                .iter()
                .any(|f| self.protected.iter().any(|g| glob_match(g, f)))
            && (facts
                .files
                .iter()
                .all(|f| self.allow.iter().any(|g| glob_match(g, f)))
                || facts.changed_lines <= self.max_lines)
    }
}

/// Whether `path` matches `pattern`: `*` any run inside a segment, `?` one character, `**` any number of segments. A
/// pattern with no `/` matches a file name in any directory.
pub fn glob_match(pattern: &str, path: &str) -> bool {
    let mut pat: Vec<&str> = pattern.split('/').collect();
    if pat.len() == 1 && pattern != "**" {
        pat.insert(0, "**");
    }
    let segs: Vec<&str> = path.split('/').collect();
    match_segments(&pat, &segs)
}

fn match_segments(pat: &[&str], segs: &[&str]) -> bool {
    match pat.split_first() {
        None => segs.is_empty(),
        Some((&"**", rest)) => (0..=segs.len()).any(|skip| {
            segs.get(skip..)
                .is_some_and(|tail| match_segments(rest, tail))
        }),
        Some((p, rest)) => segs.split_first().is_some_and(|(s, tail)| {
            match_segment(p.as_bytes(), s.as_bytes()) && match_segments(rest, tail)
        }),
    }
}

fn match_segment(p: &[u8], s: &[u8]) -> bool {
    match p.split_first() {
        None => s.is_empty(),
        Some((b'*', rest)) => {
            (0..=s.len()).any(|skip| s.get(skip..).is_some_and(|tail| match_segment(rest, tail)))
        }
        Some((b'?', rest)) => s
            .split_first()
            .is_some_and(|(_, tail)| match_segment(rest, tail)),
        Some((c, rest)) => s
            .split_first()
            .is_some_and(|(d, tail)| c == d && match_segment(rest, tail)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIFF: &str = "diff --git a/src/a.rs b/src/a.rs
index 111..222 100644
--- a/src/a.rs
+++ b/src/a.rs
@@ -10,3 +10,4 @@ fn x() {
 keep
-old
+new
+more
 tail
diff --git a/docs/x.md b/docs/x.md
new file mode 100644
index 0000..333
--- /dev/null
+++ b/docs/x.md
@@ -0,0 +1 @@
+hello
";

    #[test]
    fn a_diff_reads_files_lines_and_a_patch_id() {
        let facts = parse_diff(DIFF);
        assert_eq!(facts.files, ["src/a.rs", "docs/x.md"]);
        assert_eq!(facts.changed_lines, 4);
    }

    #[test]
    fn a_file_name_with_spaces_or_quotes_is_read_whole() {
        let diff = "diff --git \"a/docs/my plan.md\" \"b/docs/my plan.md\"\n--- \"a/docs/my plan.md\"\n+++ \"b/docs/my plan.md\"\n@@ -1 +1 @@\n-a\n+b\ndiff --git a/crates/x/src/merge/pass.rs b/crates/x/src/merge/pass.rs\nrename from crates/x/src/merge/pass.rs\nrename to crates/x/src/merge/pass2.rs\n";
        assert_eq!(
            parse_diff(diff).files,
            [
                "docs/my plan.md",
                "crates/x/src/merge/pass.rs",
                "crates/x/src/merge/pass2.rs"
            ]
        );
    }

    #[test]
    fn a_mode_change_or_an_empty_file_in_a_protected_path_is_read_and_waits_for_its_review() {
        let diff = "diff --git a/crates/overlord/src/guard/x.rs b/crates/overlord/src/guard/x.rs\nold mode 100644\nnew mode 100755\ndiff --git a/crates/overlord/src/guard/empty.rs b/crates/overlord/src/guard/empty.rs\nnew file mode 100644\nindex 0000000..e69de29\ndiff --git a/docs/a.md b/docs/a.md\n--- a/docs/a.md\n+++ b/docs/a.md\n@@ -1 +1 @@\n-a\n+b\n";
        let read = parse_diff(diff);
        assert_eq!(
            read.files,
            [
                "crates/overlord/src/guard/x.rs",
                "crates/overlord/src/guard/empty.rs",
                "docs/a.md"
            ]
        );
        assert!(!policy().low_risk(&read));
    }

    #[test]
    fn a_header_with_spaces_or_a_rename_names_each_side() {
        assert_eq!(
            header_names("a/docs/my plan.md b/docs/my plan.md"),
            ["docs/my plan.md"]
        );
        assert_eq!(
            header_names("a/src/old.rs b/src/new.rs"),
            ["src/old.rs", "src/new.rs"]
        );
        assert_eq!(
            header_names("\"a/docs/caf\\303\\251.md\" \"b/docs/caf\\303\\251.md\""),
            ["docs/caf\\303\\251.md"]
        );
    }

    #[test]
    fn a_patch_id_survives_moved_hunks_and_new_context_but_not_a_changed_line() {
        let moved = DIFF
            .replace("@@ -10,3 +10,4 @@ fn x() {", "@@ -52,3 +54,4 @@ fn y() {")
            .replace(" keep\n", " another context line\n")
            .replace("index 111..222", "index 444..555");
        assert_eq!(parse_diff(&moved).patch_id, parse_diff(DIFF).patch_id);
        let edited = DIFF.replace("+new\n", "+newer\n");
        assert_ne!(parse_diff(&edited).patch_id, parse_diff(DIFF).patch_id);
    }

    fn one_change(file: &str, hunk: &str, body: &str) -> String {
        format!("diff --git a/{file} b/{file}\n--- a/{file}\n+++ b/{file}\n{hunk}\n{body}")
    }

    #[test]
    fn a_diffs_spans_are_its_removed_runs_and_insertion_points_in_old_numbering() {
        let diff = one_change("f", "@@ -10,5 +10,5 @@", " a\n-b\n-c\n+B\n d\n+e\n f\n");
        let spans = |diff: &str| changed_spans(diff).remove("f").unwrap_or_default();
        assert_eq!(spans(&diff), [(11, 13), (14, 14)]);
        let added = one_change("f", "@@ -3,0 +4,2 @@", "+x\n+y\n");
        assert_eq!(spans(&added), [(4, 4)]);
        let moved = "diff --git a/f b/g\nsimilarity index 100%\nrename from f\nrename to g\n";
        assert_eq!(spans(moved), [WHOLE_FILE]);
    }

    #[test]
    fn a_rebase_conflicts_where_both_sides_change_overlapping_or_adjacent_lines_of_one_file() {
        let patch = one_change("f", "@@ -10,3 +10,3 @@", " a\n-b\n+B\n c\n");
        // Line 11 changed on both sides, or line 12 right after it: git stops on both.
        let same = one_change("f", "@@ -11 +11 @@", "-b\n+b2\n");
        let adjacent = one_change("f", "@@ -12 +12 @@", "-c\n+c2\n");
        assert!(rebase_conflicts(&patch, &same));
        assert!(rebase_conflicts(&patch, &adjacent));
        // One unchanged line between them, another file, or a base that changed nothing: a clean replay.
        let apart = one_change("f", "@@ -13 +13 @@", "-d\n+d2\n");
        let other = one_change("g", "@@ -11 +11 @@", "-b\n+b2\n");
        assert!(!rebase_conflicts(&patch, &apart));
        assert!(!rebase_conflicts(&patch, &other));
        assert!(!rebase_conflicts(&patch, ""));
        // The base renamed or deleted the file the patch edits.
        let gone = "diff --git a/f b/f\ndeleted file mode 100644\nindex 1..0\n";
        assert!(rebase_conflicts(&patch, gone));
    }

    #[test]
    fn globs_match_segments_and_bare_names() {
        assert!(glob_match("docs/**", "docs/plans/a.md"));
        assert!(glob_match("**/*.md", "README.md"));
        assert!(glob_match("*.md", "docs/a.md"));
        assert!(glob_match(
            "**/merge/**",
            "crates/overlord/src/merge/pass.rs"
        ));
        assert!(!glob_match(
            "**/merge/**",
            "crates/overlord/src/cli/merge.rs"
        ));
        assert!(glob_match("web/**/*.css", "web/src/app.css"));
        assert!(!glob_match("web/**/*.css", "web/src/app.ts"));
    }

    fn policy() -> AsyncReview {
        AsyncReview {
            repos: vec!["o/r".to_owned()],
            allow: list(ASYNC_ALLOW_DEFAULT),
            protected: list(ASYNC_PROTECTED_DEFAULT),
            max_lines: 100,
        }
    }

    fn facts(files: &[&str], lines: i64) -> HeadFacts {
        HeadFacts {
            patch_id: String::new(),
            files: files.iter().map(|f| (*f).to_owned()).collect(),
            changed_lines: lines,
        }
    }

    #[test]
    fn low_risk_is_docs_tests_styling_or_small_and_never_protected() {
        let p = policy();
        assert!(p.low_risk(&facts(&["docs/a.md", "web/src/x.css"], 5000)));
        assert!(p.low_risk(&facts(&["crates/overlord/src/cli/x.rs"], 100)));
        assert!(!p.low_risk(&facts(&["crates/overlord/src/cli/x.rs"], 101)));
        assert!(!p.low_risk(&facts(
            &["docs/a.md", "crates/overlord/src/merge/pass.rs"],
            3
        )));
        assert!(!p.low_risk(&facts(&["crates/overlord-db/src/migrations.rs"], 3)));
        assert!(!p.low_risk(&facts(&[], 0)));
    }

    #[test]
    fn a_small_change_to_the_merge_review_guard_or_access_code_waits_for_its_review() {
        let p = policy();
        for gate in [
            "crates/overlord/src/cli/merge.rs",
            "crates/overlord/src/cli/review.rs",
            "crates/overlord/src/reviewer/dispatch.rs",
            "extension/overlord-merge-guard.ts",
            "crates/overlord/src/caller.rs",
            "crates/overlord/src/cli/access.rs",
            "crates/overlord/src/cli/tools.rs",
            "crates/overlord/src/cli/verbs.rs",
            "crates/overlord/src/api/gate.rs",
            "crates/overlord/src/api/allowlist.rs",
            "crates/overlord/src/api/token.rs",
            "crates/overlord/src/api/session_reads.rs",
            "crates/overlord/src/api/verbs.rs",
            "crates/overlord/src/store/tokens.rs",
            "crates/overlord/src/rpc/supervisor/mod.rs",
            "crates/overlord/src/mimic/gateway.rs",
            "crates/overlord/src/mcp.rs",
            "crates/overlord/src/merge/facts.rs",
            "crates/overlord/src/guard/facts.rs",
            "crates/overlord/src/secrets/store.rs",
            "skills/do/SKILL.md",
            "crates/overlord/templates/worker.toml",
            "crates/overlord-db/src/migrations.rs",
            "crates/overlord/Cargo.toml",
        ] {
            assert!(
                !p.low_risk(&facts(&[gate], 1)),
                "{gate} merged before its review"
            );
        }
        assert!(p.low_risk(&facts(&["crates/overlord/src/cli/todo.rs"], 1)));
    }

    #[test]
    fn a_patch_is_held_by_a_diff_that_changes_every_line_of_it_whatever_the_commit_around_it() {
        let file = |name: &str, lines: &str| {
            format!(
                "diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n@@ -1,2 +1,2 @@\n{lines}"
            )
        };
        let carried = file("f", "-x\n+y\n");
        let squash = format!("{}{}", file("g", "-p\n+q\n"), file("f", " ctx\n-x\n+y\n"));
        assert!(holds_patch(&squash, &carried));
        // Another line, another file, or a line changed twice by the carried patch and once by the merge.
        assert!(!holds_patch(&file("f", "-x\n+z\n"), &carried));
        assert!(!holds_patch(&file("g", "-x\n+y\n"), &carried));
        assert!(!holds_patch(&carried, &file("f", "-x\n+y\n-x\n+y\n")));
        // An empty patch proves nothing.
        assert!(!holds_patch(&squash, ""));
    }

    #[test]
    fn a_deploying_repo_or_an_unnamed_repo_never_merges_before_its_review() {
        let p = policy();
        assert!(p.covers("O/R", false));
        assert!(!p.covers("o/r", true));
        assert!(!p.covers("o/other", false));
    }
}
