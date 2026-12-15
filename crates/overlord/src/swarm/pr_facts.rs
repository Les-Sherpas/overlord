//! A ticket's pull request, read from GitHub rather than typed. overlordd asks for the newest pull request whose head is
//! the ticket's branch, or its newest link's once the worktree cannot name its branch; a ticket with no worktree is
//! read by `feat/<slug>` on the repository of its newest merge slot, and one with neither is never read. Each ticket is
//! asked at most once per `PR_TTL_SECONDS`, `TICKETS_PER_ROUND` of them a round, the longest unread first; a failed read
//! keeps what was last recorded.
//!
//! The same read also records the ticket's whole set of pull requests (`task_links`, [`super::pr_set`]): the pull
//! requests of its branches and of every branch its worktree checked out, those naming it in their body, those stacked
//! on them and those of its merge slots, each with the state GitHub reports.
//!
//! GitHub is asked once per repository per round (`merge::gh_batch`), as the repository's `gh` account: the newest pull
//! request of every due ticket's branch, the pull requests recorded by URL or to settle, and the open list the sets are
//! claimed from. A repository whose read fails fails its tickets' reads that round, and they wait their TTL.
//!
//! Light model: what was read goes on the ticket's links (`task_links`) and the checks on a pull request's head on its
//! link (`store::task_link_checks`, the Tasks page's "waits on CI"); the merge slots own the rest, so the read times
//! and states TS kept in `pr_ts` and `pr_state` live in the
//! pass's memory ([`PrMemory`]): a restart reads every due ticket again, `TICKETS_PER_ROUND` a round. A closed ticket is
//! still read for `DONE_WINDOW_SECONDS` while its pull request was last seen open or never read.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::{Call, Exec};
use overlord_core::github::{GithubRepo, PrState, check_reads, origin_repo_of, repo_name};
use overlord_core::json::js_trim;
use overlord_db::Db;

use super::Swarm;
use super::pr_set::{read_set, ticket_branches, worktree_repo};
use super::worktree::subject_branch;
use crate::daemon::boot::Pass;
use crate::future::BoxFuture;
use crate::github_app::daemon::DaemonGithub;
use crate::merge::attach::{AttachCtx, adopt_repo_name};
use crate::merge::gh::PrView;
use crate::merge::gh_batch::{RepoAsk, RepoRead, read_repo_prs};
use crate::merge::policy::gh_account;
use crate::store::task_link_checks;
use crate::store::task_links::{self, Held, How, Row};

/// One read every five minutes per ticket.
pub const PR_TTL_SECONDS: f64 = 300.0;

/// A closed ticket is still read this long after it closed, so a pull request left open behind it is seen.
pub const DONE_WINDOW_SECONDS: f64 = 7.0 * 86_400.0;

/// At most this many tickets a round: GitHub is one call per repository, so what bounds a round is each ticket's local
/// `git` reads (its branch, its origin, its reflog).
pub const TICKETS_PER_ROUND: usize = 32;

/// Per `(workspace, slug)`, the last read; what TS kept in `pr_ts` and `pr_state`.
pub type PrMemory = HashMap<(String, String), (f64, Option<PrState>)>;

/// One ticket the pass may read.
#[derive(Debug, Clone)]
struct Due {
    workspace: String,
    slug: String,
    worktree: Option<String>,
    branch: Option<String>,
    /// Its newest link's pull request, as (`owner/name`, number).
    primary: Option<(String, i64)>,
    closed: bool,
    slot_repo: Option<String>,
}

/// The tickets a read may concern: open, or closed within the window, with a worktree or a merge slot.
fn candidates(db: &Db, now: f64) -> Result<Vec<Due>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT workspace, slug, worktree, closed_ts IS NOT NULL, branch,
           (SELECT repo FROM merge_slot q WHERE q.workspace = subjects.workspace AND q.slug = subjects.slug
             ORDER BY ordered_ts DESC LIMIT 1),
           (SELECT p.repo FROM task_links p WHERE p.workspace = subjects.workspace AND p.slug = subjects.slug
              AND p.pr IS NOT NULL ORDER BY p.link_id DESC LIMIT 1),
           (SELECT p.pr FROM task_links p WHERE p.workspace = subjects.workspace AND p.slug = subjects.slug
              AND p.pr IS NOT NULL ORDER BY p.link_id DESC LIMIT 1)
         FROM subjects
        WHERE (worktree IS NOT NULL OR EXISTS (SELECT 1 FROM merge_slot q WHERE q.workspace = subjects.workspace
                 AND q.slug = subjects.slug))
          AND (closed_ts IS NULL OR closed_ts >= ?)
        ORDER BY workspace, slug",
    )?;
    let rows = stmt
        .query_map([now - DONE_WINDOW_SECONDS], |r| {
            Ok(Due {
                workspace: r.get(0)?,
                slug: r.get(1)?,
                worktree: r.get(2)?,
                closed: r.get(3)?,
                branch: r.get(4)?,
                slot_repo: r.get(5)?,
                primary: match (r.get::<_, Option<String>>(6)?, r.get::<_, Option<i64>>(7)?) {
                    (Some(repo), Some(pr)) => Some((repo, pr)),
                    _ => None,
                },
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// `owner/repo` of a merge slot; none for one that names no `owner/repo`.
fn slot_github_repo(repo: Option<&str>) -> Option<GithubRepo> {
    let mut parts = repo?.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    (!owner.is_empty() && !name.is_empty() && parts.next().is_none()).then(|| GithubRepo {
        owner: owner.to_owned(),
        repo: name.to_owned(),
    })
}

/// The branch a worktree is on and the repository its `origin` names; none when the worktree cannot say.
pub(crate) fn branch_of(exec: &dyn Exec, worktree: &str) -> Option<(String, GithubRepo)> {
    let head = exec.run(&Call::new([
        "git",
        "-C",
        worktree,
        "rev-parse",
        "--abbrev-ref",
        "HEAD",
    ]));
    let repo = origin_repo_of(exec, Path::new(worktree));
    let branch = js_trim(&head.out);
    (head.code == 0 && !branch.is_empty() && branch != "HEAD")
        .then(|| repo.map(|repo| (branch.to_owned(), repo)))
        .flatten()
}

/// How one ticket's own pull request is read.
#[derive(Debug, Clone)]
enum Lookup {
    /// The newest pull request whose head is `branch` in `repo`.
    Branch { repo: GithubRepo, branch: String },
    /// Its newest link's pull request.
    Number { repo: GithubRepo, number: i64 },
    /// Nothing to read it by.
    Unreadable,
}

impl Lookup {
    /// The repository the ticket's own pull request is read in; none when it is unreadable.
    fn repo(&self) -> Option<&GithubRepo> {
        match self {
            Lookup::Branch { repo, .. } | Lookup::Number { repo, .. } => Some(repo),
            Lookup::Unreadable => None,
        }
    }
}

/// One ticket's own pull request: by its worktree's branch, else its slot's repository, else its newest link's.
fn lookup(exec: &dyn Exec, d: &Due) -> Lookup {
    if let Some((branch, repo)) = d.worktree.as_deref().and_then(|w| branch_of(exec, w)) {
        return Lookup::Branch { repo, branch };
    }
    if d.worktree.is_none()
        && let Some(repo) = slot_github_repo(d.slot_repo.as_deref())
    {
        return Lookup::Branch {
            repo,
            branch: subject_branch(&d.slug),
        };
    }
    d.primary
        .as_ref()
        .and_then(|(repo, number)| {
            slot_github_repo(Some(repo)).map(|repo| Lookup::Number {
                repo,
                number: *number,
            })
        })
        .unwrap_or(Lookup::Unreadable)
}

/// The repository a ticket's set is read in: its worktree's origin, else its slot's, else its newest link's.
fn set_repo(exec: &dyn Exec, d: &Due) -> Option<GithubRepo> {
    d.worktree
        .as_deref()
        .and_then(|w| worktree_repo(exec, w))
        .or_else(|| slot_github_repo(d.slot_repo.as_deref()))
        .or_else(|| slot_github_repo(d.primary.as_ref().map(|(repo, _)| repo.as_str())))
}

/// What `slug` holds in `repo` (lowercased): its recorded pull requests and its merge slots', and the ones whose
/// state a read must settle.
fn held_in(db: &Db, key: &str, slug: &str, repo: &str) -> Result<(Vec<Held>, Vec<i64>), Error> {
    let recorded: Vec<_> = task_links::recorded(db, key, slug)?
        .into_iter()
        .filter(|r| r.repo == repo)
        .collect();
    let merge: HashSet<i64> = crate::merge::slots::prs_of_ticket(db, key, slug)?
        .into_iter()
        .filter(|(r, _)| r == repo)
        .map(|(_, n)| n)
        .collect();
    let mut held: Vec<Held> = recorded
        .iter()
        .map(|r| Held {
            number: r.number,
            head: r.head.clone(),
            merge_slot: merge.contains(&r.number),
        })
        .collect();
    let mut to_settle: Vec<i64> = recorded
        .iter()
        .filter(|r| r.open)
        .map(|r| r.number)
        .collect();
    for n in merge {
        if recorded.iter().all(|r| r.number != n) {
            held.push(Held {
                number: n,
                head: String::new(),
                merge_slot: true,
            });
            to_settle.push(n);
        }
    }
    Ok((held, to_settle))
}

/// A ticket's set, ready to be claimed from its repository's read: `to_settle` is what the read asks for.
#[derive(Debug, Clone)]
struct SetPlan {
    repo: GithubRepo,
    branches: Vec<String>,
    to_settle: Vec<i64>,
}

/// One due ticket, with what its reads need from GitHub.
#[derive(Debug, Clone)]
struct Plan {
    due: Due,
    lookup: Lookup,
    /// None for a closed ticket, or one whose set has no repository.
    set: Option<SetPlan>,
}

/// The `git` reads of ticket `d`: how its own pull request is read, and its set's repository and branches (an open
/// ticket's only).
fn local_reads(exec: &dyn Exec, d: &Due) -> (Lookup, Option<(GithubRepo, Vec<String>)>) {
    let lookup = lookup(exec, d);
    let set = (!d.closed)
        .then(|| set_repo(exec, d))
        .flatten()
        .map(|repo| {
            let branches =
                ticket_branches(exec, &d.slug, d.branch.as_deref(), d.worktree.as_deref());
            (repo, branches)
        });
    (lookup, set)
}

/// Where one repository's read is kept: the `gh` account it is read as and its lowercased `owner/name`.
type ReadKey = (Option<String>, String);

/// What the round asks of one repository.
#[derive(Debug, Default)]
struct Asked {
    repo: String,
    prs: BTreeSet<i64>,
    newest_on: BTreeSet<String>,
    open_list: bool,
}

/// The key of `repo`'s read in workspace `key`; an error when its account cannot be said.
fn read_key(db: &Db, key: &str, repo: &GithubRepo) -> Result<ReadKey, Error> {
    let name = repo_name(repo);
    Ok((gh_account(db, key, &name)?, name.to_lowercase()))
}

/// Read every repository the plans ask of, once each.
async fn read_repositories(
    exec: &Arc<dyn Exec>,
    github: &DaemonGithub,
    asked: BTreeMap<ReadKey, Asked>,
) -> Reads {
    let mut reads = HashMap::new();
    for (read_key, a) in asked {
        let auth = match github.auth(exec, &a.repo, read_key.0.clone()).await {
            Ok(auth) => auth,
            Err(e) => {
                reads.insert(read_key, Err(e.message().to_owned()));
                continue;
            }
        };
        let reader = Arc::clone(exec);
        let read = tokio::task::spawn_blocking(move || {
            let prs: Vec<i64> = a.prs.into_iter().collect();
            let newest_on: Vec<String> = a.newest_on.into_iter().collect();
            let ask = RepoAsk {
                prs: &prs,
                newest_on: &newest_on,
                open_list: a.open_list,
                ..RepoAsk::default()
            };
            read_repo_prs(reader.as_ref(), &a.repo, &ask, &auth)
        })
        .await
        .map_err(Error::internal)
        .and_then(|r| r);
        if let Ok(r) = &read {
            tracing::info!(
                "prs: {}: {} pull requests, {} branches read; GitHub cost {}, {} left",
                read_key.1,
                r.prs.len(),
                r.newest.len(),
                r.cost.map_or_else(|| "?".to_owned(), |c| c.to_string()),
                r.remaining
                    .map_or_else(|| "?".to_owned(), |c| c.to_string())
            );
        }
        reads.insert(read_key, read.map_err(|e| e.message().to_owned()));
    }
    reads
}

/// The ticket's own pull request as its repository's read shows it: `(number, view)`, or none when its branch has
/// none. An error when the read failed or did not answer for it.
fn own_pr<'a>(
    lookup: &Lookup,
    read: Option<&'a Result<RepoRead, String>>,
) -> Result<Option<(i64, &'a PrView)>, Error> {
    let read = match read {
        Some(Ok(read)) => read,
        Some(Err(e)) => return Err(Error::internal(e.clone())),
        None => return Err(Error::internal("its repository was not read")),
    };
    match lookup {
        Lookup::Branch { repo, branch } => read
            .newest
            .get(branch)
            .map(|found| found.as_ref().map(|(n, view)| (*n, view)))
            .ok_or_else(|| {
                Error::internal(format!(
                    "GitHub did not answer for {} {branch}",
                    repo_name(repo)
                ))
            }),
        Lookup::Number { repo, number } => read
            .prs
            .get(number)
            .map(|view| Some((*number, view)))
            .ok_or_else(|| {
                Error::internal(format!(
                    "GitHub knows no pull request {}#{number}",
                    repo_name(repo)
                ))
            }),
        Lookup::Unreadable => Ok(None),
    }
}

/// Record ticket `p`'s set from its repository's `read`. Nothing is recorded when the read lacks what it needs. What the
/// ticket holds is read again here, after the round moved off what an earlier repository of the name left.
fn record_set(
    db: &Db,
    p: &Plan,
    set: &SetPlan,
    read: Option<&Result<RepoRead, String>>,
    now: f64,
) -> Result<(), Error> {
    let name = repo_name(&set.repo);
    let read = match read {
        Some(Ok(read)) => read,
        Some(Err(e)) => return Err(Error::internal(e.clone())),
        None => return Err(Error::internal(format!("{name} was not read"))),
    };
    let Some(open) = &read.open else {
        return Err(Error::internal(format!(
            "the open pull requests of {name} could not be read this round"
        )));
    };
    let (held, to_settle) = held_in(db, &p.due.workspace, &p.due.slug, &name.to_lowercase())?;
    let found = read_set(
        &p.due.slug,
        &set.branches,
        &held,
        &to_settle,
        open,
        &read.prs,
    )?;
    for c in &found.claims {
        let row = Row {
            slug: &p.due.slug,
            repo: &name,
            pr: c.number,
            state: PrState::Open,
            head: &c.head,
            how: c.how,
            slot_no: None,
            repo_id: read.repo_id,
        };
        task_links::upsert(db, &p.due.workspace, &row, now)?;
    }
    for (number, state) in &found.settled {
        let row = Row {
            slug: &p.due.slug,
            repo: &name,
            pr: *number,
            state: *state,
            head: "",
            how: How::Recorded,
            slot_no: None,
            repo_id: read.repo_id,
        };
        task_links::upsert(db, &p.due.workspace, &row, now)?;
    }
    Ok(())
}

/// Each repository's read of the round, by what it was asked as.
type Reads = HashMap<ReadKey, Result<RepoRead, String>>;

/// The round's [`read_key`]s by `(workspace, lowercased repo name)`, each worked out once, the first time asked: its
/// error as its message.
#[derive(Debug, Default)]
struct ReadKeys(HashMap<(String, String), Result<ReadKey, String>>);

impl ReadKeys {
    fn of(&mut self, s: &Swarm, workspace: &str, repo: &GithubRepo) -> Result<ReadKey, String> {
        self.0
            .entry((workspace.to_owned(), repo_name(repo).to_lowercase()))
            .or_insert_with(|| {
                read_key(&s.db(), workspace, repo).map_err(|e| e.message().to_owned())
            })
            .clone()
    }
}

/// The read of the repository asked as `k`; none when its key could not be worked out.
fn read_for(reads: &Reads, k: Result<ReadKey, String>) -> Option<&Result<RepoRead, String>> {
    k.ok().and_then(|k| reads.get(&k))
}

/// The due tickets, the longest unread first and `TICKETS_PER_ROUND` of them, each read and recorded; a failed read is
/// logged, keeps what was recorded, and waits `PR_TTL_SECONDS` like any other.
pub async fn refresh_due_prs(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    memory: &mut PrMemory,
) -> Result<(), Error> {
    let now = s.now();
    let due = due_tickets(&s.db(), memory, now)?;
    let plans = plan_reads(s, exec, due).await?;
    let mut keys = ReadKeys::default();
    let asked = asked_of(s, &plans, &mut keys);
    let reads = read_repositories(exec, &s.github, asked).await;
    let repo_ids = adopt_repo_ids(s, exec, &plans, &mut keys, &reads, now).await;
    for p in &plans {
        let d = &p.due;
        let id = (d.workspace.clone(), d.slug.clone());
        let Some(repo) = p.lookup.repo() else {
            // Only marked read, so it waits its turn again.
            mark_read(memory, id, now);
            continue;
        };
        let k = keys.of(s, &d.workspace, repo);
        let why = k.as_ref().err().cloned();
        let own = own_pr(&p.lookup, read_for(&reads, k))
            .map_err(|e| why.map_or(e, |w| Error::internal(format!("its gh account: {w}"))));
        match own {
            Ok(pr) => {
                let state = record_own(s, p, &repo_name(repo), pr, &repo_ids, now)?;
                memory.insert(id, (now, state));
                if let Some(set) = &p.set {
                    let read = read_for(&reads, keys.of(s, &d.workspace, &set.repo));
                    if let Err(e) = record_set(&s.db(), p, set, read, now) {
                        tracing::info!("prs: {} {} set: {}", d.workspace, d.slug, e.message());
                    }
                }
            }
            Err(e) => {
                tracing::info!("prs: {} {}: {}", d.workspace, d.slug, e.message());
                // Marked read too: a read that keeps failing waits its turn, and never starves the others.
                mark_read(memory, id, now);
            }
        }
    }
    Ok(())
}

/// The tickets due a read this round, never read first, then the longest unread, `TICKETS_PER_ROUND` of them: a ticket
/// read within `PR_TTL_SECONDS` is fresh, and a closed one whose pull request was last read settled is done.
fn due_tickets(db: &Db, memory: &PrMemory, now: f64) -> Result<Vec<Due>, Error> {
    let mut due: Vec<(Option<f64>, Due)> = candidates(db, now)?
        .into_iter()
        .filter_map(|d| {
            let last = memory.get(&(d.workspace.clone(), d.slug.clone())).copied();
            let ts = last.map(|(ts, _)| ts);
            let fresh = ts.is_some_and(|ts| ts > now - PR_TTL_SECONDS);
            let closed_done = d.closed
                && last.is_some_and(|(_, state)| state.is_some_and(|st| st != PrState::Open));
            (!fresh && !closed_done).then_some((ts, d))
        })
        .collect();
    // Never read first, then the longest unread; workspace and slug break a tie.
    due.sort_by(|(a, x), (b, y)| {
        a.is_some()
            .cmp(&b.is_some())
            .then(a.unwrap_or(0.0).total_cmp(&b.unwrap_or(0.0)))
            .then_with(|| x.workspace.cmp(&y.workspace))
            .then_with(|| x.slug.cmp(&y.slug))
    });
    Ok(due
        .into_iter()
        .take(TICKETS_PER_ROUND)
        .map(|(_, d)| d)
        .collect())
}

/// Each due ticket's plan: its local `git` reads, and for its set the pull requests it holds that are left to settle.
async fn plan_reads(s: &Swarm, exec: &Arc<dyn Exec>, due: Vec<Due>) -> Result<Vec<Plan>, Error> {
    let mut plans = Vec::new();
    for d in due {
        let reader = Arc::clone(exec);
        let ticket = d.clone();
        let (lookup, set) =
            tokio::task::spawn_blocking(move || local_reads(reader.as_ref(), &ticket))
                .await
                .map_err(Error::internal)?;
        let set = match set {
            Some((repo, branches)) => {
                let lower = repo_name(&repo).to_lowercase();
                let (_, to_settle) = held_in(&s.db(), &d.workspace, &d.slug, &lower)?;
                Some(SetPlan {
                    repo,
                    branches,
                    to_settle,
                })
            }
            None => None,
        };
        plans.push(Plan {
            due: d,
            lookup,
            set,
        });
    }
    Ok(plans)
}

/// What each repository is asked, once for every ticket reading it: its own pull request's lookup, and its set's open
/// list and pull requests to settle. A repository whose key cannot be worked out is not asked.
fn asked_of(s: &Swarm, plans: &[Plan], keys: &mut ReadKeys) -> BTreeMap<ReadKey, Asked> {
    let mut asked: BTreeMap<ReadKey, Asked> = BTreeMap::new();
    for p in plans {
        if let Some(repo) = p.lookup.repo()
            && let Ok(k) = keys.of(s, &p.due.workspace, repo)
        {
            let a = asked.entry(k).or_default();
            a.repo = repo_name(repo);
            match &p.lookup {
                Lookup::Branch { branch, .. } => {
                    a.newest_on.insert(branch.clone());
                }
                Lookup::Number { number, .. } => {
                    a.prs.insert(*number);
                }
                Lookup::Unreadable => {}
            }
        }
        if let Some(set) = &p.set
            && let Ok(k) = keys.of(s, &p.due.workspace, &set.repo)
        {
            let a = asked.entry(k).or_default();
            a.repo = repo_name(&set.repo);
            a.open_list = true;
            a.prs.extend(set.to_settle.iter().copied());
        }
    }
    asked
}

/// GitHub's id of each repository read, by `(workspace, lowercased name)`. Each repository read names itself by that
/// id: what an earlier repository of the name left moves off it before anything is recorded under it (a failure is
/// logged).
async fn adopt_repo_ids(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    plans: &[Plan],
    keys: &mut ReadKeys,
    reads: &Reads,
    now: f64,
) -> HashMap<(String, String), i64> {
    let mut repo_ids: HashMap<(String, String), i64> = HashMap::new();
    for p in plans {
        let own = p.lookup.repo();
        for repo in own.into_iter().chain(p.set.as_ref().map(|set| &set.repo)) {
            let name = repo_name(repo);
            let at = (p.due.workspace.clone(), name.to_lowercase());
            if repo_ids.contains_key(&at) {
                continue;
            }
            let Some(Ok(RepoRead {
                repo_id: Some(repo_id),
                ..
            })) = read_for(reads, keys.of(s, &p.due.workspace, repo))
            else {
                continue;
            };
            let c = AttachCtx {
                db: &s.db,
                exec,
                github: &s.github,
                notify: s.notify.as_ref(),
                key: &p.due.workspace,
                now,
            };
            if let Err(e) = adopt_repo_name(&c, &name, *repo_id).await {
                tracing::info!("prs: {} {name}: {}", p.due.workspace, e.message());
            }
            repo_ids.insert(at, *repo_id);
        }
    }
    repo_ids
}

/// Records ticket `p`'s own pull request `pr`, read in `repo`, on its links with the checks on its head; returns the
/// state to remember it read with.
fn record_own(
    s: &Swarm,
    p: &Plan,
    repo: &str,
    pr: Option<(i64, &PrView)>,
    repo_ids: &HashMap<(String, String), i64>,
    now: f64,
) -> Result<Option<PrState>, Error> {
    let d = &p.due;
    // Read by number, its pull request was its newest link before the round: a link the round moved off the name is
    // another repository's, and the number read under the name now is no longer its.
    let pr = match pr {
        Some((number, _))
            if matches!(p.lookup, Lookup::Number { .. })
                && task_links::owner(&s.db(), &d.workspace, repo, number)?.as_deref()
                    != Some(d.slug.as_str()) =>
        {
            None
        }
        pr => pr,
    };
    if let Some((number, view)) = pr {
        let db = s.db();
        let repo_id = repo_ids
            .get(&(d.workspace.clone(), repo.to_lowercase()))
            .copied();
        task_links::upsert(
            &db,
            &d.workspace,
            &Row {
                slug: &d.slug,
                repo,
                pr: number,
                state: view.state,
                head: &view.branch,
                how: How::Branch,
                slot_no: None,
                repo_id,
            },
            now,
        )?;
        // A failed adopt leaves an earlier repository's link under the name: the checks of the number read now are
        // never its.
        if let Some(link) = task_links::link_of_pr(&db, &d.workspace, repo, number, repo_id)? {
            task_link_checks::record(
                &db,
                &d.workspace,
                link,
                &view.head,
                &check_reads(&view.rollup),
                now,
            )?;
        }
    }
    Ok(pr.map(|(_, view)| view.state))
}

/// Marks ticket `id` read now, keeping the state it was last read with: it waits its turn again.
fn mark_read(memory: &mut PrMemory, id: (String, String), now: f64) {
    let state = memory.get(&id).and_then(|(_, st)| *st);
    memory.insert(id, (now, state));
}

/// The boot loop's `prs` pass, holding its read memory for the daemon's life.
#[derive(Debug)]
pub struct PrsPass {
    exec: Arc<dyn Exec>,
    memory: PrMemory,
}

impl PrsPass {
    pub fn new(exec: Arc<dyn Exec>) -> PrsPass {
        PrsPass {
            exec,
            memory: PrMemory::new(),
        }
    }
}

impl Pass for PrsPass {
    fn run<'a>(&'a mut self, s: &'a Swarm) -> BoxFuture<'a, ()> {
        Box::pin(async move { refresh_due_prs(s, &self.exec, &mut self.memory).await })
    }
}
