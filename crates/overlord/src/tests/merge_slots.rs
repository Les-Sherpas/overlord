//! CLI tests for `overlord merge order|attach|update|review|cancel|status|plan|call|extend|revoke|train …`: the merge slots through the CLI client and its verb server in this process, with a fake `gh`.

use crate::locks::lock;
use crate::tests::{rest_fake::PrSource as _, verb_support};

use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::merge::slots::{
    NewSelfReview, ReviewTool, Slot, record_self_review, self_review_on, slot_of_no,
};
use crate::rpc::fake::{FakeHost, FakeRpc};
use crate::store::sessions::{NewSession, add_worker};
use crate::store::tickets::{NewTicket, add};
use crate::store::workspaces::{WorkspaceFields, init_workspace};
use crate::tests::slot_support::{ReadySlot, ready_slot};
use overlord_core::exec::{Call, Exec, Ran as Program};
use overlord_db::Db;
use overlord_testkit::World;
use serde_json::{Value, json};

mod admin;
mod auto_attach;
mod calls;
mod ci;
mod mass_deletion;
mod no_pr_blockers;
mod plan;
mod push;
mod reassign;
mod train_formation;
mod train_refusals;
mod trains;

const KEY: &str = "/test/merge";
const MAIN: &str = "Lead";
const ANN: &str = "Ann";
/// Another session of the workspace: it holds no slot of Ann's.
const REV: &str = "Rev";
const ORCH: &str = "Orch";
const REPO: &str = "Alice-Dev/minutier";
/// The slug as the db stores it: every table that keys a repository keeps `repo` lowercased (migration step 95), and
/// every notice quoting a stored slot, train or link names it that way. `REPO` stays the spelling a caller passes.
const STORED: &str = "alice-dev/minutier";
const SHA: &str = "1111111111111111111111111111111111111111";
const HEAD2: &str = "2222222222222222222222222222222222222222";
const HEAD3: &str = "3333333333333333333333333333333333333333";
const HEAD20: &str = "2020202020202020202020202020202020202020";
const T0: f64 = 1_800_000_000.0;
/// The tip of every pull request's base, as `gh pr view` names it.
const BASE_TIP: &str = "ba5eba5eba5eba5eba5eba5eba5eba5eba5eba5e";

const PR10: [&str; 4] = ["--slug", "fix-one", "--repo", REPO];

/// A full 40-hex head that is `n`'s and nobody else's.
fn head(n: u32) -> String {
    format!("{n:040x}")
}

struct Suite {
    /// The session host's fake: every notice a verb tells lands in its calls as `prompt <session> <text>`.
    rpc: Arc<Mutex<FakeRpc>>,
    gh: Arc<FakeGh>,
    _host: verb_support::Hosted,
    _programs: verb_support::Programs,
    world: World,
}

type PrReadHook = (String, i64, Box<dyn FnOnce() + Send>);

/// `gh` on overlordd's host: `auth token`, `pr view` from the pull requests a test wrote with [`FakeGh::set`], and
/// `api …/git/trees/<sha>` from the trees it wrote with [`FakeGh::set_tree`] (any other: [`ordinary_tree`]).
#[derive(Default)]
struct FakeGh {
    views: Mutex<BTreeMap<String, Value>>,
    after_pr_read: Mutex<Option<PrReadHook>>,
    /// `gh api repos/<repo>` replies, by lowercased `owner/repo`.
    repos: Mutex<BTreeMap<String, Value>>,
    /// `gh api repos/<repo>/git/trees/<sha>?recursive=1` replies, by sha.
    trees: Mutex<BTreeMap<String, Value>>,
    /// `gh api … repos/<repo>/compare/<from>...<to> …` replies, by every argument after `gh api` joined with spaces,
    /// lowercased.
    compares: Mutex<BTreeMap<String, String>>,
    /// The checks `gh api repos/<repo>/rules/branches/<base>` names as required, by lowercased `owner/repo`.
    required: Mutex<BTreeMap<String, Vec<String>>>,
    /// `gh api repos/<repo>/contents/<path>?ref=<ref>` replies, by that path lowercased: the file's text, or the error
    /// `gh` says (none: not found, HTTP 404).
    contents: Mutex<BTreeMap<String, Result<String, String>>>,
    /// The repositories, lowercased `owner/repo`, that run no CI: `gh api graphql`'s CI read (`gh::base_ci_evidence`)
    /// shows no CI configuration and no check on their base. Any other holds `.github/workflows`.
    no_ci: Mutex<std::collections::BTreeSet<String>>,
}

impl std::fmt::Debug for FakeGh {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FakeGh").finish_non_exhaustive()
    }
}

/// The recursive tree GitHub lists for a commit a test did not set: a small repository.
fn ordinary_tree() -> Value {
    tree_of(&["Cargo.toml", "README.md", "crates/app/src/lib.rs"])
}

/// The reply of `git/trees/<sha>?recursive=1` for a commit holding `files`, with the directories they sit in.
fn tree_of(files: &[&str]) -> Value {
    let mut dirs = std::collections::BTreeSet::new();
    for f in files {
        let mut at = 0;
        while let Some(slash) = f[at..].find('/') {
            dirs.insert(f[..at + slash].to_owned());
            at += slash + 1;
        }
    }
    let entries: Vec<Value> = dirs
        .iter()
        .map(|d| json!({ "path": d, "type": "tree" }))
        .chain(files.iter().map(|f| json!({ "path": f, "type": "blob" })))
        .collect();
    json!({ "sha": "t", "tree": entries, "truncated": false })
}

impl FakeGh {
    /// Interleave a local change after GitHub has taken a snapshot, before the verb can use it.
    fn after_pr_read(&self, repo: &str, pr: i64, hook: impl FnOnce() + Send + 'static) {
        assert!(
            lock(&self.after_pr_read)
                .replace((repo.to_lowercase(), pr, Box::new(hook)))
                .is_none()
        );
    }

    /// The pull request `number` of `repo` as `gh pr view` shows it from now on.
    fn set(&self, repo: &str, number: i64, view: Value) {
        lock(&self.views).insert(format!("{}#{number}", repo.to_lowercase()), view);
    }

    /// What `gh api repos/<repo>/contents/<path>?ref=<git_ref>` answers from now on: the text, or `gh`'s error.
    fn set_file(&self, repo: &str, path: &str, git_ref: &str, answer: Result<&str, &str>) {
        lock(&self.contents).insert(
            format!("repos/{repo}/contents/{path}?ref={git_ref}").to_lowercase(),
            answer.map(str::to_owned).map_err(str::to_owned),
        );
    }

    /// The tree GitHub lists for commit `sha` from now on.
    fn set_tree(&self, sha: &str, tree: Value) {
        lock(&self.trees).insert(sha.to_owned(), tree);
    }
}

impl FakeGh {
    /// The repository settings `gh api repos/<repo>` shows from now on; without an `id`, one of its name's own.
    fn set_repo(&self, repo: &str, mut view: Value) {
        let named = repo
            .to_lowercase()
            .bytes()
            .fold(0_i64, |h, b| h.wrapping_mul(31).wrapping_add(i64::from(b)))
            .rem_euclid(1 << 40);
        if let Some(fields) = view.as_object_mut() {
            fields.entry("id").or_insert(json!(named));
        }
        lock(&self.repos).insert(repo.to_lowercase(), view);
    }
}

/// The REST reads (`merge::gh_rest`) answered from the pull requests and repositories a test wrote.
impl crate::tests::rest_fake::PrSource for FakeGh {
    fn view(&self, repo: &str, number: i64) -> Option<Value> {
        let repo = repo.to_lowercase();
        let view = lock(&self.views).get(&format!("{repo}#{number}")).cloned();
        let hook = {
            let mut hook = lock(&self.after_pr_read);
            if hook
                .as_ref()
                .is_some_and(|(r, pr, _)| *r == repo && *pr == number)
            {
                hook.take()
            } else {
                None
            }
        };
        if let Some((_, _, hook)) = hook {
            hook();
        }
        view
    }
    fn on_branch(&self, repo: &str, branch: &str) -> Vec<Value> {
        let prefix = format!("{}#", repo.to_lowercase());
        let mut found: Vec<(i64, Value)> = lock(&self.views)
            .iter()
            .filter_map(|(k, v)| {
                let n = k.strip_prefix(&prefix)?.parse::<i64>().ok()?;
                (v["headRefName"].as_str() == Some(branch)).then(|| {
                    let mut v = v.clone();
                    v["number"] = json!(n);
                    (n, v)
                })
            })
            .collect();
        found.sort_by_key(|(n, _)| -n);
        found.into_iter().map(|(_, v)| v).collect()
    }
    fn open(&self, repo: &str) -> Option<Vec<Value>> {
        let prefix = format!("{}#", repo.to_lowercase());
        Some(
            lock(&self.views)
                .iter()
                .filter_map(|(k, v)| {
                    let n = k.strip_prefix(&prefix)?.parse::<i64>().ok()?;
                    (v["state"].as_str() == Some("OPEN")).then(|| {
                        let mut v = v.clone();
                        v["number"] = json!(n);
                        v
                    })
                })
                .collect(),
        )
    }
    fn every_view(&self) -> Vec<Value> {
        lock(&self.views).values().cloned().collect()
    }
    fn repo(&self, repo: &str) -> Option<Value> {
        lock(&self.repos).get(&repo.to_lowercase()).cloned()
    }
}

impl Exec for FakeGh {
    fn run(&self, call: &Call) -> Program {
        if let Some(path) = crate::tests::rest_fake::rest_get_path(&call.argv)
            && let Some(ran) = crate::tests::rest_fake::rest_answer(path, self)
        {
            return ran;
        }
        let argv: Vec<&str> = call.argv.iter().map(String::as_str).collect();
        match argv.as_slice() {
            ["gh", "auth", "token", "-u", account] => Program::ok(format!("token-of-{account}\n")),
            ["gh", "api", path] if path.contains("/git/trees/") => {
                let sha = path
                    .rsplit_once("/git/trees/")
                    .and_then(|(_, rest)| rest.split('?').next())
                    .unwrap_or_default();
                let tree = lock(&self.trees)
                    .get(sha)
                    .cloned()
                    .unwrap_or_else(ordinary_tree);
                Program::ok(tree.to_string())
            }
            ["gh", "api", path, "-H", _] if path.contains("/contents/") => {
                match lock(&self.contents).get(&path.to_lowercase()) {
                    Some(Ok(text)) => Program::ok(text.clone()),
                    Some(Err(said)) => Program::code(1).with_err(said.clone()),
                    None => Program::code(1).with_err("gh: Not Found (HTTP 404)"),
                }
            }
            ["gh", "pr", "view", number, "--repo", repo, ..] => {
                match number.parse().ok().and_then(|pr| self.view(repo, pr)) {
                    Some(view) => Program::ok(view.to_string()),
                    None => Program::code(1).with_err(format!(
                        "GraphQL: Could not resolve to a PullRequest with the number of {number}."
                    )),
                }
            }
            ["gh", "api", "graphql", rest @ ..]
                if rest.iter().any(|a| a.contains("history(first:")) =>
            {
                let field = |name: &str| {
                    rest.iter()
                        .find_map(|a| a.strip_prefix(&format!("{name}=")))
                        .unwrap_or_default()
                };
                let repo = format!("{}/{}", field("owner"), field("name")).to_lowercase();
                let workflows = if lock(&self.no_ci).contains(&repo) {
                    Value::Null
                } else {
                    json!({ "oid": "w1" })
                };
                Program::ok(
                    json!({ "data": { "repository": {
                        "actions": workflows,
                        "woodpecker": null,
                        "woodpeckerYml": null,
                        "woodpeckerYaml": null,
                        "ref": { "target": { "history": { "nodes": [
                            { "oid": "b1", "statusCheckRollup": null }
                        ] } } }
                    } } })
                    .to_string(),
                )
            }
            ["gh", "api", path, "--jq", _] if path.contains("/rules/branches/") => {
                let repo = path
                    .trim_start_matches("repos/")
                    .split("/rules/")
                    .next()
                    .unwrap_or_default()
                    .to_lowercase();
                let names = lock(&self.required).get(&repo).cloned().unwrap_or_default();
                Program::ok(names.join("\n"))
            }
            ["gh", "api", path, "--jq", _] if path.contains("/branches/") => {
                Program::ok(String::new())
            }
            ["gh", "api", path] if path.starts_with("repos/") => {
                let repo = path.trim_start_matches("repos/").to_lowercase();
                match lock(&self.repos).get(&repo) {
                    Some(view) => Program::ok(view.to_string()),
                    None => Program::code(1).with_err("gh: Not Found (HTTP 404)"),
                }
            }
            ["gh", "api", rest @ ..] if rest.iter().any(|a| a.contains("/compare/")) => {
                match lock(&self.compares)
                    // GitHub resolves owner/repo whatever their case.
                    .get(&rest.join(" ").to_lowercase())
                {
                    Some(out) => Program::ok(out.clone()),
                    None => Program::code(1).with_err("gh: Not Found (HTTP 404)"),
                }
            }
            ["gh", "api", path] if path.starts_with("repositories/") => {
                let id = path.trim_start_matches("repositories/").parse::<i64>().ok();
                let repos = lock(&self.repos);
                match repos
                    .values()
                    .find(|v| id.is_some() && v["id"].as_i64() == id)
                {
                    Some(view) => Program::ok(view.to_string()),
                    None => Program {
                        code: 1,
                        out: r#"{"message":"Not Found","status":"404"}"#.to_owned(),
                        ..Program::default()
                    }
                    .with_err("gh: Not Found (HTTP 404)"),
                }
            }
            _ => Program::code(1).with_err(format!("fake gh: {}", argv.join(" "))),
        }
    }

    fn run_async<'a>(
        &'a self,
        call: &'a Call,
    ) -> Pin<Box<dyn Future<Output = Program> + Send + 'a>> {
        Box::pin(std::future::ready(self.run(call)))
    }
}

struct Ran {
    code: i32,
    out: String,
    err: String,
}

impl Ran {
    fn json(&self) -> Value {
        serde_json::from_str(&self.out)
            .unwrap_or_else(|e| panic!("{e}: {} / {}", self.out, self.err))
    }

    fn error(&self) -> String {
        self.json()["error"].as_str().unwrap().to_owned()
    }

    /// The slot number the verb answered about.
    fn slot(&self) -> i64 {
        self.json()["slot"].as_i64().unwrap()
    }
}

impl Suite {
    fn new() -> Suite {
        let world = World::new();
        let mut rpc = FakeRpc::new();
        for session in [MAIN, ANN, REV, ORCH] {
            rpc.child(session).pid = std::process::id();
        }
        let rpc = Arc::new(Mutex::new(rpc));
        let gh = Arc::new(FakeGh::default());
        std::fs::create_dir_all(world.state_dir()).unwrap();
        let host = verb_support::host(&world.state_dir(), Arc::new(FakeHost::of(Arc::clone(&rpc))));
        let programs = verb_support::programs(&world.state_dir(), {
            let held: Arc<FakeGh> = Arc::clone(&gh);
            let exec: Arc<dyn Exec> = held;
            exec
        });
        let s = Suite {
            rpc,
            gh,
            _host: host,
            _programs: programs,
            world,
        };
        let db = s.db();
        init_workspace(
            &db,
            KEY,
            MAIN,
            T0,
            &WorkspaceFields {
                name: Some("merge garden"),
                ..WorkspaceFields::default()
            },
        )
        .unwrap();
        add_worker(
            &db,
            KEY,
            NewSession {
                name: ANN,
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
        add_worker(
            &db,
            KEY,
            NewSession {
                name: REV,
                ..NewSession::default()
            },
            T0,
        )
        .unwrap();
        db.conn()
            .execute(
                "INSERT INTO sessions (profile, workspace, name, created_ts) VALUES ('orchestrator', ?1, ?2, ?3)",
                rusqlite::params![KEY, ORCH, T0],
            )
            .unwrap();
        add(
            &db,
            KEY,
            &NewTicket {
                slug: "fix-one",
                title: "Fix one",
                body: "",
                session: Some(ANN),
                repo: None,
                worktree: None,
                branch: None,
                opened_by: None,
                project: None,
                follows: None,
            },
            T0,
        )
        .unwrap();
        add(
            &db,
            KEY,
            &NewTicket {
                slug: "fix-two",
                title: "Fix two",
                body: "",
                session: Some(ANN),
                repo: None,
                worktree: None,
                branch: None,
                opened_by: None,
                project: None,
                follows: None,
            },
            T0 + 1.0,
        )
        .unwrap();
        // The repositories GitHub knows, and what the settings say of their owners.
        let repos = [REPO, "Les-Sherpas/overlord", "acme/dotfiles"];
        for repo in repos {
            s.gh.set_repo(
                repo,
                json!({
                    "allow_merge_commit": true,
                    "allow_rebase_merge": true,
                    "allow_squash_merge": true,
                    "default_branch": "main",
                    "full_name": repo,
                }),
            );
        }
        let owners: Vec<&str> = repos.iter().filter_map(|r| r.split('/').next()).collect();
        let accounts: Vec<String> = owners.iter().map(|o| format!("{o}=octocat")).collect();
        for (id, value) in [
            ("github.accounts", accounts.join(",")),
            ("merge.conventional-owners", owners.join(",")),
            ("merge.deploys", "acme/dotfiles".to_owned()),
            ("merge.auto-merge", "yes".to_owned()),
        ] {
            crate::store::stored::store_value(&db, KEY, id, &value, T0).unwrap();
        }
        s
    }

    fn db(&self) -> Db {
        std::fs::create_dir_all(self.world.state_dir()).unwrap();
        Db::open(
            &overlord_db::path_in(&self.world.state_dir()),
            &self.world.env,
        )
        .unwrap()
    }

    fn run_as(&self, session: Option<&str>, args: &[&str]) -> Ran {
        self.run_with(session, args, false)
    }

    /// [`run_as`](Self::run_as), the user approving in the panel what the run waits for and the same call made again.
    fn run_approved(&self, session: Option<&str>, args: &[&str]) -> Ran {
        self.run_with(session, args, true)
    }

    fn run_with(&self, session: Option<&str>, args: &[&str], approved: bool) -> Ran {
        let mut cli = verb_support::Cli::new(&self.world);
        cli.args(args);
        if approved {
            cli.approved();
        }
        match session {
            Some(session) => cli.env("OVERLORD_SESSION", session),
            None => cli.env_remove("OVERLORD_SESSION"),
        };
        let out = cli.run();
        Ran {
            code: out.code,
            out: out.stdout,
            err: out.stderr,
        }
    }

    /// `POST /api/verb` as `session`, naming the working directory and `origin` the client read from its checkout
    /// (the client's own reading of them is `client::request`'s): the verb's exit code and output.
    fn post_verb(&self, session: &str, argv: &[&str], cwd: &str, origin: Option<&str>) -> Ran {
        let server = verb_support::VerbServer::start(&self.world.env);
        let env = self
            .world
            .env
            .clone()
            .with("OVERLORD_URL", &server.url)
            .with("OVERLORD_TOKEN", server.token(Some(session), Some(KEY)));
        let mut body = json!({ "argv": argv, "cwd": cwd });
        if let Some(origin) = origin {
            body["origin"] = json!(origin);
        }
        let (status, ran) = crate::client::api_request(
            &env,
            "POST",
            "/api/verb",
            Some(&body),
            Duration::from_secs(60),
        )
        .unwrap();
        assert_eq!(status, 200, "{ran}");
        Ran {
            code: i32::try_from(ran["code"].as_i64().unwrap()).unwrap(),
            out: ran["stdout"].as_str().unwrap().to_owned(),
            err: ran["stderr"].as_str().unwrap().to_owned(),
        }
    }

    /// What `gh pr view <pr> --repo <repo>` answers from now on.
    fn pr(&self, repo: &str, pr: i64, state: &str, base: &str, head: &str) {
        self.pr_body(repo, pr, state, base, head, "");
    }

    /// `pr` with a body: what a merge train's pull request says it carries. Its title is a Conventional Commit header,
    /// `fix: pull request <pr>`, unless [`Suite::retitle`] changes it; one check, `pr / rust`, passed on its head.
    fn pr_body(&self, repo: &str, pr: i64, state: &str, base: &str, head: &str, body: &str) {
        self.gh.set(
            repo,
            pr,
            json!({
                "state": state,
                "title": format!("fix: pull request {pr}"),
                "headRefOid": head,
                "headRefName": format!("pr-{pr}"),
                "baseRefName": base,
                "baseRefOid": BASE_TIP,
                "additions": 12,
                "deletions": 3,
                "changedFiles": 2,
                "mergeable": "MERGEABLE",
                "mergeStateStatus": "CLEAN",
                "body": body,
                "statusCheckRollup": [
                    { "name": "pr / rust", "status": "COMPLETED", "conclusion": "SUCCESS" },
                ],
            }),
        );
    }

    /// What `gh pr view <pr> --repo <repo>` answers from now on, with `title` for its title.
    fn retitle(&self, repo: &str, pr: i64, title: &str) {
        let mut views = lock(&self.gh.views);
        let view = views
            .get_mut(&format!("{}#{pr}", repo.to_lowercase()))
            .expect("retitle a pull request `pr` set first");
        view["title"] = json!(title);
    }

    /// `overlord merge <verb> --project KEY <args>` as `session`.
    fn merge(&self, session: Option<&str>, verb: &str, args: &[&str]) -> Ran {
        let full: Vec<&str> = ["merge", verb, "--project", KEY]
            .into_iter()
            .chain(args.iter().copied())
            .collect();
        self.run_as(session, &full)
    }

    /// [`merge`](Self::merge), approved in the panel when it waits for the user.
    fn merge_approved(&self, session: Option<&str>, verb: &str, args: &[&str]) -> Ran {
        let full: Vec<&str> = ["merge", verb, "--project", KEY]
            .into_iter()
            .chain(args.iter().copied())
            .collect();
        self.run_approved(session, &full)
    }

    /// `overlord merge order --slug <slug> --repo REPO <extra>` as Ann.
    fn order(&self, slug: &str, extra: &[&str]) -> Ran {
        let args: Vec<&str> = ["--slug", slug, "--repo", REPO]
            .into_iter()
            .chain(extra.iter().copied())
            .collect();
        self.merge(Some(ANN), "order", &args)
    }

    /// `merge attach --slot <slot> --pr <pr>` as Ann.
    fn attach(&self, slot: i64, pr: i64) -> Ran {
        self.merge(
            Some(ANN),
            "attach",
            &["--slot", &slot.to_string(), "--pr", &pr.to_string()],
        )
    }

    /// A clean self-review (`omp-review`, no finding left open) of `sha` recorded on slot `slot`, as its holder does with
    /// `merge review`, unless the head already holds one.
    fn self_reviewed(&self, slot: i64, sha: &str) {
        let held = self.slot(slot);
        let on = Slot {
            head_sha: sha.to_owned(),
            ..held
        };
        let db = self.db();
        if self_review_on(&db, KEY, &on).unwrap().is_some() {
            return;
        }
        record_self_review(
            &db,
            KEY,
            &on,
            &NewSelfReview {
                sha,
                tool: ReviewTool::OmpReview,
                findings: 0,
                summary: "clean",
                session: ANN,
            },
            0.0,
        )
        .unwrap();
    }

    /// `merge update --slot <slot> <extra>` as Ann. A `--ready` is what a session sends once it self-reviewed the head
    /// it marks ready (the `--head` named, else the slot's): that review is recorded first.
    fn update(&self, slot: i64, extra: &[&str]) -> Ran {
        let row = slot_of_no(&self.db(), KEY, slot).unwrap();
        if let Some(held) = row.filter(|h| h.pr.is_some() && extra.contains(&"--ready")) {
            let named = extra
                .iter()
                .position(|a| *a == "--head")
                .and_then(|i| extra.get(i + 1))
                .map(|h| (*h).to_owned());
            let head = named.unwrap_or(held.head_sha);
            self.self_reviewed(slot, &head);
        }
        let slot = slot.to_string();
        let args: Vec<&str> = ["--slot", &slot]
            .into_iter()
            .chain(extra.iter().copied())
            .collect();
        self.merge(Some(ANN), "update", &args)
    }

    /// `merge call --slot <slot>` as the orchestrator.
    fn call(&self, slot: i64) -> Ran {
        self.merge(Some(ORCH), "call", &["--slot", &slot.to_string()])
    }

    /// `overlord merge train <verb> --project KEY <args>` as `session`.
    fn train(&self, session: Option<&str>, verb: &str, args: &[&str]) -> Ran {
        let full: Vec<&str> = ["merge", "train", verb, "--project", KEY]
            .into_iter()
            .chain(args.iter().copied())
            .collect();
        self.run_as(session, &full)
    }

    /// `merge cancel --slot <slot>` as Ann.
    fn cancel(&self, slot: i64) -> Ran {
        self.merge(Some(ANN), "cancel", &["--slot", &slot.to_string()])
    }

    /// A slot of `slug` ordered, `pr` (open on `head`, its body marking it `slug`'s) attached and marked ready, through
    /// the verbs as Ann: its number, its head self-reviewed.
    fn ready(&self, slug: &str, pr: i64, head: &str, extra: &[&str]) -> i64 {
        self.pr_body(REPO, pr, "OPEN", "main", head, &format!("Ticket: {slug}\n"));
        let ordered = self.order(slug, extra);
        assert_eq!(ordered.code, 0, "{}{}", ordered.out, ordered.err);
        let slot = ordered.slot();
        let attached = self.attach(slot, pr);
        assert_eq!(attached.code, 0, "{}{}", attached.out, attached.err);
        let ready = self.update(slot, &["--ready"]);
        assert_eq!(ready.code, 0, "{}{}", ready.out, ready.err);
        slot
    }

    /// A slot of Ann's `fix-one` ordered, holding `REPO#10` on `SHA` and ready, built in the db without the verbs.
    fn slot_in_db(&self) {
        ready_slot(
            &self.db(),
            KEY,
            &ReadySlot {
                repo: REPO,
                base: "main",
                pr: 10,
                slug: "fix-one",
                session: ANN,
                head: SHA,
            },
            T0,
        );
    }

    /// The slot `n`, whatever its state.
    fn slot(&self, n: i64) -> Slot {
        slot_of_no(&self.db(), KEY, n).unwrap().unwrap()
    }

    /// Every live slot as `merge status --json` shows it, by slot number.
    fn board(&self) -> Vec<Value> {
        let status = self.run_as(None, &["merge", "status", "--project", KEY, "--json"]);
        assert_eq!(status.code, 0, "{}", status.err);
        let mut all = status.json().as_array().unwrap().clone();
        all.sort_by_key(|s| s["slot"].as_i64().unwrap());
        all
    }

    /// `(slot, state)` of every live slot, by slot number.
    fn states(&self) -> Vec<(i64, String)> {
        self.board()
            .iter()
            .map(|s| {
                (
                    s["slot"].as_i64().unwrap(),
                    s["state"].as_str().unwrap().to_owned(),
                )
            })
            .collect()
    }

    /// The notices told so far whose call starts with `prefix`.
    fn told(&self, prefix: &str) -> Vec<String> {
        self.rpc
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|c| c.starts_with(prefix))
            .cloned()
            .collect()
    }

    fn told_to(&self, session: &str) -> Vec<String> {
        self.told(&format!("prompt {session} "))
    }
}

#[test]
fn an_order_is_its_tickets_session_s_or_the_main_session_s_and_prints_the_next_number() {
    let s = Suite::new();

    let user = s.merge(None, "order", &PR10);
    assert_eq!(user.code, 1, "{}", user.err);
    assert!(
        user.error().starts_with("no session identity here"),
        "{}",
        user.out
    );
    let other = s.merge(Some(REV), "order", &PR10);
    assert_eq!(other.code, 1, "{}", other.err);
    assert!(other.error().contains("belongs to Ann"), "{}", other.out);
    assert_eq!(s.board(), Vec::<Value>::new());

    let first = s.merge(
        Some(ANN),
        "order",
        &[
            &PR10[..],
            &[
                "--areas",
                "crates/overlord/src/merge",
                "--size",
                "small",
                "--eta-minutes",
                "20",
            ],
        ]
        .concat(),
    );
    assert_eq!(first.code, 0, "{}", first.err);
    let slot = first.json();
    assert_eq!(
        (
            &slot["slot"],
            &slot["label"],
            &slot["repo"],
            &slot["base"],
            &slot["slug"],
            &slot["session"],
            &slot["state"],
            &slot["pr"],
            &slot["areas"],
            &slot["size"],
            &slot["eta_minutes"],
        ),
        (
            &json!(1),
            &json!("#1"),
            &json!(STORED),
            &json!("main"),
            &json!("fix-one"),
            &json!(ANN),
            &json!("ordered"),
            &Value::Null,
            &json!(["crates/overlord/src/merge"]),
            &json!("small"),
            &json!(20)
        )
    );
    // The main session orders on the ticket's session's behalf: the slot is that session's, and the next number.
    let second = s.merge(
        Some(MAIN),
        "order",
        &["--slug", "fix-two", "--repo", REPO, "--depends", "1"],
    );
    assert_eq!(second.code, 0, "{}", second.err);
    assert_eq!(
        (
            &second.json()["slot"],
            &second.json()["session"],
            &second.json()["size"],
            &second.json()["depends"]
        ),
        (&json!(2), &json!(ANN), &json!("medium"), &json!([1]))
    );
    // The orchestrator reads the order the moment it is placed.
    let told = s.told(&format!(
        "prompt {ORCH} [merge] #1 {STORED} (ordered)\nfrom {ANN}\n\n"
    ));
    assert_eq!(told.len(), 1, "{:?}", s.told_to(ORCH));
    assert!(
        told[0].contains(&format!(
            "{ANN} ordered slot #1 for {REPO} main (small, ~20m, areas crates/overlord/src/merge)"
        )),
        "{}",
        told[0]
    );
    let missing = s.merge(
        Some(ANN),
        "order",
        &["--slug", "fix-one", "--repo", REPO, "--depends", "9"],
    );
    assert_eq!(missing.code, 1, "{}", missing.out);
    assert_eq!(
        missing.error(),
        "--depends names slot #9, which this workspace has no slot for"
    );
}

#[test]
fn an_order_names_its_ticket_by_slug_or_id_and_the_base_its_pull_request_will_merge_into() {
    let s = Suite::new();
    let nameless = s.merge(Some(ANN), "order", &["--repo", REPO]);
    assert_eq!(nameless.code, 1, "{}", nameless.err);
    assert!(
        nameless.error().ends_with(": --id <b64> (or --slug)"),
        "{}",
        nameless.out
    );
    let id: String = s
        .db()
        .conn()
        .query_row("SELECT id FROM subjects WHERE slug='fix-one'", [], |r| {
            r.get(0)
        })
        .unwrap();
    let by_id = s.merge(
        Some(ANN),
        "order",
        &["--id", &id, "--repo", REPO, "--base", "dev"],
    );
    assert_eq!(by_id.code, 0, "{}", by_id.err);
    assert_eq!(
        (&by_id.json()["slug"], &by_id.json()["base"]),
        (&json!("fix-one"), &json!("dev"))
    );
    // A repository GitHub does not show cannot be ordered for.
    crate::store::stored::store_value(&s.db(), KEY, "github.accounts", "someone=octocat", T0)
        .unwrap();
    let unknown = s.merge(
        Some(ANN),
        "order",
        &["--slug", "fix-one", "--repo", "someone/else"],
    );
    assert_eq!(unknown.code, 1, "{}", unknown.out);
    assert!(
        unknown
            .error()
            .starts_with("someone/else: its repo settings could not be read"),
        "{}",
        unknown.out
    );
}

#[test]
fn an_order_reads_the_repo_default_branch_from_github_each_time() {
    let s = Suite::new();
    crate::store::stored::store_value(&s.db(), KEY, "github.accounts", "widgets=hubot", T0)
        .unwrap();
    s.gh.set_repo(
        "widgets/api",
        json!({
            "allow_merge_commit": true,
            "allow_rebase_merge": false,
            "allow_squash_merge": false,
            "default_branch": "dev",
            "full_name": "Widgets/api",
        }),
    );
    let ordered = s.merge(
        Some(ANN),
        "order",
        &["--slug", "fix-one", "--repo", "widgets/api"],
    );
    assert_eq!(ordered.code, 0, "{}{}", ordered.out, ordered.err);
    assert_eq!(
        (
            &ordered.json()["repo"],
            &ordered.json()["base"],
            &ordered.json()["default_base"],
            &ordered.json()["off_default"]
        ),
        (
            &json!("widgets/api"),
            &json!("dev"),
            &json!("dev"),
            &json!(false)
        )
    );
    // Nothing is kept: the default branch moving on GitHub is read at the next order.
    s.gh.set_repo(
        "widgets/api",
        json!({
            "allow_squash_merge": true,
            "default_branch": "trunk",
            "full_name": "Widgets/api",
        }),
    );
    let again = s.merge(
        Some(ANN),
        "order",
        &["--slug", "fix-two", "--repo", "widgets/api"],
    );
    assert_eq!(again.json()["base"], json!("trunk"));
}

#[test]
fn a_new_review_reports_the_demoted_slot_and_guides_manual_re_ready_over_same_head_ci() {
    let s = Suite::new();
    s.pr(REPO, 10, "OPEN", "main", SHA);
    let slot = s.order("fix-one", &[]).slot();
    assert_eq!(s.attach(slot, 10).json()["state"], "preparing");
    lock(&s.gh.views).get_mut(&format!("{STORED}#10")).unwrap()["statusCheckRollup"] = json!([
        {"name": "pr / rust", "status": "COMPLETED", "conclusion": "FAILURE"},
    ]);
    assert_eq!(
        s.update(slot, &["--ready", "--ci-override", "known CI outage"])
            .json()["state"],
        "ready"
    );

    let slot = slot.to_string();
    let review = |findings| {
        s.merge(
            Some(ANN),
            "review",
            &[
                "--slot",
                &slot,
                "--head",
                SHA,
                "--tool",
                "omp-review",
                "--findings",
                findings,
                "--summary",
                "reviewed the attached head",
            ],
        )
        .json()
    };
    let with_findings = review("1");
    assert_eq!(with_findings["state"], "preparing");
    assert_eq!(with_findings["self_review"]["findings"], 1);
    assert!(with_findings["next_action"].is_null());

    let clean = review("0");
    assert_eq!(clean["state"], "preparing");
    assert_eq!(clean["self_review"]["findings"], 0);
    let guidance = clean["next_action"].as_str().unwrap();
    assert!(
        guidance.contains("manually") && guidance.contains("ci_override"),
        "{guidance}"
    );
}

#[test]
fn an_attach_reads_the_pull_request_and_a_new_head_refreshes_it() {
    let s = Suite::new();
    s.pr(REPO, 10, "OPEN", "main", SHA);
    let slot = s.order("fix-one", &[]).slot();
    let attach = |who: Option<&str>, extra: &[&str]| {
        s.merge(
            who,
            "attach",
            &[&["--slot", "1", "--pr", "10"][..], extra].concat(),
        )
    };

    let user = attach(None, &[]);
    assert_eq!(user.code, 1, "{}", user.err);
    assert!(
        user.error().starts_with("no session identity here"),
        "{}",
        user.out
    );
    let other = attach(Some(REV), &[]);
    assert!(other.error().contains("belongs to Ann"), "{}", other.out);
    assert_eq!(s.slot(slot).state.as_str(), "ordered");

    let first = attach(Some(ANN), &[]);
    assert_eq!(first.code, 0, "{}", first.err);
    let attached = first.json();
    assert_eq!(
        (
            &attached["repo"],
            &attached["pr"],
            &attached["slug"],
            &attached["base"],
            &attached["head"],
            &attached["state"],
            &attached["session"]
        ),
        (
            &Value::from(STORED),
            &Value::from(10),
            &Value::from("fix-one"),
            &Value::from("main"),
            &Value::from(SHA),
            &Value::from("preparing"),
            &Value::from(ANN)
        )
    );
    assert_eq!(attached["self_review"], Value::Null);

    // The main session attaches on the slot's session's behalf; a new head refreshes the slot.
    s.pr(REPO, 10, "OPEN", "main", HEAD2);
    let again = attach(Some(MAIN), &[]);
    assert_eq!(again.code, 0, "{}", again.err);
    assert_eq!(
        (&again.json()["head"], &again.json()["session"]),
        (&Value::from(HEAD2), &Value::from(ANN))
    );
    let status = s.run_as(None, &["merge", "status", "--project", KEY]);
    assert_eq!(status.code, 0, "{}", status.err);
    assert!(
        status
            .out
            .starts_with(&format!("{STORED}#main\n  [1] #1 {STORED}#10 ")),
        "{}",
        status.out
    );
}

#[test]
fn an_attach_refuses_a_closed_pr_and_takes_the_base_of_one_that_is_not_the_default_branch() {
    let s = Suite::new();
    let slot = s.order("fix-one", &[]).slot();
    s.pr(REPO, 10, "MERGED", "main", SHA);
    let merged = s.attach(slot, 10);
    assert_eq!(merged.code, 1, "{}", merged.err);
    assert!(
        merged
            .error()
            .contains("is merged: only an open pull request is merged"),
        "{}",
        merged.out
    );
    s.pr(REPO, 10, "OPEN", "dev", SHA);
    let attached = s.attach(slot, 10);
    assert_eq!(attached.code, 0, "{}{}", attached.out, attached.err);
    assert_eq!(
        (
            &attached.json()["base"],
            &attached.json()["default_base"],
            &attached.json()["off_default"]
        ),
        (&json!("dev"), &json!("main"), &json!(true))
    );
    assert_eq!(s.slot(slot).state.as_str(), "preparing");
}

#[test]
fn a_slot_holds_one_pull_request_and_a_pull_request_rides_one_slot() {
    let s = Suite::new();
    s.pr(REPO, 10, "OPEN", "main", SHA);
    s.pr_body(REPO, 11, "OPEN", "main", HEAD2, "Ticket: fix-one\n");
    let first = s.order("fix-one", &[]).slot();
    let second = s.order("fix-two", &[]).slot();
    assert_eq!(s.attach(first, 10).code, 0);

    let other_pr = s.attach(first, 11);
    assert_eq!(other_pr.code, 1, "{}", other_pr.err);
    assert!(
        other_pr
            .error()
            .starts_with(&format!("slot #1 already holds {STORED}#10")),
        "{}",
        other_pr.out
    );
    let taken = s.attach(second, 10);
    assert_eq!(taken.code, 1, "{}", taken.err);
    assert!(
        taken
            .error()
            .starts_with(&format!("{STORED}#10 already rides slot #1")),
        "{}",
        taken.out
    );
    // A claim created only by the cancelled slot now follows the new slot; the original ticket no longer owns it.
    assert_eq!(s.cancel(first).code, 0);
    let attached = s.attach(second, 10);
    assert_eq!(attached.code, 0, "{}\n{}", attached.out, attached.err);
    let db = s.db();
    let owner = crate::store::task_links::owner(&db, KEY, REPO, 10).unwrap();
    assert_eq!(owner.as_deref(), Some("fix-two"));
    let links = crate::store::task_links::links_of(&db, KEY, "fix-two").unwrap();
    assert_eq!(links.first().and_then(|link| link.slot_no), Some(second));
}

#[test]
fn an_update_edits_what_the_plan_reads_and_names_nothing_to_change_is_refused() {
    let s = Suite::new();
    let slot = s.order("fix-one", &[]).slot();
    let other = s.order("fix-two", &[]).slot();
    let edited = s.update(
        slot,
        &[
            "--areas",
            "crates/overlord/src/cli/",
            "--areas",
            "docs",
            "--size",
            "large",
            "--eta-minutes",
            "90",
            "--depends",
            &other.to_string(),
            "--note",
            "waits on the cli",
        ],
    );
    assert_eq!(edited.code, 0, "{}{}", edited.out, edited.err);
    let json = edited.json();
    assert_eq!(
        (
            &json["areas"],
            &json["size"],
            &json["eta_minutes"],
            &json["depends"],
            &json["note"],
            &json["state"]
        ),
        (
            &json!(["crates/overlord/src/cli", "docs"]),
            &json!("large"),
            &json!(90),
            &json!([2]),
            &json!("waits on the cli"),
            &json!("ordered")
        )
    );
    let nothing = s.update(slot, &[]);
    assert_eq!(nothing.code, 1, "{}", nothing.err);
    assert!(
        nothing.error().starts_with("name what changes on slot #1"),
        "{}",
        nothing.out
    );
    // `--size` is one of the declared choices: a value that is none is a usage error, never read as the default.
    let size = s.update(slot, &["--size", "huge"]);
    assert_eq!(size.code, 2, "{}", size.err);
    assert!(
        size.err.contains("possible values: small, medium, large"),
        "{}",
        size.err
    );
    let head = s.update(slot, &["--head", "abc123"]);
    assert_eq!(head.code, 1, "{}", head.out);
    assert!(
        head.error().contains("--head is the full 40-hex head"),
        "{}",
        head.out
    );
    let foreign = s.merge(Some(REV), "update", &["--slot", "1", "--size", "small"]);
    assert!(
        foreign.error().contains("belongs to Ann"),
        "{}",
        foreign.out
    );
    let unattached = s.update(slot, &["--ready"]);
    assert_eq!(unattached.code, 1, "{}", unattached.err);
    assert!(
        unattached.error().contains("holds no pull request yet"),
        "{}",
        unattached.out
    );
}

#[test]
fn a_held_slot_leaves_ready_refuses_it_until_released_and_shows_its_reason() {
    use crate::merge::slots::SlotState;
    let s = Suite::new();
    let slot = s.ready("fix-one", 10, &head(1), &[]);
    assert_eq!(s.slot(slot).state, SlotState::Ready);
    let reasonless = s.update(slot, &["--hold=true"]);
    assert_eq!(reasonless.code, 1, "{}", reasonless.out);
    assert!(
        reasonless.error().contains("--reason"),
        "{}",
        reasonless.out
    );
    let held = s.update(
        slot,
        &["--hold=true", "--reason", "the release waits for #331"],
    );
    assert_eq!(held.code, 0, "{}{}", held.out, held.err);
    assert_eq!(
        (&held.json()["state"], &held.json()["hold"]),
        (&json!("preparing"), &json!("the release waits for #331"))
    );
    let status = s.run_as(None, &["merge", "status", "--project", KEY]);
    assert!(
        status.out.contains("held: the release waits for #331"),
        "{}",
        status.out
    );
    let refused = s.update(slot, &["--ready"]);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused
            .error()
            .contains("is held (the release waits for #331)"),
        "{}",
        refused.out
    );
    assert_eq!(s.slot(slot).state, SlotState::Preparing);
    let released = s.update(slot, &["--hold=false"]);
    assert_eq!(released.code, 0, "{}{}", released.out, released.err);
    assert_eq!(released.json()["hold"], json!(null));
    let again = s.update(slot, &["--hold=false"]);
    assert!(again.error().contains("is not held"), "{}", again.out);
    assert_eq!(s.update(slot, &["--ready"]).json()["state"], "ready");
}

#[test]
fn an_order_without_repo_reads_the_checkouts_github_origin_and_refuses_one_without() {
    let s = Suite::new();
    let argv = ["merge", "order", "--project", KEY, "--slug", "fix-one"];
    let refused = s.post_verb(ANN, &argv, "/work/no-remote", None);
    assert_eq!(refused.code, 1, "{}{}", refused.out, refused.err);
    assert_eq!(
        refused.error(),
        "no --repo and this checkout names no GitHub remote"
    );
    let ran = s.post_verb(
        ANN,
        &argv,
        "/work/checkout",
        Some("https://github.com/Alice-Dev/minutier.git"),
    );
    assert_eq!(ran.code, 0, "{}{}", ran.out, ran.err);
    assert_eq!(ran.json()["repo"], STORED);
}

#[test]
fn a_ticket_attaches_each_pull_request_of_its_own_set_and_no_other() {
    let s = Suite::new();
    for n in [10, 11, 12, 13] {
        s.pr(REPO, n, "OPEN", "main", SHA);
    }
    s.pr_body(REPO, 12, "OPEN", "main", SHA, "Ticket: fix-one");
    s.db()
        .conn()
        .execute(
            "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
             VALUES (?2, 'fix-one', lower(?1), 10, 'open', 'branch', 0)",
            rusqlite::params![REPO, KEY],
        )
        .unwrap();
    // A slot of its own ordered for each pull request asked.
    let ask = |pr: i64| {
        let slot = s.order("fix-one", &[]).slot();
        s.attach(slot, pr)
    };
    // #11 shows nothing of fix-one's: refused, and the refusal says how to make it its own.
    let unknown = ask(11);
    assert_eq!(unknown.code, 1, "{}", unknown.err);
    assert!(
        unknown
            .error()
            .contains("put a `Ticket: fix-one` line in its body"),
        "{}",
        unknown.out
    );
    // #12's body names the ticket: attached, and it joins the ticket's links, carried by its slot (#2).
    assert_eq!(ask(12).code, 0);
    let link = |pr: i64| -> String {
        s.db()
            .conn()
            .query_row(
                "SELECT how || ' ' || COALESCE(slot_no, '-') FROM task_links WHERE workspace=?1 AND slug='fix-one' AND pr=?2",
                rusqlite::params![KEY, pr],
                |r| r.get(0),
            )
            .unwrap()
    };
    assert_eq!(link(12), "merge-slot 2");
    // #11 recorded in the set (a read of its branch found it): attached, and its link learns its slot (#3).
    s.db()
        .conn()
        .execute(
            "INSERT INTO task_links (workspace, slug, repo, pr, state, branch, how, seen_ts)
             VALUES (?1, 'fix-one', ?2, 11, 'open', 'pr-11', 'branch', 0)",
            rusqlite::params![KEY, REPO.to_lowercase()],
        )
        .unwrap();
    assert_eq!(ask(11).code, 0);
    assert_eq!(link(11), "branch 3");
    // #13 is another ticket's: refused whatever it shows.
    s.db()
        .conn()
        .execute(
            "INSERT INTO task_links (workspace, slug, repo, pr, state, branch, how, seen_ts)
             VALUES (?1, 'fix-two', ?2, 13, 'open', 'pr-13', 'branch', 0)",
            rusqlite::params![KEY, REPO.to_lowercase()],
        )
        .unwrap();
    s.pr_body(REPO, 13, "OPEN", "main", SHA, "Ticket: fix-one");
    let theirs = ask(13);
    assert_eq!(theirs.code, 1, "{}", theirs.err);
    assert!(
        theirs
            .error()
            .contains("is a pull request of ticket fix-two, not of fix-one"),
        "{}",
        theirs.out
    );
}

#[test]
fn a_first_attach_cannot_take_another_tickets_unslotted_pr_but_its_owner_can() {
    use crate::merge::slots::{count_events, event_kind::ATTACHED};
    use crate::store::task_links::{self, How, Row};
    use overlord_core::github::PrState;

    let s = Suite::new();
    s.pr_body(REPO, 10, "OPEN", "main", SHA, "Ticket: fix-one");
    let db = s.db();
    let repo_id = s.gh.repo(REPO).unwrap()["id"].as_i64().unwrap();
    let discovery = Row {
        slug: "fix-two",
        repo: REPO,
        pr: 10,
        state: PrState::Open,
        head: "pr-10",
        how: How::Branch,
        slot_no: None,
        repo_id: Some(repo_id),
    };
    task_links::upsert(&db, KEY, &discovery, T0).unwrap();
    let owned = task_links::links_of(&db, KEY, "fix-two").unwrap();
    let link = owned.first().unwrap();
    let link_id = link.link_id;
    assert_eq!(link.slot_no, None);

    let other_ticket = Row {
        slug: "fix-one",
        state: PrState::Closed,
        head: "different-head",
        ..discovery
    };
    task_links::upsert(&db, KEY, &other_ticket, T0 + 1.0).unwrap();
    assert_eq!(task_links::links_of(&db, KEY, "fix-two").unwrap(), owned);
    assert_eq!(task_links::primary_pr(&db, KEY, "fix-one").unwrap(), None);

    let slot = s.order("fix-one", &["--branch", "pr-10"]).slot();
    let ordered = s.slot(slot);
    let pending = task_links::pending_of_slot(&db, KEY, slot)
        .unwrap()
        .unwrap();
    let refused = s.attach(slot, 10);
    assert_eq!(refused.code, 1, "{}", refused.out);
    assert!(
        refused
            .error()
            .contains("is a pull request of ticket fix-two, not of fix-one"),
        "{}",
        refused.out
    );
    assert_eq!(s.slot(slot), ordered);
    assert_eq!(
        task_links::pending_of_slot(&db, KEY, slot).unwrap(),
        Some(pending)
    );
    assert_eq!(task_links::links_of(&db, KEY, "fix-two").unwrap(), owned);
    assert_eq!(count_events(&db, KEY, slot, ATTACHED).unwrap(), 0);

    let owner_slot = s.order("fix-two", &["--branch", "pr-10"]).slot();
    // Even the same ticket cannot bind a PR link to the slot using a different repository id.
    let different_repo = Row {
        repo_id: Some(repo_id + 1),
        ..discovery
    };
    let refused = task_links::attach_link(&db, KEY, owner_slot, &different_repo, T0).unwrap_err();
    assert!(refused.message().contains("different repository"));
    assert!(
        task_links::pending_of_slot(&db, KEY, owner_slot)
            .unwrap()
            .is_some()
    );

    let attached = s.attach(owner_slot, 10);
    assert_eq!(attached.code, 0, "{}{}", attached.out, attached.err);
    assert_eq!(
        task_links::link_of_slot(&db, KEY, owner_slot).unwrap(),
        Some(link_id)
    );
    let identity: (String, String, i64, String, i64) = db
        .conn()
        .query_row(
            "SELECT slug, repo, pr, how, repo_id FROM task_links WHERE workspace=?1 AND link_id=?2",
            rusqlite::params![KEY, link_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(
        identity,
        (
            "fix-two".to_owned(),
            STORED.to_owned(),
            10,
            "branch".to_owned(),
            repo_id
        )
    );
    assert_eq!(
        task_links::pending_of_slot(&db, KEY, owner_slot).unwrap(),
        None
    );
}

#[test]
fn a_task_with_a_pull_request_attaches_another_on_the_branch_its_new_slot_was_ordered_with() {
    let s = Suite::new();
    s.pr(REPO, 11, "OPEN", "main", HEAD2);
    s.db()
        .conn()
        .execute(
            "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
             VALUES (?2, 'fix-one', lower(?1), 10, 'open', 'branch', 0)",
            rusqlite::params![REPO, KEY],
        )
        .unwrap();
    let slot = s.order("fix-one", &["--branch", "pr-11"]).slot();
    let attached = s.attach(slot, 11);
    assert_eq!(attached.code, 0, "{}{}", attached.out, attached.err);
}

#[test]
fn an_attach_names_its_own_tickets_pull_request_and_never_takes_over_another_live_slot() {
    let s = Suite::new();
    s.pr(REPO, 10, "OPEN", "main", SHA);
    s.pr(REPO, 11, "OPEN", "main", SHA);
    s.db()
        .conn()
        .execute(
            "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
             VALUES (?2, 'fix-one', lower(?1), 10, 'open', 'branch', 0)",
            rusqlite::params![REPO, KEY],
        )
        .unwrap();
    // fix-one closes #10: its slot attaches #10 alone.
    let slot = s.order("fix-one", &[]).slot();
    let other_pr = s.attach(slot, 11);
    assert_eq!(other_pr.code, 1, "{}", other_pr.err);
    assert!(
        other_pr
            .error()
            .contains(&format!("closes {STORED}#10, not {STORED}#11")),
        "{}",
        other_pr.out
    );

    assert_eq!(s.attach(slot, 10).code, 0);
    assert_eq!(s.update(slot, &["--ready"]).code, 0);
    assert_eq!(s.call(slot).code, 0);
    // Another session's work ticket orders a slot and attaches #10: refused, and Ann's call stands.
    s.db()
        .conn()
        .execute(
            "UPDATE subjects SET session=?1 WHERE workspace=?2 AND slug='fix-two'",
            rusqlite::params![REV, KEY],
        )
        .unwrap();
    let theirs = s.merge(Some(REV), "order", &["--slug", "fix-two", "--repo", REPO]);
    assert_eq!(theirs.code, 0, "{}", theirs.err);
    let takeover = s.merge(
        Some(REV),
        "attach",
        &["--slot", &theirs.slot().to_string(), "--pr", "10"],
    );
    assert_eq!(takeover.code, 1, "{}", takeover.err);
    assert!(
        takeover
            .error()
            .starts_with(&format!("{STORED}#10 already rides slot #{slot}")),
        "{}",
        takeover.out
    );
    let live = s.board().into_iter().find(|b| b["slot"] == slot).unwrap();
    assert_eq!(
        (&live["slug"], &live["session"], &live["state"]),
        (
            &Value::from("fix-one"),
            &Value::from(ANN),
            &Value::from("called")
        )
    );
}

/// A repository name GitHub gave another repository: the links the earlier one left move off it (to the name GitHub
/// reports for its id now, else `<name>-deleted-<id>`, its settled slots with them) and never claim or block a pull
/// request of the new one; a link recorded before ids were kept is the name's current holder's and still blocks.
#[test]
fn a_reused_repo_name_lets_its_new_pull_requests_attach_past_the_old_repositorys_links() {
    let s = Suite::new();
    s.gh.set_repo(
        "acme/dotfiles",
        json!({"allow_squash_merge": true, "default_branch": "main", "full_name": "acme/dotfiles", "id": 555}),
    );
    s.pr(REPO, 10, "OPEN", "main", SHA);
    s.db()
        .conn()
        .execute(
            "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
             VALUES (?2, 'fix-one', lower(?1), 10, 'open', 'branch', 0)",
            rusqlite::params![REPO, KEY],
        )
        .unwrap();
    for n in [13, 14, 15] {
        s.pr_body(REPO, n, "OPEN", "main", SHA, "Ticket: fix-one");
    }
    s.db()
        .conn()
        .execute_batch(&format!(
            "INSERT INTO task_links (workspace, slug, repo, pr, state, branch, how, seen_ts, repo_id, slot_no) VALUES
               ('{KEY}', 'fix-two', '{repo}', 13, 'merged', 'old-13', 'branch', 0, 777, 90),
               ('{KEY}', 'fix-two', '{repo}', 14, 'open', 'old-14', 'branch', 0, 555, 91),
               ('{KEY}', 'fix-two', '{repo}', 15, 'open', 'old-15', 'branch', 0, NULL, NULL);
             INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha, state, ordered_ts, updated_ts)
               VALUES ('{KEY}', 90, '{repo}', 'main', 'fix-two', '{ANN}', 13, 'h', 'merged', 0, 0),
                      ('{KEY}', 91, '{repo}', 'main', 'fix-two', '{ANN}', 14, 'h', 'ready', 0, 0);
             INSERT INTO admin_merge_grant (workspace, repo, pr, session, level, granted_by, granted_ts)
               VALUES ('{KEY}', '{repo}', 13, '{ANN}', 'ask-once', 'user', 0);
             INSERT INTO merge_train (id, workspace, repo, base, driver, state, train_pr, created_ts, updated_ts, slot_no)
               VALUES (7, '{KEY}', '{repo}', 'main', '{ANN}', 'merged', 13, 0, 0, 90);
             INSERT INTO merge_train_member (workspace, repo, train_id, slot_no, pos, head_sha, added_ts)
               VALUES ('{KEY}', '{repo}', 7, 90, 0, 'h', 0);",
            repo = REPO.to_lowercase()
        ))
        .unwrap();
    let ask = |pr: i64| {
        let slot = s.order("fix-one", &[]).slot();
        s.attach(slot, pr)
    };
    let deleted = ask(13);
    assert_eq!(deleted.code, 0, "{}{}", deleted.out, deleted.err);
    let renamed = ask(14);
    assert_eq!(renamed.code, 0, "{}{}", renamed.out, renamed.err);
    let unknown = ask(15);
    assert!(
        unknown
            .error()
            .contains("is a pull request of ticket fix-two, not of fix-one"),
        "{}",
        unknown.out
    );
    let links: Vec<String> = s
        .db()
        .conn()
        .prepare(
            "SELECT slug || ' ' || repo || '#' || pr || ' ' || state || ' id=' || COALESCE(repo_id, '-')
               FROM task_links WHERE pr IS NOT NULL ORDER BY pr, slug",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    let id = lock(&s.gh.repos)[&REPO.to_lowercase()]["id"].clone();
    assert_eq!(
        links,
        [
            format!("fix-one alice-dev/minutier#10 open id={id}"),
            format!("fix-one alice-dev/minutier#13 open id={id}"),
            "fix-two alice-dev/minutier-deleted-777#13 merged id=777".to_owned(),
            format!("fix-one alice-dev/minutier#14 open id={id}"),
            "fix-two acme/dotfiles#14 open id=555".to_owned(),
            format!("fix-two alice-dev/minutier#15 open id={id}"),
        ]
    );
    let rows = |sql: &str| -> Vec<String> {
        s.db()
            .conn()
            .prepare(sql)
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    };
    // The old repository's slots, live or settled, and its admin-merge yes go with its links.
    assert_eq!(
        rows(
            "SELECT slot_no || ' ' || repo || ' ' || state FROM merge_slot WHERE slot_no IN (90, 91) ORDER BY slot_no"
        ),
        [
            "90 alice-dev/minutier-deleted-777 merged",
            "91 acme/dotfiles ready"
        ]
    );
    assert_eq!(
        rows("SELECT repo || '#' || pr FROM admin_merge_grant"),
        ["alice-dev/minutier-deleted-777#13"]
    );
    assert_eq!(
        rows(
            "SELECT t.repo || ' ' || m.repo FROM merge_train t JOIN merge_train_member m ON m.train_id = t.id"
        ),
        ["alice-dev/minutier-deleted-777 alice-dev/minutier-deleted-777"]
    );
}

#[test]
fn a_session_host_that_refuses_notices_never_undoes_a_merge_verb_and_a_call_tells_nobody() {
    let s = Suite::new();
    s.pr(REPO, 10, "OPEN", "main", SHA);
    s.rpc.lock().unwrap().prompt_error = Some("the host is down".to_owned());
    let ordered = s.order("fix-one", &[]);
    assert_eq!(ordered.code, 0, "{}", ordered.err);
    assert_eq!(ordered.json()["state"], "ordered");
    assert_eq!(s.attach(1, 10).code, 0);
    assert_eq!(s.update(1, &["--ready"]).code, 0);
    let called = s.call(1);
    assert_eq!(called.code, 0, "{}", called.err);
    assert_eq!(s.states(), [(1, "called".to_owned())]);
    let extended = s.merge(Some(ORCH), "extend", &["--slot", "1"]);
    assert_eq!(extended.code, 0, "{}", extended.err);
    let revoked = s.merge(Some(MAIN), "revoke", &["--slot", "1", "--reason", "red"]);
    assert_eq!(revoked.code, 0, "{}", revoked.err);
    assert_eq!(revoked.json()["state"], "expired");
    assert_eq!(s.update(1, &["--ready"]).json()["state"], "ready");
    let cancelled = s.cancel(1);
    assert_eq!(cancelled.code, 0, "{}", cancelled.err);
    assert_eq!(cancelled.json()["state"], "cancelled");
    assert!(s.told_to(ANN).is_empty() && s.told_to(ORCH).is_empty());
}

#[test]
fn the_verbs_refuse_a_slot_nobody_ordered_and_a_revoke_without_a_reason() {
    let s = Suite::new();
    let slot = s.ready("fix-one", 10, SHA, &[]);
    let blank = s.merge(
        Some(ORCH),
        "revoke",
        &["--slot", &slot.to_string(), "--reason", "  "],
    );
    assert_eq!(blank.code, 1, "{}", blank.err);
    assert_eq!(blank.error(), "--reason says its session why");
    let absent = "no slot #99 in this workspace";
    assert_eq!(s.call(99).error(), absent);
    assert_eq!(s.update(99, &["--ready"]).error(), absent);
    assert_eq!(s.cancel(99).error(), absent);
    for (verb, extra) in [
        ("add", &["--carried", "1"][..]),
        ("drop", &["--carried", "1", "--note", "why"][..]),
    ] {
        let train = s.train(Some(ORCH), verb, &[&["--slot", "99"][..], extra].concat());
        assert_eq!(train.error(), absent, "{verb}");
    }
    let blank_note = s.train(
        Some(ORCH),
        "drop",
        &["--slot", "1", "--carried", "2", "--note", "  "],
    );
    assert_eq!(
        blank_note.error(),
        "--note says its session why it was dropped"
    );
    assert_eq!(s.cancel(slot).code, 0);
    let gone = s.cancel(slot);
    assert_eq!(gone.error(), "slot #1 is cancelled: no live slot to change");
    let cancelled = s.train(Some(ORCH), "add", &["--slot", "1", "--carried", "2"]);
    assert_eq!(
        cancelled.error(),
        "slot #1 carries nothing: it is no merge train"
    );
}

#[test]
fn live_sql_lists_exactly_the_live_states() {
    use crate::merge::slots::SlotState;
    let live: Vec<String> = SlotState::ALL
        .into_iter()
        .filter(|s| s.is_live())
        .map(|s| format!("'{}'", s.as_str()))
        .collect();
    assert_eq!(SlotState::LIVE_SQL, format!("({})", live.join(",")));
}

#[test]
fn open_sql_lists_exactly_the_open_train_states() {
    use crate::merge::train::TrainState;
    let open: Vec<String> = TrainState::ALL
        .into_iter()
        .filter(|s| s.is_open())
        .map(|s| format!("'{}'", s.as_str()))
        .collect();
    assert_eq!(TrainState::OPEN_SQL, format!("({})", open.join(",")));
}
