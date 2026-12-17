//! The queue itself: GitHub's merge-queue algorithm (designs/merge-queue-service.md §2.2). Each entry gets one
//! cumulative build, `mq/<base>/<id>` = the base, the entries ahead of it, then its own pull request squashed on top;
//! up to `depth` entries build at once. A red build ejects that entry and rebuilds every entry behind it; green entries
//! land in order through GitHub's squash merge, pinned to the head they were built from, and each landing's tree must
//! be the tree CI tested, or the queue halts.
//!
//! [`Engine::tick`] makes one pass over every queue; the daemon runs it every `poll_seconds`. A pass reads everything
//! again from GitHub and the store, so a pass that fails half way, or a restart, loses nothing: the next one carries on
//! from what is there. Within a queue a pass goes:
//!
//! 1. sync: an entry whose pull request closed, merged elsewhere, moved its head, became a draft or lost its label
//!    leaves the queue;
//! 2. admit: an open pull request carrying the queue's label enters it, once its admission checks are green;
//! 3. base: fetch it; a tip écluse did not land is someone else's push, and every build is made again on it;
//! 4. CI: each building entry's required checks on its candidate, green, red or past the check timeout;
//! 5. land: the passed entries at the front, one merge each, each checked;
//! 6. build: fill the window up to `depth`, within the fleet's `max_builds`;
//! 7. report: écluse's check run on each pull request head says where it is.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use overlord_core::Error;

use crate::ci::{self, Verdict};
use crate::config::{Config, QueueConfig};
use crate::git::{Mirror, Squash};
use crate::github::{CheckRun, Forge, MergeAnswer};
use crate::model::{EjectReason, Entry, EntryState, Pull, QueueKey, RepoName};
use crate::store::{EntryChange, NewEntry, QueueState, Store, kind};

/// Red builds in a row after which a queue drops to depth 1 (a broken base or a flake storm throws away up to
/// `depth - 1` builds each time). Raised again by hand: `ecluse depth`.
pub const REDS_BEFORE_SERIAL: u32 = 3;

/// How the last pass over a queue went, for `/healthz` and `ecluse status`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct PassHealth {
    pub last_ok: Option<i64>,
    pub last_error: Option<String>,
}

#[derive(Clone)]
pub struct Engine {
    config: Arc<Config>,
    store: Store,
    forge: Arc<dyn Forge>,
    mirrors: PathBuf,
    health: Arc<Mutex<HashMap<QueueKey, PassHealth>>>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("mirrors", &self.mirrors)
            .finish_non_exhaustive()
    }
}

/// What a pull request says about the entry holding it.
enum Fate {
    Stays,
    Leaves(EjectReason, String),
    /// GitHub merged it after écluse asked and before écluse heard back: finish the landing.
    MergedByUs(String),
}

impl Engine {
    pub fn new(
        config: Arc<Config>,
        store: Store,
        forge: Arc<dyn Forge>,
        mirrors: PathBuf,
    ) -> Engine {
        Engine {
            config,
            store,
            forge,
            mirrors,
            health: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn forge(&self) -> &Arc<dyn Forge> {
        &self.forge
    }

    pub fn health(&self) -> HashMap<QueueKey, PassHealth> {
        self.lock_health().clone()
    }

    fn lock_health(&self) -> std::sync::MutexGuard<'_, HashMap<QueueKey, PassHealth>> {
        self.health
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn mirror(&self, repo: &RepoName) -> Mirror {
        Mirror::new(
            self.mirrors.join(repo.owner()).join(repo.name()),
            self.config.git_url_for(repo),
        )
    }

    /// One pass over every queue; a queue's failure is recorded and logged, and never stops the others.
    pub async fn tick(&self, now: i64) {
        for q in &self.config.queues {
            let result = self.tick_queue(q, now).await;
            let mut health = self.lock_health();
            let h = health.entry(q.key.clone()).or_default();
            match result {
                Ok(()) => {
                    h.last_ok = Some(now);
                    h.last_error = None;
                }
                Err(e) => {
                    tracing::warn!("ecluse: {}: {}", q.key, e.message());
                    h.last_error = Some(e.message().to_owned());
                }
            }
        }
    }

    pub async fn tick_queue(&self, q: &QueueConfig, now: i64) -> Result<(), Error> {
        let key = &q.key;
        let mirror = self.mirror(&key.repo);
        mirror.ensure().await?;
        let token = self.forge.git_token(&key.repo).await?;
        let pulls = self.forge.open_pulls(&key.repo, &key.base).await?;

        self.sync(q, &mirror, token.as_deref(), &pulls, now).await?;
        let st = self.store.queue_state(key)?;
        let open_for_business = !st.paused && st.halted.is_none();
        if open_for_business {
            self.admit_labelled(q, &pulls, now).await?;
        }

        let prs: Vec<u64> = self.store.active(key)?.iter().map(|e| e.pr).collect();
        mirror.fetch(token.as_deref(), &key.base, &prs).await?;
        let mut tip = mirror.rev(&format!("origin/{}", key.base)).await?;
        let mut root = self.chain_root(q, &tip, now)?;

        self.read_ci(q, &mirror, token.as_deref(), now).await?;
        if open_for_business {
            self.land(q, &mirror, token.as_deref(), &mut tip, &mut root, now)
                .await?;
        }
        let st = self.store.queue_state(key)?;
        if !st.paused && st.halted.is_none() {
            self.build(q, &mirror, token.as_deref(), &tip, &root, now)
                .await?;
        }
        self.clear_labels(q).await;
        self.report(q).await;
        Ok(())
    }

    /// Step 1: what each entry's pull request says now.
    async fn sync(
        &self,
        q: &QueueConfig,
        mirror: &Mirror,
        token: Option<&str>,
        pulls: &[Pull],
        now: i64,
    ) -> Result<(), Error> {
        let open: HashMap<u64, &Pull> = pulls.iter().map(|p| (p.number, p)).collect();
        for e in self.store.active(&q.key)? {
            let fate = if let Some(p) = open.get(&e.pr) {
                fate_of_open(q, &e, p)
            } else {
                let p = self.forge.pull(&q.key.repo, e.pr).await?;
                match p.merge_commit_sha.filter(|_| p.merged) {
                    Some(sha) if e.state == EntryState::Passed => Fate::MergedByUs(sha),
                    Some(_) => {
                        Fate::Leaves(EjectReason::Closed, "merged outside écluse".to_owned())
                    }
                    None if !p.open => Fate::Leaves(EjectReason::Closed, "closed".to_owned()),
                    None => Fate::Leaves(
                        EjectReason::Dequeued,
                        format!("its base is now {}", p.base_ref),
                    ),
                }
            };
            match fate {
                Fate::Stays => {}
                Fate::Leaves(reason, detail) => {
                    self.eject(q, mirror, token, &e, reason, &detail, now)
                        .await?;
                }
                Fate::MergedByUs(sha) => {
                    let st = self.store.queue_state(&q.key)?;
                    let before = st.seen_tip.unwrap_or_default();
                    mirror.fetch(token, &q.key.base, &[]).await?;
                    self.finish_landing(q, mirror, token, &e, &sha, &before, now)
                        .await?;
                }
            }
        }
        Ok(())
    }

    /// Step 2: pull requests carrying the label that are not in the queue yet.
    async fn admit_labelled(&self, q: &QueueConfig, pulls: &[Pull], now: i64) -> Result<(), Error> {
        let active: Vec<u64> = self.store.active(&q.key)?.iter().map(|e| e.pr).collect();
        // A pull request whose label is still to come off after it left (this pass, or a removal that failed): the
        // label is the old request, not a new one. Queuing it again takes adding the label again.
        let owed: Vec<u64> = self
            .store
            .labels_to_clear(&q.key)?
            .iter()
            .map(|e| e.pr)
            .collect();
        for p in pulls {
            if p.draft
                || active.contains(&p.number)
                || owed.contains(&p.number)
                || !p.labels.iter().any(|l| l.eq_ignore_ascii_case(&q.label))
            {
                continue;
            }
            if self.admission(q, p).await?.is_err() {
                continue;
            }
            let title = squash_title(&p.title, p.number);
            self.store.insert_entry(
                &NewEntry {
                    queue: &q.key,
                    pr: p.number,
                    head_sha: &p.head_sha,
                    title: &title,
                    message: "",
                    requested_by: "label",
                    via_label: true,
                },
                now,
            )?;
        }
        Ok(())
    }

    /// Whether `p` may enter `q` now: open, not a draft, on the queue's base, its admission checks green. `Err` holds
    /// why not, for the API's 409.
    pub async fn admission(&self, q: &QueueConfig, p: &Pull) -> Result<Result<(), String>, Error> {
        if !p.open {
            return Ok(Err(format!("#{} is not open", p.number)));
        }
        if p.draft {
            return Ok(Err(format!("#{} is a draft", p.number)));
        }
        if p.base_ref != q.key.base {
            return Ok(Err(format!(
                "#{} is based on {}, not {}",
                p.number, p.base_ref, q.key.base
            )));
        }
        if q.admission_checks.is_empty() {
            return Ok(Ok(()));
        }
        let seen = self.forge.checks(&q.key.repo, &p.head_sha).await?;
        Ok(match ci::verdict(&q.admission_checks, &seen) {
            Verdict::Green => Ok(()),
            Verdict::Pending(names) => Err(format!("waiting for {} on its head", names.join(", "))),
            Verdict::Red(red) => Err(format!("red on its head: {}", ci::describe(&red))),
        })
    }

    /// Queue `pr` at `head` through the API: admitted as the label admits, with the caller's squash title and message.
    /// The same pull request at the same head already queued is that entry again.
    #[allow(clippy::too_many_arguments)]
    pub async fn enqueue(
        &self,
        key: &QueueKey,
        pr: u64,
        head: &str,
        title: &str,
        message: &str,
        requested_by: &str,
        now: i64,
    ) -> Result<Result<Entry, String>, Error> {
        let Some(q) = self.config.queue(&key.repo, &key.base) else {
            return Ok(Err(format!("écluse serves no queue {key}")));
        };
        let st = self.store.queue_state(&q.key)?;
        if let Some(why) = &st.halted {
            return Ok(Err(format!("the queue {} is halted: {why}", q.key)));
        }
        if st.paused {
            return Ok(Err(format!("the queue {} is paused", q.key)));
        }
        if let Some(e) = self.store.active(&q.key)?.into_iter().find(|e| e.pr == pr) {
            return Ok(if e.head_sha == head {
                Ok(e)
            } else {
                Err(format!("#{pr} is queued at {}, not {head}", e.head_sha))
            });
        }
        let p = self.forge.pull(&q.key.repo, pr).await?;
        if p.head_sha != head {
            return Ok(Err(format!("#{pr}'s head is {}, not {head}", p.head_sha)));
        }
        if let Err(why) = self.admission(q, &p).await? {
            return Ok(Err(why));
        }
        let title = if title.is_empty() {
            squash_title(&p.title, pr)
        } else {
            title.to_owned()
        };
        let entry = self.store.insert_entry(
            &NewEntry {
                queue: &q.key,
                pr,
                head_sha: head,
                title: &title,
                message,
                requested_by,
                via_label: false,
            },
            now,
        )?;
        Ok(Ok(entry))
    }

    /// Take entry `id` out of its queue (API, CLI).
    pub async fn dequeue(
        &self,
        id: i64,
        why: &str,
        now: i64,
    ) -> Result<Result<Entry, String>, Error> {
        let Some(e) = self.store.entry(id)? else {
            return Ok(Err(format!("no entry {id}")));
        };
        if e.state.is_terminal() {
            return Ok(Err(format!("entry {id} already {}", e.state.as_str())));
        }
        let Some(q) = self.config.queue(&e.queue.repo, &e.queue.base) else {
            return Ok(Err(format!("écluse no longer serves {}", e.queue)));
        };
        let mirror = self.mirror(&q.key.repo);
        let token = self.forge.git_token(&q.key.repo).await?;
        self.eject(
            q,
            &mirror,
            token.as_deref(),
            &e,
            EjectReason::Dequeued,
            why,
            now,
        )
        .await?;
        Ok(Ok(self.store.entry(id)?.unwrap_or(e)))
    }

    /// Take the label off the pull requests that left the queue; a failure is retried next pass.
    async fn clear_labels(&self, q: &QueueConfig) {
        let Ok(entries) = self.store.labels_to_clear(&q.key) else {
            return;
        };
        for e in entries {
            match self.forge.remove_label(&q.key.repo, e.pr, &q.label).await {
                Ok(()) => {
                    if let Err(err) = self.store.change(&e, &EntryChange::LabelCleared, e.updated) {
                        tracing::warn!("ecluse: {}: #{}: {}", q.key, e.pr, err.message());
                    }
                }
                Err(err) => {
                    tracing::warn!("ecluse: {}: #{}: label: {}", q.key, e.pr, err.message());
                }
            }
        }
    }

    /// Step 3: the commit the window builds on. The base tip; or, while the tip is écluse's last landing, the candidate
    /// that landing tested (same tree, and the one the builds behind it were made on). A tip écluse did not land is
    /// someone else's push: every build is made again.
    fn chain_root(&self, q: &QueueConfig, tip: &str, now: i64) -> Result<String, Error> {
        let key = &q.key;
        let st = self.store.queue_state(key)?;
        let ours = st.last_landed_sha.as_deref() == Some(tip);
        if st.seen_tip.as_deref().is_some_and(|seen| seen != tip) && !ours {
            self.store.event(key, None, kind::BASE_MOVED, tip, now)?;
            self.requeue_from(key, None, now)?;
        }
        if st.seen_tip.as_deref() != Some(tip) {
            self.store.set_queue_state(
                key,
                &QueueState {
                    seen_tip: Some(tip.to_owned()),
                    ..st.clone()
                },
            )?;
        }
        let root = match (ours, st.last_landed_candidate) {
            (true, Some(c)) => c,
            _ => tip.to_owned(),
        };
        // A window built on anything else (a restart across a push, a crash mid-landing) is made again.
        if let Some(first) = self
            .store
            .active(key)?
            .into_iter()
            .find(|e| e.state != EntryState::Queued)
            && first.built_on.as_deref() != Some(root.as_str())
        {
            self.requeue_from(key, None, now)?;
        }
        Ok(root)
    }

    /// Step 4: each building entry's required checks.
    async fn read_ci(
        &self,
        q: &QueueConfig,
        mirror: &Mirror,
        token: Option<&str>,
        now: i64,
    ) -> Result<(), Error> {
        for snapshot in self.store.active(&q.key)? {
            let Some(e) = self.store.entry(snapshot.id)? else {
                continue;
            };
            if e.state != EntryState::Building {
                continue;
            }
            let Some(candidate) = e.candidate.as_deref() else {
                continue;
            };
            let seen = self.forge.checks(&q.key.repo, candidate).await?;
            match ci::verdict(&q.queue_checks, &seen) {
                Verdict::Green => self.store.change(&e, &EntryChange::Passed, now)?,
                Verdict::Red(red) => {
                    let detail = ci::describe(&red);
                    self.eject(
                        q,
                        mirror,
                        token,
                        &e,
                        EjectReason::ChecksFailed,
                        &detail,
                        now,
                    )
                    .await?;
                }
                Verdict::Pending(names) => {
                    let waited = now - e.build_started.unwrap_or(now);
                    if waited > i64::from(q.check_timeout_minutes) * 60 {
                        let detail = format!("waited {} min for {}", waited / 60, names.join(", "));
                        self.eject(q, mirror, token, &e, EjectReason::Timeout, &detail, now)
                            .await?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Step 5: land the passed entries at the front, in order.
    async fn land(
        &self,
        q: &QueueConfig,
        mirror: &Mirror,
        token: Option<&str>,
        tip: &mut String,
        root: &mut String,
        now: i64,
    ) -> Result<(), Error> {
        loop {
            let Some(e) = self.store.active(&q.key)?.into_iter().next() else {
                return Ok(());
            };
            if e.state != EntryState::Passed {
                return Ok(());
            }
            if e.built_on.as_deref() != Some(root.as_str()) {
                self.requeue_from(&q.key, None, now)?;
                return Ok(());
            }
            match self
                .forge
                .merge(&q.key.repo, e.pr, &e.head_sha, &e.title, &e.message)
                .await
            {
                MergeAnswer::Merged(sha) => {
                    mirror.fetch(token, &q.key.base, &[]).await?;
                    let before = tip.clone();
                    if !self
                        .finish_landing(q, mirror, token, &e, &sha, &before, now)
                        .await?
                    {
                        return Ok(());
                    }
                    *tip = sha;
                    *root = e.candidate.clone().unwrap_or_default();
                }
                MergeAnswer::HeadMoved(why) => {
                    self.eject(q, mirror, token, &e, EjectReason::HeadMoved, &why, now)
                        .await?;
                }
                MergeAnswer::NotMergeable(why) => {
                    self.eject(q, mirror, token, &e, EjectReason::NotMergeable, &why, now)
                        .await?;
                }
                MergeAnswer::Failed(why) => {
                    tracing::warn!(
                        "ecluse: {}: merging #{}: {why}; asked again next pass",
                        q.key,
                        e.pr
                    );
                    return Ok(());
                }
            }
        }
    }

    /// Record entry `e` landed as `sha`, which GitHub made on `before`. The landed tree must be the candidate's, and
    /// its parent the tip écluse built on; otherwise the queue halts (nothing more lands, nothing is reverted) and a
    /// person decides. True when the queue goes on.
    #[allow(clippy::too_many_arguments)]
    async fn finish_landing(
        &self,
        q: &QueueConfig,
        mirror: &Mirror,
        token: Option<&str>,
        e: &Entry,
        sha: &str,
        before: &str,
        now: i64,
    ) -> Result<bool, Error> {
        self.store.change(e, &EntryChange::Landed { sha }, now)?;
        let landed_tree = mirror.tree(sha).await?;
        let parent = mirror.parent(sha).await?;
        let tested = e.candidate_tree.clone().unwrap_or_default();
        let mismatch = if landed_tree != tested {
            Some(format!(
                "#{} landed as {sha} with tree {landed_tree}, but CI tested tree {tested} ({})",
                e.pr,
                e.candidate.as_deref().unwrap_or("no candidate")
            ))
        } else if !before.is_empty() && parent != before {
            Some(format!(
                "#{} landed as {sha} on {parent}, not on the tip {before} écluse built on",
                e.pr
            ))
        } else {
            None
        };
        if let Err(err) = mirror.delete(token, &e.branch()).await {
            tracing::warn!("ecluse: {}: {}", q.key, err.message());
        }
        if let Some(why) = mismatch {
            self.store
                .update_queue(&q.key, kind::HALTED, &why, now, |st| {
                    st.halted = Some(why.clone());
                    st.seen_tip = Some(sha.to_owned());
                    st.last_landed_sha = None;
                    st.last_landed_candidate = None;
                })?;
            self.requeue_from(&q.key, None, now)?;
            tracing::error!("ecluse: {}: halted: {why}", q.key);
            return Ok(false);
        }
        let mut st = self.store.queue_state(&q.key)?;
        st.reds = 0;
        st.last_landed_sha = Some(sha.to_owned());
        st.last_landed_candidate.clone_from(&e.candidate);
        st.seen_tip = Some(sha.to_owned());
        self.store.set_queue_state(&q.key, &st)?;
        Ok(true)
    }

    /// Step 6: build the queued entries inside the window, in order, each on the candidate before it, with the merge
    /// base GitHub will use on `tip` (see `git.rs`).
    async fn build(
        &self,
        q: &QueueConfig,
        mirror: &Mirror,
        token: Option<&str>,
        tip: &str,
        root: &str,
        now: i64,
    ) -> Result<(), Error> {
        let st = self.store.queue_state(&q.key)?;
        let depth = st.depth.unwrap_or(q.depth);
        let mut budget = self
            .config
            .max_builds
            .saturating_sub(self.store.building_count()?);
        let mut on = root.to_owned();
        let mut in_window = 0;
        for e in self.store.active(&q.key)? {
            if in_window >= depth {
                break;
            }
            if e.state != EntryState::Queued {
                on = e.candidate.clone().unwrap_or_default();
                in_window += 1;
                continue;
            }
            if budget == 0 {
                break;
            }
            let message = format!(
                "écluse: {}\n\nentry {} of {}, built on {on}",
                e.title, e.id, q.key
            );
            mirror.ensure_commit(token, &e.head_sha).await?;
            match mirror.squash(&on, &e.head_sha, tip, &message).await? {
                Squash::Conflict(paths) => {
                    let detail = format!("conflicts on {}", paths.join(", "));
                    self.eject(q, mirror, token, &e, EjectReason::Conflict, &detail, now)
                        .await?;
                }
                Squash::NoCommonHistory => {
                    let detail = format!("shares no history with {tip}");
                    self.eject(q, mirror, token, &e, EjectReason::Conflict, &detail, now)
                        .await?;
                }
                Squash::Commit { sha, tree } => {
                    mirror.push(token, &sha, &e.branch()).await?;
                    self.store.change(
                        &e,
                        &EntryChange::Building {
                            built_on: &on,
                            candidate: &sha,
                            candidate_tree: &tree,
                            started: now,
                        },
                        now,
                    )?;
                    on = sha;
                    in_window += 1;
                    budget -= 1;
                }
            }
        }
        Ok(())
    }

    /// Step 7: écluse's check run on each pull request head, written when what it says changed.
    async fn report(&self, q: &QueueConfig) {
        let mut entries = self.store.active(&q.key).unwrap_or_default();
        let active = entries.len();
        entries.extend(self.store.recent(&q.key, 50).unwrap_or_default());
        for (position, e) in entries.iter().enumerate() {
            let (reported, run) = check_run_for(e, (position < active).then_some(position + 1));
            if e.reported.as_deref() == Some(reported.as_str()) {
                continue;
            }
            match self
                .forge
                .check_run(&q.key.repo, &e.head_sha, e.check_run_id, &run)
                .await
            {
                Ok(id) => {
                    let change = EntryChange::Reported {
                        check_run_id: id,
                        reported: &reported,
                    };
                    if let Err(err) = self.store.change(e, &change, e.updated) {
                        tracing::warn!("ecluse: {}: #{}: {}", q.key, e.pr, err.message());
                    }
                }
                Err(err) => {
                    tracing::warn!("ecluse: {}: #{}: check run: {}", q.key, e.pr, err.message());
                }
            }
        }
    }

    /// Entry `e` leaves the queue; every entry behind it that was building on it is built again. Its branch is
    /// deleted and its pull request told why.
    #[allow(clippy::too_many_arguments)]
    async fn eject(
        &self,
        q: &QueueConfig,
        mirror: &Mirror,
        token: Option<&str>,
        e: &Entry,
        reason: EjectReason,
        detail: &str,
        now: i64,
    ) -> Result<(), Error> {
        self.store
            .change(e, &EntryChange::Ejected { reason, detail }, now)?;
        self.requeue_from(&q.key, Some(e.id), now)?;
        if reason.is_red_build() {
            let mut st = self.store.queue_state(&q.key)?;
            st.reds += 1;
            let depth = st.depth.unwrap_or(q.depth);
            let lower = st.reds >= REDS_BEFORE_SERIAL && depth > 1;
            if lower {
                st.depth = Some(1);
            }
            self.store.set_queue_state(&q.key, &st)?;
            if lower {
                let why = format!("lowered to 1 after {} red builds in a row", st.reds);
                self.store.event(&q.key, None, kind::DEPTH, &why, now)?;
            }
        }
        if e.candidate.is_some()
            && let Err(err) = mirror.delete(token, &e.branch()).await
        {
            tracing::warn!("ecluse: {}: {}", q.key, err.message());
        }
        if !matches!(reason, EjectReason::Closed) {
            let body = format!(
                "écluse took this pull request out of the {} queue: **{}**, {detail}.{}",
                q.key.base,
                reason.as_str(),
                if e.via_label {
                    format!(
                        " Add the `{}` label again to queue it once it is fixed.",
                        q.label
                    )
                } else {
                    String::new()
                }
            );
            if let Err(err) = self.forge.comment(&q.key.repo, e.pr, &body).await {
                tracing::warn!("ecluse: {}: #{}: comment: {}", q.key, e.pr, err.message());
            }
        }
        Ok(())
    }

    /// Every building or passed entry after `after` (`None`: all of them) back to `queued`, its candidate thrown away.
    fn requeue_from(&self, key: &QueueKey, after: Option<i64>, now: i64) -> Result<(), Error> {
        for e in self.store.active(key)? {
            if after.is_none_or(|id| e.id > id) && e.state != EntryState::Queued {
                self.store.change(&e, &EntryChange::Requeued, now)?;
            }
        }
        Ok(())
    }
}

/// What an open pull request says about its entry.
fn fate_of_open(q: &QueueConfig, e: &Entry, p: &Pull) -> Fate {
    if p.head_sha != e.head_sha {
        Fate::Leaves(
            EjectReason::HeadMoved,
            format!("its head moved to {}", p.head_sha),
        )
    } else if p.draft {
        Fate::Leaves(EjectReason::Dequeued, "it became a draft".to_owned())
    } else if e.via_label && !p.labels.iter().any(|l| l.eq_ignore_ascii_case(&q.label)) {
        Fate::Leaves(
            EjectReason::Dequeued,
            format!("the `{}` label was removed", q.label),
        )
    } else {
        Fate::Stays
    }
}

/// GitHub's default squash title: the pull request's title and number.
pub fn squash_title(title: &str, number: u64) -> String {
    format!("{title} (#{number})")
}

/// What écluse's check run says for `e`, `position` its place in the queue while it is in it; with the key
/// `reported` stores to write it only when it changes.
fn check_run_for(e: &Entry, position: Option<usize>) -> (String, CheckRun) {
    let branch = e.branch();
    let run = |status, conclusion, title: String, summary: String| CheckRun {
        status,
        conclusion,
        title,
        summary,
    };
    match e.state {
        EntryState::Queued => {
            let at = position.unwrap_or(0);
            (
                format!("queued:{at}"),
                run(
                    "queued",
                    None,
                    format!("queued, position {at}"),
                    format!("entry {} of {}", e.id, e.queue),
                ),
            )
        }
        EntryState::Building => (
            format!("building:{}", e.candidate.as_deref().unwrap_or_default()),
            run(
                "in_progress",
                None,
                format!("building on {branch}"),
                format!(
                    "candidate {} on {}",
                    e.candidate.as_deref().unwrap_or("?"),
                    e.built_on.as_deref().unwrap_or("?")
                ),
            ),
        ),
        EntryState::Passed => (
            "passed".to_owned(),
            run(
                "in_progress",
                None,
                "tested, landing".to_owned(),
                format!("candidate {}", e.candidate.as_deref().unwrap_or("?")),
            ),
        ),
        EntryState::Landed => (
            "landed".to_owned(),
            run(
                "completed",
                Some("success"),
                "landed".to_owned(),
                format!("merged as {}", e.landed_sha.as_deref().unwrap_or("?")),
            ),
        ),
        EntryState::Ejected => {
            let reason = e.eject_reason.map_or("ejected", EjectReason::as_str);
            let conclusion = match e.eject_reason {
                Some(EjectReason::Dequeued | EjectReason::Closed) => "neutral",
                _ => "failure",
            };
            (
                "ejected".to_owned(),
                run(
                    "completed",
                    Some(conclusion),
                    format!("out of the queue: {reason}"),
                    e.detail.clone().unwrap_or_default(),
                ),
            )
        }
    }
}

#[cfg(test)]
mod tests;
