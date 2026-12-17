#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic
)]

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use overlord_core::Error;

use super::*;
use crate::config::Config;
use crate::git::testing::{Remote, git, git_output};
use crate::github::BoxFuture;
use crate::model::{CheckState, CheckStatus};

/// GitHub, played by a local bare repository: a merge is a real `-s resolve` squash pushed to the base.
struct FakeForge {
    remote: Remote,
    pulls: Mutex<BTreeMap<u64, Pull>>,
    checks: Mutex<HashMap<String, Vec<CheckState>>>,
    runs: Mutex<Vec<(u64, String, CheckRun)>>,
    comments: Mutex<Vec<(u64, String)>>,
    /// The next merge writes this extra file: a tree CI never tested.
    tamper: Mutex<bool>,
    /// The next merge happens but its answer is lost.
    lose_answer: Mutex<bool>,
    merges: Mutex<u32>,
}

impl FakeForge {
    fn new(remote: Remote) -> FakeForge {
        FakeForge {
            remote,
            pulls: Mutex::new(BTreeMap::new()),
            checks: Mutex::new(HashMap::new()),
            runs: Mutex::new(Vec::new()),
            comments: Mutex::new(Vec::new()),
            tamper: Mutex::new(false),
            lose_answer: Mutex::new(false),
            merges: Mutex::new(0),
        }
    }

    /// Open pull request `n` with `files`, labelled `queue`.
    fn open(&self, n: u64, files: &[(&str, &str)]) -> String {
        let head = self.remote.pull(n, files);
        self.pulls.lock().unwrap().insert(
            n,
            Pull {
                number: n,
                open: true,
                merged: false,
                draft: false,
                head_sha: head.clone(),
                base_ref: "main".to_owned(),
                title: format!("feat: pr {n}"),
                body: String::new(),
                labels: vec!["queue".to_owned()],
                merge_commit_sha: None,
            },
        );
        head
    }

    fn set(&self, sha: &str, name: &str, status: CheckStatus) {
        let mut checks = self.checks.lock().unwrap();
        let list = checks.entry(sha.to_owned()).or_default();
        list.retain(|c| c.name != name);
        list.push(CheckState {
            name: name.to_owned(),
            status,
            url: Some(format!("https://ci/{name}")),
        });
    }

    fn with_pull(&self, n: u64, f: impl FnOnce(&mut Pull)) {
        f(self.pulls.lock().unwrap().get_mut(&n).unwrap());
    }

    fn last_run(&self, head: &str) -> CheckRun {
        self.runs
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(_, h, _)| h == head)
            .unwrap()
            .2
            .clone()
    }

    fn do_merge(&self, number: u64, head: &str, title: &str) -> MergeAnswer {
        let pull = self.pulls.lock().unwrap().get(&number).cloned().unwrap();
        if pull.head_sha != head {
            return MergeAnswer::HeadMoved("Head branch was modified".to_owned());
        }
        let w = &self.remote.work;
        let tip = self.remote.tip("main").unwrap();
        git(w, &["checkout", "--quiet", "--force", "--detach", &tip]);
        git(
            w,
            &[
                "fetch",
                "--quiet",
                "origin",
                &format!("refs/pull/{number}/head"),
            ],
        );
        let merged = git_output(
            w,
            &[
                "merge",
                "--quiet",
                "--no-commit",
                "--no-ff",
                "-s",
                "resolve",
                head,
            ],
        );
        if !merged.status.success() {
            git_output(w, &["merge", "--abort"]);
            git(w, &["reset", "--quiet", "--hard", &tip]);
            return MergeAnswer::NotMergeable("Pull Request has merge conflicts".to_owned());
        }
        if std::mem::take(&mut *self.tamper.lock().unwrap()) {
            std::fs::write(w.join("surprise.txt"), "not tested\n").unwrap();
            git(w, &["add", "surprise.txt"]);
        }
        let tree = git(w, &["write-tree"]);
        let sha = git(w, &["commit-tree", &tree, "-p", &tip, "-m", title]);
        git(w, &["reset", "--quiet", "--hard", &tip]);
        git(
            w,
            &[
                "push",
                "--quiet",
                "origin",
                &format!("{sha}:refs/heads/main"),
            ],
        );
        self.with_pull(number, |p| {
            p.open = false;
            p.merged = true;
            p.merge_commit_sha = Some(sha.clone());
        });
        *self.merges.lock().unwrap() += 1;
        if std::mem::take(&mut *self.lose_answer.lock().unwrap()) {
            return MergeAnswer::Failed("connection reset".to_owned());
        }
        MergeAnswer::Merged(sha)
    }
}

impl Forge for FakeForge {
    fn git_token<'a>(&'a self, _: &'a RepoName) -> BoxFuture<'a, Result<Option<String>, Error>> {
        Box::pin(async { Ok(None) })
    }
    fn open_pulls<'a>(
        &'a self,
        _: &'a RepoName,
        base: &'a str,
    ) -> BoxFuture<'a, Result<Vec<Pull>, Error>> {
        let pulls = self
            .pulls
            .lock()
            .unwrap()
            .values()
            .filter(|p| p.open && p.base_ref == base)
            .cloned()
            .collect();
        Box::pin(async move { Ok(pulls) })
    }
    fn pull<'a>(&'a self, _: &'a RepoName, number: u64) -> BoxFuture<'a, Result<Pull, Error>> {
        let p = self.pulls.lock().unwrap().get(&number).cloned();
        Box::pin(async move { p.ok_or_else(|| Error::NotFound(format!("#{number}"))) })
    }
    fn checks<'a>(
        &'a self,
        _: &'a RepoName,
        sha: &'a str,
    ) -> BoxFuture<'a, Result<Vec<CheckState>, Error>> {
        let c = self
            .checks
            .lock()
            .unwrap()
            .get(sha)
            .cloned()
            .unwrap_or_default();
        Box::pin(async move { Ok(c) })
    }
    fn merge<'a>(
        &'a self,
        _: &'a RepoName,
        n: u64,
        head: &'a str,
        title: &'a str,
        _: &'a str,
    ) -> BoxFuture<'a, MergeAnswer> {
        let answer = self.do_merge(n, head, title);
        Box::pin(async move { answer })
    }
    fn check_run<'a>(
        &'a self,
        _: &'a RepoName,
        head: &'a str,
        id: Option<u64>,
        run: &'a CheckRun,
    ) -> BoxFuture<'a, Result<u64, Error>> {
        let mut runs = self.runs.lock().unwrap();
        let id = id.unwrap_or(u64::try_from(runs.len()).unwrap() + 1);
        runs.push((id, head.to_owned(), run.clone()));
        Box::pin(async move { Ok(id) })
    }
    fn comment<'a>(
        &'a self,
        _: &'a RepoName,
        n: u64,
        body: &'a str,
    ) -> BoxFuture<'a, Result<(), Error>> {
        self.comments.lock().unwrap().push((n, body.to_owned()));
        Box::pin(async { Ok(()) })
    }
    fn remove_label<'a>(
        &'a self,
        _: &'a RepoName,
        n: u64,
        label: &'a str,
    ) -> BoxFuture<'a, Result<(), Error>> {
        if let Some(p) = self.pulls.lock().unwrap().get_mut(&n) {
            p.labels.retain(|l| l != label);
        }
        Box::pin(async { Ok(()) })
    }
}

const LINT: &str = "ci/woodpecker/push/lint";
const TEST: &str = "ci/woodpecker/push/test";

struct Rig {
    tmp: tempfile::TempDir,
    forge: Arc<FakeForge>,
    engine: Engine,
    key: QueueKey,
    now: i64,
}

impl Rig {
    fn new(depth: u32) -> Rig {
        let tmp = tempfile::tempdir().unwrap();
        let remote = Remote::new(
            tmp.path(),
            &[("a.txt", "a\n"), ("b.txt", "b\n"), ("c.txt", "c\n")],
        );
        // The repository `o/remote.git` is `<tmp>/o/remote.git`, a link to the remote.
        std::fs::create_dir_all(tmp.path().join("o")).unwrap();
        std::os::unix::fs::symlink(&remote.bare, tmp.path().join("o").join("remote.git")).unwrap();
        let toml = format!(
            "max_builds = 10\ngit_url = \"{}/{{repo}}\"\n[[queue]]\nrepo = \"o/remote.git\"\nbase = \"main\"\n\
             depth = {depth}\ncheck_timeout_minutes = 30\nqueue_checks = [\"{LINT}\", \"{TEST}\"]\n",
            tmp.path().display()
        );
        let config = Arc::new(Config::parse(&toml).unwrap());
        let key = config.queues[0].key.clone();
        let forge = Arc::new(FakeForge::new(remote));
        let engine = Engine::new(
            config,
            Store::in_memory().unwrap(),
            forge.clone(),
            tmp.path().join("mirrors"),
        );
        Rig {
            tmp,
            forge,
            engine,
            key,
            now: 1_000,
        }
    }

    async fn tick(&mut self) {
        self.now += 20;
        let q = self.engine.config().queues[0].clone();
        self.engine.tick_queue(&q, self.now).await.unwrap();
    }

    fn entries(&self) -> Vec<Entry> {
        let mut all = self.engine.store().recent(&self.key, 100).unwrap();
        all.extend(self.engine.store().active(&self.key).unwrap());
        all.sort_by_key(|e| e.id);
        all
    }

    fn entry(&self, pr: u64) -> Entry {
        self.entries()
            .into_iter()
            .rev()
            .find(|e| e.pr == pr)
            .unwrap()
    }

    fn states(&self) -> Vec<(u64, EntryState)> {
        self.entries().iter().map(|e| (e.pr, e.state)).collect()
    }

    /// Both required checks on `pr`'s candidate, `status`.
    fn ci(&self, pr: u64, status: CheckStatus) {
        let c = self.entry(pr).candidate.expect("a candidate");
        self.forge.set(&c, LINT, CheckStatus::Success);
        self.forge.set(&c, TEST, status);
    }

    fn main_file(&self, path: &str) -> Option<String> {
        self.forge.remote.file("main", path)
    }

    fn queue_state(&self) -> QueueState {
        self.engine.store().queue_state(&self.key).unwrap()
    }
}

#[tokio::test]
async fn depth_one_builds_lands_and_checks_each_entry_in_turn() {
    let mut r = Rig::new(1);
    r.forge.open(1, &[("a.txt", "a1\n")]);
    r.forge.open(2, &[("b.txt", "b2\n")]);
    r.tick().await;
    assert_eq!(
        r.states(),
        [(1, EntryState::Building), (2, EntryState::Queued)]
    );
    let e1 = r.entry(1);
    assert_eq!(
        r.forge.remote.tip(&e1.branch()),
        e1.candidate,
        "the candidate is pushed to mq/main/<id>"
    );
    assert_eq!(r.forge.last_run(&e1.head_sha).status, "in_progress");

    r.ci(1, CheckStatus::Pending);
    r.tick().await;
    assert_eq!(
        r.entry(1).state,
        EntryState::Building,
        "a pending check holds the entry"
    );

    r.ci(1, CheckStatus::Success);
    r.tick().await;
    assert_eq!(
        r.states(),
        [(1, EntryState::Landed), (2, EntryState::Building)]
    );
    let landed = r.entry(1).landed_sha.unwrap();
    assert_eq!(r.forge.remote.tip("main").as_deref(), Some(landed.as_str()));
    assert_eq!(
        r.forge.remote.tree(&landed),
        r.entry(1).candidate_tree.unwrap(),
        "the landed tree is the tested one"
    );
    assert_eq!(
        r.forge.remote.tip(&e1.branch()),
        None,
        "a landed entry's branch is deleted"
    );
    assert_eq!(
        r.entry(2).built_on,
        e1.candidate,
        "the next entry builds on the landed candidate, whose tree the base now has"
    );
    let run = r.forge.last_run(&e1.head_sha);
    assert_eq!((run.status, run.conclusion), ("completed", Some("success")));
    assert!(
        r.forge.pulls.lock().unwrap()[&1].labels.is_empty(),
        "the label comes off once it left the queue"
    );

    r.ci(2, CheckStatus::Success);
    r.tick().await;
    assert_eq!(
        r.states(),
        [(1, EntryState::Landed), (2, EntryState::Landed)]
    );
    assert_eq!(r.main_file("a.txt").as_deref(), Some("a1\n"));
    assert_eq!(r.main_file("b.txt").as_deref(), Some("b2\n"));
    assert_eq!(r.queue_state().halted, None);
}

/// overlord#251: a pull request rebased onto écluse's last landing, appending to the tail of a file that landing also
/// appended to. It merges onto the landed commit; it must merge onto the landed candidate too (same tree, but parent
/// the commit before that landing), so the merge base has to come from the base tip, not the candidate's ancestry.
#[tokio::test]
async fn a_pull_request_rebased_onto_the_last_landing_builds_on_its_candidate_without_conflict() {
    let mut r = Rig::new(1);
    r.forge.open(1, &[("a.txt", "a\none\n")]);
    r.tick().await;
    r.ci(1, CheckStatus::Success);
    r.tick().await;
    assert_eq!(r.states(), [(1, EntryState::Landed)]);
    let landed = r.entry(1).landed_sha.unwrap();
    let c1 = r.entry(1).candidate.unwrap();
    assert_ne!(landed, c1, "GitHub's squash is its own commit");

    let head2 = r.forge.open(2, &[("a.txt", "a\none\ntwo\n")]);
    assert_eq!(
        git(&r.forge.remote.bare, &["rev-parse", &format!("{head2}^")]),
        landed,
        "pull request 2 descends from the landed commit, not from the candidate"
    );
    r.tick().await;
    assert_eq!(
        r.states(),
        [(1, EntryState::Landed), (2, EntryState::Building)],
        "no conflict: {:?}",
        r.forge.comments.lock().unwrap()
    );
    assert_eq!(
        r.entry(2).built_on.as_deref(),
        Some(c1.as_str()),
        "the window still builds on the landed candidate"
    );
    r.ci(2, CheckStatus::Success);
    r.tick().await;
    assert_eq!(
        r.states(),
        [(1, EntryState::Landed), (2, EntryState::Landed)]
    );
    assert_eq!(r.main_file("a.txt").as_deref(), Some("a\none\ntwo\n"));
    assert_eq!(
        r.queue_state().halted,
        None,
        "the landed tree is the tested one"
    );
}

/// The same head, stacked behind an entry built on the landed candidate before that landing.
#[tokio::test]
async fn a_pull_request_rebased_onto_the_last_landing_builds_behind_an_older_build_without_conflict()
 {
    let mut r = Rig::new(2);
    r.forge.open(1, &[("a.txt", "a\none\n")]);
    r.forge.open(2, &[("b.txt", "b2\n")]);
    r.tick().await;
    r.ci(1, CheckStatus::Success);
    r.tick().await;
    assert_eq!(
        r.states(),
        [(1, EntryState::Landed), (2, EntryState::Building)]
    );
    let c2 = r.entry(2).candidate.unwrap();

    r.forge.open(3, &[("a.txt", "a\none\nthree\n")]);
    r.tick().await;
    assert_eq!(
        r.states(),
        [
            (1, EntryState::Landed),
            (2, EntryState::Building),
            (3, EntryState::Building)
        ],
        "no conflict: {:?}",
        r.forge.comments.lock().unwrap()
    );
    assert_eq!(r.entry(3).built_on.as_deref(), Some(c2.as_str()));
    r.ci(2, CheckStatus::Success);
    r.ci(3, CheckStatus::Success);
    r.tick().await;
    assert_eq!(
        r.states(),
        [
            (1, EntryState::Landed),
            (2, EntryState::Landed),
            (3, EntryState::Landed)
        ]
    );
    assert_eq!(r.main_file("a.txt").as_deref(), Some("a\none\nthree\n"));
    assert_eq!(r.main_file("b.txt").as_deref(), Some("b2\n"));
    assert_eq!(r.queue_state().halted, None);
}

/// overlord#254: GitHub lists a head that `refs/pull/<n>/head` does not point at yet, so fetching that ref leaves the
/// head out of the clone. The build fetches it by sha instead of calling the failed merge a conflict.
#[tokio::test]
async fn a_head_the_pull_ref_does_not_reach_yet_is_fetched_and_built_not_ejected() {
    let mut r = Rig::new(1);
    r.forge.open(1, &[("a.txt", "a1\n")]);
    let newer = r
        .forge
        .remote
        .commit_on("pr1", None, &[("b.txt", "b1\n")], "pr 1, pushed again");
    r.forge.with_pull(1, |p| p.head_sha.clone_from(&newer));
    r.tick().await;
    assert_eq!(
        r.states(),
        [(1, EntryState::Building)],
        "not ejected: {:?}",
        r.forge.comments.lock().unwrap()
    );
    let c = r.entry(1).candidate.unwrap();
    assert_eq!(r.forge.remote.file(&c, "b.txt").as_deref(), Some("b1\n"));
}

#[tokio::test]
async fn a_red_build_ejects_its_entry_and_rebuilds_the_ones_behind_it_without_it() {
    let mut r = Rig::new(2);
    r.forge.open(1, &[("a.txt", "a1\n")]);
    r.forge.open(2, &[("b.txt", "b2\n")]);
    r.forge.open(3, &[("c.txt", "c3\n")]);
    r.tick().await;
    assert_eq!(
        r.states(),
        [
            (1, EntryState::Building),
            (2, EntryState::Building),
            (3, EntryState::Queued)
        ]
    );
    let first_c2 = r.entry(2).candidate.unwrap();
    assert_eq!(
        r.entry(2).built_on,
        r.entry(1).candidate,
        "the second build carries the first"
    );

    r.ci(1, CheckStatus::Failure);
    r.tick().await;
    assert_eq!(
        r.states(),
        [
            (1, EntryState::Ejected),
            (2, EntryState::Building),
            (3, EntryState::Building)
        ]
    );
    let e1 = r.entry(1);
    assert_eq!(e1.eject_reason, Some(EjectReason::ChecksFailed));
    assert!(
        e1.detail
            .unwrap()
            .contains("https://ci/ci/woodpecker/push/test"),
        "the red check's link is kept"
    );
    let tip = r.forge.remote.tip("main").unwrap();
    assert_eq!(
        r.entry(2).built_on.as_deref(),
        Some(tip.as_str()),
        "rebuilt on the base, without #1"
    );
    assert_ne!(r.entry(2).candidate.unwrap(), first_c2);
    assert_eq!(
        r.forge
            .remote
            .file(&r.entry(2).branch(), "a.txt")
            .as_deref(),
        Some("a\n")
    );
    let comments = r.forge.comments.lock().unwrap().clone();
    assert!(
        comments
            .iter()
            .any(|(n, b)| *n == 1 && b.contains("checks_failed") && b.contains("label again"))
    );
    let run = r.forge.last_run(&e1.head_sha);
    assert_eq!(
        run.conclusion,
        Some("failure"),
        "overlord reads the red check run as the ejection"
    );
    assert_eq!(
        r.forge.pulls.lock().unwrap()[&1].labels,
        Vec::<String>::new()
    );

    r.tick().await;
    assert_eq!(
        r.entry(1).state,
        EntryState::Ejected,
        "a removed label is not re-queued"
    );
}

#[tokio::test]
async fn a_pull_request_that_does_not_merge_onto_the_one_ahead_is_ejected_with_its_paths() {
    let mut r = Rig::new(2);
    r.forge.open(1, &[("a.txt", "one\n")]);
    r.forge.open(2, &[("a.txt", "two\n")]);
    r.tick().await;
    assert_eq!(
        r.states(),
        [(1, EntryState::Building), (2, EntryState::Ejected)]
    );
    let e2 = r.entry(2);
    assert_eq!(
        (e2.eject_reason, e2.detail.as_deref()),
        (Some(EjectReason::Conflict), Some("conflicts on a.txt"))
    );
}

#[tokio::test]
async fn a_head_that_moves_a_draft_or_a_removed_label_takes_the_entry_out() {
    let mut r = Rig::new(3);
    r.forge.open(1, &[("a.txt", "a1\n")]);
    r.forge.open(2, &[("b.txt", "b2\n")]);
    r.forge.open(3, &[("c.txt", "c3\n")]);
    r.tick().await;
    let moved = r
        .forge
        .remote
        .commit_on("pr1", None, &[("a.txt", "a1 fixed\n")], "fix");
    r.forge.remote.set_pull_head(1, &moved);
    r.forge.with_pull(1, |p| p.head_sha = moved.clone());
    r.forge.with_pull(2, |p| p.draft = true);
    r.forge.with_pull(3, |p| p.labels.clear());
    r.tick().await;
    let reasons: Vec<_> = (1..=3).map(|n| r.entry(n).eject_reason).collect();
    assert_eq!(
        reasons,
        [
            Some(EjectReason::HeadMoved),
            Some(EjectReason::Dequeued),
            Some(EjectReason::Dequeued)
        ]
    );
    r.forge
        .with_pull(1, |p| p.labels = vec!["queue".to_owned()]);
    r.tick().await;
    let again = r.entry(1);
    assert_eq!(
        (again.head_sha.as_str(), again.state),
        (moved.as_str(), EntryState::Building),
        "re-labelled at its new head"
    );
}

#[tokio::test]
async fn someone_elses_push_to_the_base_rebuilds_every_build_on_the_new_tip() {
    let mut r = Rig::new(2);
    r.forge.open(1, &[("a.txt", "a1\n")]);
    r.forge.open(2, &[("b.txt", "b2\n")]);
    r.tick().await;
    let pushed = r
        .forge
        .remote
        .commit_on("main", None, &[("z.txt", "admin\n")], "admin bypass");
    r.tick().await;
    assert_eq!(r.entry(1).built_on.as_deref(), Some(pushed.as_str()));
    assert_eq!(r.entry(2).built_on, r.entry(1).candidate);
    let events = r.engine.store().events(Some(&r.key), 0).unwrap();
    assert!(
        events
            .iter()
            .any(|e| e.kind == kind::BASE_MOVED && e.detail == pushed)
    );
    assert_eq!(events.iter().filter(|e| e.kind == kind::REBUILD).count(), 2);
}

#[tokio::test]
async fn a_landed_tree_that_is_not_the_tested_one_halts_the_queue() {
    let mut r = Rig::new(2);
    r.forge.open(1, &[("a.txt", "a1\n")]);
    r.forge.open(2, &[("b.txt", "b2\n")]);
    r.tick().await;
    r.ci(1, CheckStatus::Success);
    r.ci(2, CheckStatus::Success);
    *r.forge.tamper.lock().unwrap() = true;
    r.tick().await;
    let halted = r.queue_state().halted.expect("halted");
    assert!(halted.contains("but CI tested tree"), "{halted}");
    assert_eq!(
        r.states(),
        [(1, EntryState::Landed), (2, EntryState::Queued)]
    );
    assert_eq!(
        *r.forge.merges.lock().unwrap(),
        1,
        "nothing lands after the mismatch"
    );
    r.tick().await;
    assert_eq!(
        r.entry(2).state,
        EntryState::Queued,
        "a halted queue builds nothing"
    );

    r.engine
        .store()
        .update_queue(&r.key, kind::RESUMED, "test", r.now, |st| st.halted = None)
        .unwrap();
    r.tick().await;
    let tip = r.forge.remote.tip("main").unwrap();
    assert_eq!(
        r.entry(2).built_on.as_deref(),
        Some(tip.as_str()),
        "resumed, it builds on the tip as it is"
    );
}

#[tokio::test]
async fn a_merge_whose_answer_was_lost_is_found_merged_and_finished() {
    let mut r = Rig::new(1);
    r.forge.open(1, &[("a.txt", "a1\n")]);
    r.forge.open(2, &[("b.txt", "b2\n")]);
    r.tick().await;
    r.ci(1, CheckStatus::Success);
    *r.forge.lose_answer.lock().unwrap() = true;
    r.tick().await;
    assert_eq!(r.entry(1).state, EntryState::Passed);
    r.tick().await;
    assert_eq!(
        r.states(),
        [(1, EntryState::Landed), (2, EntryState::Building)]
    );
    assert_eq!(r.queue_state().halted, None);
    assert_eq!(*r.forge.merges.lock().unwrap(), 1, "merged once");
}

#[tokio::test]
async fn a_build_past_the_check_timeout_is_ejected() {
    let mut r = Rig::new(1);
    r.forge.open(1, &[("a.txt", "a1\n")]);
    r.tick().await;
    r.now += 31 * 60;
    r.tick().await;
    let e = r.entry(1);
    assert_eq!(e.eject_reason, Some(EjectReason::Timeout));
    assert!(e.detail.unwrap().contains(LINT));
}

#[tokio::test]
async fn three_red_builds_in_a_row_drop_the_queue_to_depth_one() {
    let mut r = Rig::new(3);
    for n in 1..=4 {
        r.forge.open(n, &[(&format!("f{n}.txt"), "x\n")]);
    }
    r.tick().await;
    for n in 1..=3 {
        r.ci(n, CheckStatus::Failure);
        r.tick().await;
    }
    assert_eq!(r.queue_state().depth, Some(1));
    assert_eq!(r.states().last(), Some(&(4, EntryState::Building)));
    r.ci(4, CheckStatus::Success);
    r.tick().await;
    assert_eq!(
        (r.entry(4).state, r.queue_state().reds),
        (EntryState::Landed, 0)
    );
}

#[tokio::test]
async fn the_fleet_budget_caps_builds_in_flight() {
    let mut r = Rig::new(3);
    let config = Arc::new(Config {
        max_builds: 1,
        ..r.engine.config().clone()
    });
    r.engine = Engine::new(
        config,
        Store::in_memory().unwrap(),
        r.forge.clone(),
        r.tmp.path().join("mirrors"),
    );
    r.forge.open(1, &[("a.txt", "a1\n")]);
    r.forge.open(2, &[("b.txt", "b2\n")]);
    r.tick().await;
    assert_eq!(
        r.states(),
        [(1, EntryState::Building), (2, EntryState::Queued)]
    );
}

#[tokio::test]
async fn a_paused_queue_admits_builds_and_lands_nothing_but_still_reads_ci() {
    let mut r = Rig::new(1);
    r.forge.open(1, &[("a.txt", "a1\n")]);
    r.tick().await;
    r.engine
        .store()
        .update_queue(&r.key, kind::PAUSED, "test", r.now, |st| st.paused = true)
        .unwrap();
    r.forge.open(2, &[("b.txt", "b2\n")]);
    r.ci(1, CheckStatus::Success);
    r.tick().await;
    assert_eq!(r.states(), [(1, EntryState::Passed)]);
    assert_eq!(*r.forge.merges.lock().unwrap(), 0);
}

#[tokio::test]
async fn the_api_admits_only_what_the_label_would_and_is_idempotent() {
    let mut r = Rig::new(1);
    let head = r.forge.open(1, &[("a.txt", "a1\n")]);
    r.forge.with_pull(1, |p| p.labels.clear());
    let e = r.engine.clone();
    let refused = e
        .enqueue(&r.key, 1, "deadbeef", "", "", "api:t", 1)
        .await
        .unwrap()
        .unwrap_err();
    assert!(refused.contains("head is"), "{refused}");
    r.forge.with_pull(1, |p| p.draft = true);
    assert!(
        e.enqueue(&r.key, 1, &head, "", "", "api:t", 1)
            .await
            .unwrap()
            .unwrap_err()
            .contains("draft")
    );
    r.forge.with_pull(1, |p| p.draft = false);
    let first = e
        .enqueue(
            &r.key,
            1,
            &head,
            "feat(x): y (#1)",
            "Changelog: feat(x): y",
            "api:t",
            1,
        )
        .await
        .unwrap()
        .unwrap();
    let again = e
        .enqueue(&r.key, 1, &head, "", "", "api:t", 2)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first.id, again.id);
    assert!(!first.via_label && first.label_cleared);
    r.tick().await;
    assert_eq!(
        r.entry(1).state,
        EntryState::Building,
        "an API entry needs no label"
    );
    r.ci(1, CheckStatus::Success);
    r.tick().await;
    let landed = r.entry(1).landed_sha.unwrap();
    assert_eq!(
        git(&r.forge.remote.bare, &["log", "-1", "--format=%s", &landed]),
        "feat(x): y (#1)"
    );
    let other = QueueKey {
        repo: r.key.repo.clone(),
        base: "dev".to_owned(),
    };
    assert!(
        e.enqueue(&other, 1, &head, "", "", "api:t", 3)
            .await
            .unwrap()
            .unwrap_err()
            .contains("no queue")
    );
}

#[tokio::test]
async fn admission_checks_hold_a_labelled_pull_request_until_green() {
    let mut r = Rig::new(1);
    let config = Arc::new({
        let mut c = r.engine.config().clone();
        c.queues[0].admission_checks = vec!["ci/woodpecker/pr/*".to_owned()];
        c
    });
    r.engine = Engine::new(
        config,
        Store::in_memory().unwrap(),
        r.forge.clone(),
        r.tmp.path().join("mirrors"),
    );
    let head = r.forge.open(1, &[("a.txt", "a1\n")]);
    r.forge
        .set(&head, "ci/woodpecker/pr/lint", CheckStatus::Pending);
    r.tick().await;
    assert_eq!(r.states(), []);
    r.forge
        .set(&head, "ci/woodpecker/pr/lint", CheckStatus::Success);
    r.tick().await;
    assert_eq!(r.states(), [(1, EntryState::Building)]);
}

#[tokio::test]
async fn a_pull_request_closed_or_merged_elsewhere_leaves_without_a_comment() {
    let mut r = Rig::new(2);
    r.forge.open(1, &[("a.txt", "a1\n")]);
    r.forge.open(2, &[("b.txt", "b2\n")]);
    r.tick().await;
    r.forge.with_pull(1, |p| p.open = false);
    r.tick().await;
    assert_eq!(r.entry(1).eject_reason, Some(EjectReason::Closed));
    assert_eq!(*r.forge.comments.lock().unwrap(), []);
    assert_eq!(
        r.entry(2).built_on,
        r.forge.remote.tip("main"),
        "rebuilt without the closed one"
    );
}

#[tokio::test]
async fn dequeue_takes_an_entry_out_and_refuses_a_finished_one() {
    let mut r = Rig::new(1);
    r.forge.open(1, &[("a.txt", "a1\n")]);
    r.tick().await;
    let id = r.entry(1).id;
    let out = r
        .engine
        .dequeue(id, "by test", r.now)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(out.eject_reason, Some(EjectReason::Dequeued));
    assert_eq!(r.forge.remote.tip(&out.branch()), None);
    assert!(
        r.engine
            .dequeue(id, "again", r.now)
            .await
            .unwrap()
            .unwrap_err()
            .contains("already ejected")
    );
}
