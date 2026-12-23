//! One footprint analysis of a repository at its base: list its command-defining files, and
//! ask the model only when their fingerprint moved since the last success (or another checkout of the same files was
//! ranked already). Every failure is recorded, never thrown: the third at one fingerprint is logged once (a quiet kind:
//! the main session is not told; the repository's row records the failure), and the repository is left alone until its
//! files move.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use overlord_core::exec::Exec;
use overlord_core::{Env, Error};
use overlord_db::Db;

use super::config::{FOOTPRINT_MODEL, footprint_model};
use super::git::{base_ref, list_files, read_blobs};
use super::scan::{MAX_ATTEMPTS, batches, fingerprint, parse_reply, prompt, readable};
use super::store::{
    RankedRow, capped, copy_ranks, ready_with, record_checked, record_failed, record_ready,
    repo_row,
};
use crate::locks::lock;
use crate::model::{OneShot, complete_stored};
use crate::notice::{Notice, OVERLORD};
use crate::prompts::effective;
use crate::store::stored::ModelValue;

/// One model call's budget: a batch is at most `BATCH_BYTES` of files.
pub const TIMEOUT: Duration = Duration::from_millis(300_000);

/// Epoch seconds.
pub type Now = Arc<dyn Fn() -> f64 + Send + Sync>;

/// What an analysis reads and calls through.
#[derive(Clone)]
pub struct AnalyseDeps {
    pub model: Arc<dyn OneShot>,
    pub exec: Arc<dyn Exec>,
    pub env: Env,
    pub now: Now,
}

impl std::fmt::Debug for AnalyseDeps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnalyseDeps").finish_non_exhaustive()
    }
}

fn say(repo: &str, what: &str) {
    tracing::info!("footprint: {repo}: {what}");
}

/// What an attempt reached before it failed: the fingerprint of the listing (`""` before it) and the model asked.
#[derive(Debug, Default)]
struct Reached {
    fp: String,
    model: String,
}

/// Analyse `repo` for the workspace at `key` (its model, its main session). An analysis that fails is recorded, not an error;
/// only a record that cannot be written is.
pub async fn analyse(
    db: &Arc<Mutex<Db>>,
    key: &str,
    repo: &str,
    deps: &AnalyseDeps,
) -> Result<(), Error> {
    let mut reached = Reached::default();
    let Err(e) = attempt(db, key, repo, deps, &mut reached).await else {
        return Ok(());
    };
    let error = e.message().to_owned();
    let attempts = record_failed(&lock(db), repo, &reached.fp, &error, (deps.now)())?;
    say(
        repo,
        &format!("failed ({attempts}/{MAX_ATTEMPTS}): {error}"),
    );
    if attempts == MAX_ATTEMPTS {
        report(key, repo, &reached, &error);
    }
    Ok(())
}

async fn attempt(
    db: &Arc<Mutex<Db>>,
    key: &str,
    repo: &str,
    deps: &AnalyseDeps,
    reached: &mut Reached,
) -> Result<(), Error> {
    let exec = deps.exec.as_ref();
    let base = base_ref(exec, repo).await;
    let (files, dropped) = list_files(exec, repo, base).await?;
    if dropped > 0 {
        say(
            repo,
            &format!(
                "{dropped} command files past the first {} left out",
                files.len()
            ),
        );
    }
    let template = effective(&lock(db), "footprint-rank")?;
    reached.fp = fingerprint(&files, &template);
    let fp = reached.fp.clone();
    let row = repo_row(&lock(db), repo)?;
    // `fingerprint` is written by successes alone: equal, these files' ranks are stored, whatever failed since.
    if row.as_ref().is_some_and(|r| r.fingerprint == fp) {
        record_ready(&lock(db), repo, &fp, "", None, (deps.now)())?;
        say(repo, "unchanged");
        return Ok(());
    }
    if capped(row.as_ref(), &fp) {
        record_checked(&lock(db), repo, (deps.now)())?;
        return Ok(());
    }
    let twin = ready_with(&lock(db), &fp, repo)?;
    if let Some(twin) = twin {
        copy_ranks(&lock(db), &twin, repo, &fp, (deps.now)())?;
        say(repo, &format!("copied from {twin}"));
        return Ok(());
    }
    let ModelValue { value, choice } = footprint_model(&lock(db), key)?;
    reached.model = value;
    let model = reached.model.as_str();
    let (kept, left) = readable(&files);
    if left > 0 {
        say(repo, &format!("{left} command files too large to read"));
    }
    let mut ranked: Vec<RankedRow> = Vec::new();
    let contents = read_blobs(exec, repo, &kept).await?;
    for batch in batches(&kept, &contents) {
        let reply = complete_stored(
            &*deps.model,
            model,
            choice.as_ref(),
            &prompt(&template, &batch),
            TIMEOUT,
            &deps.env,
        )
        .await?;
        ranked.extend(parse_reply(&reply, &batch)?);
    }
    record_ready(&lock(db), repo, &fp, model, Some(&ranked), (deps.now)())?;
    say(
        repo,
        &format!("ready, {} commands ranked by {model}", ranked.len()),
    );
    Ok(())
}

/// The one notice of a capped repository, to its workspace's main session: a quiet kind, logged and never sent.
fn report(key: &str, repo: &str, reached: &Reached, error: &str) {
    let model = if reached.model.is_empty() {
        "(not reached)"
    } else {
        reached.model.as_str()
    };
    let body = [
        format!(
            "Ranking the commands of `{repo}` failed {MAX_ATTEMPTS} times in a row; the last error:"
        ),
        String::new(),
        format!("    {error}"),
        String::new(),
        format!(
            "Model: {model}. Its process requests are priced by their launcher alone until the repository's command files change, which starts a fresh try."
        ),
        String::new(),
        format!(
            "Another model: your tool `config_set` with `id` `{FOOTPRINT_MODEL}`, `value` `<provider>/<model>`."
        ),
    ]
    .join("\n");
    let base = Path::new(repo)
        .file_name()
        .map_or_else(|| repo.to_owned(), |n| n.to_string_lossy().into_owned());
    let subject = format!("ranking {base} failed {MAX_ATTEMPTS} times");
    let notice = Notice {
        tag: "footprint",
        subject: &subject,
        from: OVERLORD,
        body: &body,
    };
    say(
        repo,
        &format!("{key}: main session not told (quiet): {}", notice.text()),
    );
}
