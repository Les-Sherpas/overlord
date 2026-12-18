//! `overlord subject depend|block|block-rule`: the verbs that record why an agent stopped
//! (docs/specs/2026-12-17-agent-idleness.md):
//! - `subject depend --slug S --on T --reason R` (or `--clear`): a task link, S waits on task T.
//! - `subject block --slug S --case C …` (or `--clear B<id>`): a Blockers card, a named wait, a probe wait or a parked
//!   card.
//! - hidden `subject block-rule`: the guard extension's record of a refusal, stdin `{slug, rule, call, reason}`.
//! - hidden `subject clear-rule`: the guard extension's end of those records, once the session moved on (a tool call
//!   gated after the refusal succeeded, or its turn ended).
//!
//! The holder of S declares for S; the main session, and the user, for any slug.

use overlord_core::Error;
use overlord_core::jobs::USER_SENDER;
use overlord_db::Db;
use serde_json::{Value, json};

use super::{Ctx, Handler, Keyed, LeafKind, Output, Registry};
use crate::caller::{Caller, Gate, proven_spawned, require_session, sender_of};
use crate::idleness::cases::{
    Case, TargetRule, check_probe, check_target, parse_datetime, parse_window,
};
use crate::idleness::readers::sha_in_overlord;
use crate::idleness::records::{Clearer, may_clear};
use crate::store::blockers::{self, BlockerKind, NewBlocker};
use crate::store::sessions::{find_session, main_name};
use crate::store::task_deps;
use crate::store::task_links;
use crate::store::tickets::{open_of_session, record_of};

/// Who is calling, and whether that caller may declare for any slug.
struct Actor {
    name: String,
    /// The main session or the user.
    any_slug: bool,
    user: bool,
}

/// Whose declaration it is: `--session`, else the caller's own. A spawned session names another only as the main
/// session.
fn wait_session(db: &Db, key: &str, given: Option<&str>, caller: &Caller) -> Result<String, Error> {
    let Some(given) = given else {
        return Ok(sender_of(caller)
            .map_err(|_| {
                Error::refused(
                    "this call is not proven to be a session: run it through overlordd with the session's own token, or as the user pass `--session <name>`",
                )
            })?
            .session);
    };
    if let Some(proven) = proven_spawned(caller)
        && given != proven
        && proven != main_name(db, key)?
    {
        return Err(Error::refused(format!(
            "{proven} declares only for its own ticket: only the main session or the user sets {given}'s"
        )));
    }
    Ok(given.to_owned())
}

/// `--session`, else the caller's own session (`wait_session`); a caller that is no session is the user.
fn actor(db: &Db, key: &str, given: Option<&str>, caller: &Caller) -> Result<Actor, Error> {
    if given.is_none() && caller.claimed_session().is_none() {
        return Ok(Actor {
            name: USER_SENDER.to_owned(),
            any_slug: true,
            user: true,
        });
    }
    let name = wait_session(db, key, given, caller)?;
    let any_slug = main_name(db, key)? == name;
    Ok(Actor {
        name,
        any_slug,
        user: false,
    })
}

/// Refused unless `who` may declare for the open ticket `slug`: its holder, the main session or the user.
fn require_declarer(db: &Db, key: &str, slug: &str, who: &Actor) -> Result<(), Error> {
    let record = record_of(db, key, slug)?;
    if !record.is_open() {
        return Err(Error::refused(format!(
            "{slug} is closed: a closed ticket never reopens. Declare for an open ticket, or for none"
        )));
    }
    if !who.any_slug && record.session.as_deref() != Some(who.name.as_str()) {
        return Err(Error::refused(format!(
            "{slug} is held by {}, not {}: declare only for your own ticket, or ask the main session to",
            record.session.as_deref().unwrap_or("nobody"),
            who.name
        )));
    }
    Ok(())
}

fn dep_json(d: &task_deps::DepRow) -> Value {
    json!({
        "slug": d.slug,
        "on_slug": d.on_slug,
        "reason": d.reason,
        "declared_by": d.declared_by,
        "declared_ts": d.declared_ts,
        "resolved_ts": d.resolved_ts,
        "resolved_by": d.resolved_by,
        "woken_ts": d.woken_ts,
    })
}

/// `subject depend`: link `--slug` to the task it waits on, or with `--clear` drop the link.
fn depend(ctx: &Ctx) -> Result<Output, Error> {
    let (db, key, slug) = (ctx.db()?, ctx.key()?, ctx.required("slug")?);
    let who = actor(db, key, ctx.args.str("session"), &ctx.caller())?;
    let on = ctx.required("on")?;
    if ctx.args.flag("clear") {
        if !who.any_slug {
            return Err(Error::refused(format!(
                "{} cannot drop a task link: only the main session does. Ask it to run `subject_depend --clear` for {slug} --on {on}",
                who.name
            )));
        }
        return Ok(Output::Json(
            json!({ "resolved": task_deps::resolve(db, key, slug, on, &who.name, ctx.now)? }),
        ));
    }
    require_declarer(db, key, slug, &who)?;
    let reason = ctx.args.str("reason").unwrap_or("");
    let dep = task_deps::declare(db, key, slug, on, reason, &who.name, ctx.now)?;
    Ok(Output::Json(json!({ "dep": dep_json(&dep) })))
}

/// `B12` or `12` as a card id.
fn card_id(text: &str) -> Result<i64, Error> {
    text.trim()
        .trim_start_matches(['B', 'b'])
        .parse()
        .map_err(|_| {
            Error::refused(format!(
                "--clear takes a card id as `subject_show` prints it, like B12, not `{text}`"
            ))
        })
}

fn clear(ctx: &Ctx, who: &Actor, slug: &str, id_text: &str) -> Result<Output, Error> {
    let (db, key) = (ctx.db()?, ctx.key()?);
    let id = card_id(id_text)?;
    let row = blockers::get(db, key, id)?
        .filter(|r| r.slug == slug)
        .ok_or_else(|| {
            Error::refused(format!(
                "{slug} has no card B{id}: `subject_show` lists its cards"
            ))
        })?;
    let by = if who.user {
        Clearer::User
    } else {
        Clearer::Session(&who.name)
    };
    may_clear(db, key, &row, by)?;
    Ok(Output::Json(
        json!({ "cleared": blockers::clear(db, key, id, &who.name, "cleared", ctx.now)? }),
    ))
}

/// The pull request `url` names, as `(owner/repo lowercased, number)`.
fn pr_of(url: &str) -> Option<(String, i64)> {
    let rest = url.strip_prefix("https://github.com/")?;
    let mut parts = rest.split('/');
    let (owner, repo, kind, n) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    (kind == "pull").then_some(())?;
    Some((format!("{owner}/{repo}").to_lowercase(), n.parse().ok()?))
}

/// The fixed sentence a built-in case's card shows.
fn prose_of(case: &Case, target: Option<&str>) -> String {
    let t = target.unwrap_or("");
    match case {
        Case::PrChecksDone => match target {
            Some(t) => format!("Waits for the checks on {t} to finish"),
            None => "Waits for the checks on its pull request to finish".to_owned(),
        },
        Case::TrunkChecksDone => {
            format!("Waits for the checks on the merge commit of {t} to finish")
        }
        Case::RunDone => format!("Waits for the run {t} to finish"),
        Case::AgentReviewDone => format!("Waits for {t} to finish its review"),
        Case::PoolReviewDone => "Waits for a pool reviewer to review its pull request".to_owned(),
        Case::PrMerged => "Waits for its pull request to merge".to_owned(),
        Case::OutsidePrMerged => format!("Waits for {t} to merge"),
        Case::NodeOnline => format!("Waits for node {t} to come back online"),
        Case::OverlordLive => format!("Waits for Overlord commit {t} to be live"),
        Case::DatetimeReached => format!("Waits until {t}"),
        Case::WindowOpened => format!("Waits for the window {t} to open"),
        Case::Probe(name) => format!("Waits for {name}"),
    }
}

/// The checks a built-in case needs beyond the syntax of its target; the target is returned as it is stored (a
/// default filled in).
fn check_case(
    db: &Db,
    key: &str,
    slug: &str,
    case: &Case,
    target: Option<String>,
    sha_known: &dyn Fn(&str) -> bool,
) -> Result<Option<String>, Error> {
    match case {
        Case::OutsidePrMerged => {
            let url = target.as_deref().unwrap_or("");
            if let Some((repo, pr)) = pr_of(url)
                && let Some(owner) = task_links::owner(db, key, &repo, pr)?
            {
                if owner == slug {
                    return Err(Error::refused(format!(
                        "that PR is {slug}'s own: wait for its checks with `--case pr-checks-done`, or for its merge with `--case pr-merged`"
                    )));
                }
                // A closed ticket never closes the link: waiting on it never resolves, so the PR is outside.
                if record_of(db, key, &owner)?.is_open() {
                    return Err(Error::refused(format!(
                        "that PR belongs to {owner}: `subject_depend --on {owner}`"
                    )));
                }
            }
            Ok(target)
        }
        Case::PrChecksDone if target.is_none() => {
            let open: Vec<_> = task_links::recorded(db, key, slug)?
                .into_iter()
                .filter(|p| p.open)
                .map(|p| format!("https://github.com/{}/pull/{}", p.repo, p.number))
                .collect();
            if open.len() > 1 {
                return Err(Error::refused(format!(
                    "{slug} has {} open pull requests: pass `--target` with one of {}",
                    open.len(),
                    open.join(", ")
                )));
            }
            if open.is_empty() {
                return Err(Error::refused(format!(
                    "{slug} has no open pull request to watch: pass `--target` with the pull request's URL, or open it first"
                )));
            }
            Ok(open.into_iter().next())
        }
        Case::NodeOnline => {
            let node = target.as_deref().unwrap_or("");
            if !crate::node::registry::is_live_name(db, node)? {
                return Err(Error::refused(format!(
                    "`node-online {node}`: no node of that name is enrolled (`overlord node list`), so it never comes online"
                )));
            }
            Ok(target)
        }
        Case::OverlordLive => {
            let sha = target.as_deref().unwrap_or("");
            if !sha_known(sha) {
                return Err(Error::refused(format!(
                    "`overlord-live {sha}`: {} has no such commit on GitHub, and a sha is only ever read there. Wait on the pull request that carries it instead: `--case outside-pr-merged --target <its URL>`",
                    overlord_core::version::RELEASE_REPO
                )));
            }
            Ok(target)
        }
        Case::AgentReviewDone => {
            let name = target.as_deref().unwrap_or("");
            if find_session(db, name, Some(key))?.is_none() {
                return Err(Error::refused(format!(
                    "`agent-review-done {name}`: no session of that name exists in this workspace (`session list`)"
                )));
            }
            Ok(target)
        }
        _ => Ok(target),
    }
}

fn require<'a>(ctx: &'a Ctx, what: &str, case: &str) -> Result<&'a str, Error> {
    ctx.args
        .str(what)
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .ok_or_else(|| Error::refused(format!("`--case {case}` needs `--{what}`")))
}

fn card(id: i64, fresh: bool) -> Output {
    Output::Json(json!({ "id": format!("B{id}"), "new": fresh }))
}

fn parked(ctx: &Ctx, who: &Actor, slug: &str) -> Result<Output, Error> {
    let (db, key) = (ctx.db()?, ctx.key()?);
    let owner = require(ctx, "owner", "parked")?;
    let condition = require(ctx, "condition", "parked")?;
    if owner != "user" && find_session(db, owner, Some(key))?.is_none() {
        return Err(Error::refused(format!(
            "--owner `{owner}` is no session of this workspace: name the session that ends the wait, or `user`"
        )));
    }
    // A card is one per ticket: another owner or condition is another wait, and merging it into the open card would
    // drop the new owner.
    if let Some(open) = blockers::open_of(db, key, slug)?.into_iter().find(|c| {
        c.kind == BlockerKind::Parked && (c.owner.as_deref() != Some(owner) || c.prose != condition)
    }) {
        return Err(Error::refused(format!(
            "{slug} is already parked by B{} (owner {}, \"{}\"): end it with `--clear B{}` before parking it again",
            open.id,
            open.owner.as_deref().unwrap_or("nobody"),
            open.prose,
            open.id
        )));
    }
    let (id, fresh) = blockers::raise(
        db,
        key,
        &NewBlocker {
            slug,
            kind: BlockerKind::Parked,
            name: "parked",
            target: None,
            prose: condition,
            detail: None,
            owner: Some(owner),
            raised_by: &who.name,
            next_ts: None,
            every_s: None,
        },
        ctx.now,
    )?;
    Ok(card(id, fresh))
}

fn probe(ctx: &Ctx, who: &Actor, slug: &str) -> Result<Output, Error> {
    let (db, key) = (ctx.db()?, ctx.key()?);
    let name = require(ctx, "name", "probe")?;
    let every = require(ctx, "every", "probe")?;
    // A probe already stored is waited on again by its name alone.
    let stored = blockers::probe(db, key, name)?;
    let description = match (ctx.args.str("description"), &stored) {
        (Some(d), _) => d,
        (None, Some(s)) => s.description.as_str(),
        (None, None) => return Err(Error::refused("`--case probe` needs `--description`")),
    };
    let script = match (ctx.args.str("script"), &stored) {
        (Some(s), _) => s,
        (None, Some(s)) => s.script.as_str(),
        (None, None) => return Err(Error::refused("`--case probe` needs `--script`")),
    };
    let spec = check_probe(
        name,
        description,
        script,
        ctx.args.str("first"),
        every,
        ctx.now,
    )?;
    blockers::put_probe(db, key, &spec, &who.name, ctx.now)?;
    let case = Case::Probe(spec.name.clone());
    let (id, fresh) = blockers::raise(
        db,
        key,
        &NewBlocker {
            slug,
            kind: BlockerKind::Wait,
            name: &case.name(),
            target: None,
            prose: &format!("Waits for {}: {}", spec.name, spec.description),
            detail: None,
            owner: None,
            raised_by: &who.name,
            next_ts: Some(spec.first_ts),
            every_s: Some(spec.every_s),
        },
        ctx.now,
    )?;
    Ok(card(id, fresh))
}

fn named(
    ctx: &Ctx,
    who: &Actor,
    slug: &str,
    name: &str,
    sha_known: &dyn Fn(&str) -> bool,
) -> Result<Output, Error> {
    let (db, key) = (ctx.db()?, ctx.key()?);
    let case = Case::parse(name)?;
    if matches!(case, Case::Probe(_)) {
        return Err(Error::refused(
            "a probe wait is `--case probe` with `--name`, `--description`, `--script` and `--every`",
        ));
    }
    // A pull request URL is stored lowercase, as `task_links` records its repository: one pull request, one card.
    let target = check_target(&case, ctx.args.str("target"), ctx.now)?.map(|t| {
        if matches!(
            case,
            Case::PrChecksDone | Case::TrunkChecksDone | Case::OutsidePrMerged
        ) {
            t.to_lowercase()
        } else {
            t
        }
    });
    let target = check_case(db, key, slug, &case, target, sha_known)?;
    let next_ts = match (&case, target.as_deref()) {
        (Case::DatetimeReached, Some(t)) => Some(parse_datetime(t)?),
        (Case::WindowOpened, Some(t)) => parse_window(t)?.next(ctx.now).map(|(open, _)| open),
        _ => None,
    };
    debug_assert!(case.target_rule() != TargetRule::Required || target.is_some());
    let (id, fresh) = blockers::raise(
        db,
        key,
        &NewBlocker {
            slug,
            kind: BlockerKind::Wait,
            name: &case.name(),
            target: target.as_deref(),
            prose: &prose_of(&case, target.as_deref()),
            detail: None,
            owner: None,
            raised_by: &who.name,
            next_ts,
            every_s: None,
        },
        ctx.now,
    )?;
    Ok(card(id, fresh))
}

/// `subject block`.
async fn block(ctx: Ctx) -> Result<Output, Error> {
    // Before the db is borrowed for the turn: the sha check awaits the app's token.
    let case_name = ctx.args.str("case").map_or("", str::trim);
    let app = if case_name == "overlord-live" {
        crate::github_app::daemon::DaemonGithub::shared(&ctx.env)
            .app_auth(overlord_core::version::RELEASE_REPO)
            .await?
    } else {
        None
    };
    let (db, key, slug) = (ctx.db()?, ctx.key()?, ctx.required("slug")?);
    let who = actor(db, key, ctx.args.str("session"), &ctx.caller())?;
    if let Some(id) = ctx.args.str("clear") {
        return clear(&ctx, &who, slug, id);
    }
    require_declarer(db, key, slug, &who)?;
    match case_name {
        "" => Err(Error::refused(format!(
            "`subject_block` needs `--case`: one of {}, `probe` or `parked` (or `--clear B<id>`)",
            crate::idleness::cases::Case::BUILT_IN.join(", ")
        ))),
        "parked" => parked(&ctx, &who, slug),
        "probe" => probe(&ctx, &who, slug),
        name => {
            let sha_known = |sha: &str| sha_in_overlord(ctx.exec.as_ref(), app.as_ref(), sha);
            named(&ctx, &who, slug, name, &sha_known)
        }
    }
}

const RULE_GATE: Gate = Gate {
    does: "records a refused call",
    instead: "this verb is the guard extension's; a refusal is recorded by it alone",
};

/// `subject block-rule`: the guard refused `call` by `rule`; the holder's session leaves an amber card.
async fn block_rule(mut ctx: Ctx) -> Result<Output, Error> {
    let text = ctx.inputs.stdin_text()?;
    let request: Value = serde_json::from_str(&text)
        .map_err(|e| Error::refused(format!("subject block-rule: stdin is no JSON: {e}")))?;
    let field = |name: &str| {
        request
            .get(name)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| {
                Error::refused(format!(
                    "subject block-rule: stdin names no `{name}` string"
                ))
            })
    };
    let (rule, call, reason) = (field("rule")?, field("call")?, field("reason")?);
    let given = request
        .get("slug")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let now = ctx.clock.now();
    let k = Keyed::of(&mut ctx)?;
    let session = require_session(&k.db, &k.key, &RULE_GATE, &k.caller)?;
    let db = k.db();
    // Without a slug, the ticket the session holds; a session that holds none records nothing.
    let slug = match given {
        Some(slug) => slug,
        None => match open_of_session(&db, &k.key, &session)?.into_iter().next() {
            Some(t) => t.slug,
            None => return Ok(Output::Json(json!({ "id": null, "new": false }))),
        },
    };
    let who = Actor {
        any_slug: main_name(&db, &k.key)? == session,
        name: session,
        user: false,
    };
    require_declarer(&db, &k.key, &slug, &who)?;
    let first_line = reason.lines().next().unwrap_or("");
    let (id, fresh) = blockers::raise(
        &db,
        &k.key,
        &NewBlocker {
            slug: &slug,
            kind: BlockerKind::Rule,
            name: &rule,
            target: Some(&call),
            prose: &format!("Refused by rule {rule}"),
            detail: Some(&format!("{call}\n{first_line}")),
            owner: None,
            raised_by: &who.name,
            next_ts: None,
            every_s: None,
        },
        now,
    )?;
    Ok(Output::Json(
        json!({ "id": format!("B{id}"), "new": fresh }),
    ))
}

const CLEAR_RULE_GATE: Gate = Gate {
    does: "ends a session's refused-call cards",
    instead: "this verb is the guard extension's; the main session or the user clears a card with `subject block --clear B<id>`",
};

/// `subject clear-rule`: the calling session moved on past its refusals (a later call succeeded, or its turn ended),
/// so every open rule card it raised ends, on whichever ticket it raised it.
async fn clear_rule(mut ctx: Ctx) -> Result<Output, Error> {
    let now = ctx.clock.now();
    let k = Keyed::of(&mut ctx)?;
    let session = require_session(&k.db, &k.key, &CLEAR_RULE_GATE, &k.caller)?;
    let db = k.db();
    let mut cleared = Vec::new();
    for card in blockers::open_all(&db, &k.key)? {
        if card.kind == BlockerKind::Rule
            && card.raised_by == session
            && blockers::clear(&db, &k.key, card.id, &session, "moved-on", now)?
        {
            cleared.push(format!("B{}", card.id));
        }
    }
    Ok(Output::Json(json!({ "cleared": cleared })))
}

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("subject depend", Handler::sync(|ctx| depend(&ctx)))?;
    registry.set("subject block", Handler::async_fn(block))?;
    registry.add_hidden(
        "subject block-rule",
        LeafKind::Keyed,
        "the guard extension's record of a refused call, an amber card on the session's ticket (stdin: {\"slug\": …, \"rule\": …, \"call\": …, \"reason\": …}; stdout: {\"id\": …, \"new\": …})",
        Vec::new(),
        Handler::async_fn(block_rule),
    )?;
    registry.add_hidden(
        "subject clear-rule",
        LeafKind::Keyed,
        "the guard extension's end of the calling session's refused-call cards, once a later call passed or its turn ended (stdout: {\"cleared\": [\"B<id>\", …]})",
        Vec::new(),
        Handler::async_fn(clear_rule),
    )
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::Value;

    use crate::rpc::fake::{FakeHost, FakeRpc};
    use crate::tests::verb_support;
    use overlord_testkit::World;

    const KEY: &str = "/test/block";
    const PR: &str = "https://github.com/acme/app/pull/7";

    struct Suite {
        _host: verb_support::Hosted,
        world: World,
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
            self.json()["error"].as_str().unwrap_or_default().to_owned()
        }
    }

    impl Suite {
        fn new() -> Suite {
            let world = World::new();
            let mut rpc = FakeRpc::new();
            for session in ["Ann", "Bob", "Q"] {
                rpc.child(session).pid = std::process::id();
            }
            let host = verb_support::host(
                &world.state_dir(),
                Arc::new(FakeHost::of(Arc::new(Mutex::new(rpc)))),
            );
            let s = Suite { _host: host, world };
            assert_eq!(
                s.run("", &["init", "--project", KEY, "--main", "Q"]).code,
                0
            );
            for name in ["Ann", "Bob"] {
                let r = s.run(
                    "",
                    &[
                        "session",
                        "add",
                        "--profile",
                        "worker",
                        "--project",
                        KEY,
                        "--name",
                        name,
                    ],
                );
                assert_eq!(r.code, 0, "{}{}", r.out, r.err);
            }
            for (slug, holder) in [("ann-work", "Ann"), ("bob-work", "Bob"), ("loose", "")] {
                let mut args = vec!["subject", "add", "--project", KEY, "--slug", slug];
                if !holder.is_empty() {
                    args.extend(["--session", holder]);
                }
                assert_eq!(s.run("", &args).code, 0);
            }
            s
        }

        fn run(&self, session: &str, args: &[&str]) -> Ran {
            let out = verb_support::Cli::new(&self.world)
                .args(args)
                .env("OVERLORD_SESSION", session)
                .env("OVERLORD_KEY", KEY)
                .run();
            Ran {
                code: out.code,
                out: out.stdout,
                err: out.stderr,
            }
        }

        fn verb(&self, session: &str, verb: &str, rest: &[&str]) -> Ran {
            let mut args = vec!["subject", verb, "--project", KEY];
            args.extend(rest);
            self.run(session, &args)
        }

        fn link(&self, slug: &str, state: &str, pr: i64) {
            let db = overlord_db::Db::open(
                &overlord_db::path_in(&self.world.state_dir()),
                &self.world.env,
            )
            .unwrap();
            db.conn()
                .execute(
                    "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
                     VALUES (?1, ?2, 'acme/app', ?3, ?4, 'branch', 0)",
                    rusqlite::params![KEY, slug, pr, state],
                )
                .unwrap();
        }
    }

    fn stored_cards(s: &Suite, slug: &str) -> Vec<crate::store::blockers::BlockerRow> {
        let db = overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env)
            .unwrap();
        crate::store::blockers::open_of(&db, KEY, slug).unwrap()
    }

    #[test]
    fn a_holder_declares_a_link_and_another_worker_is_refused() {
        let s = Suite::new();
        let ok = s.verb(
            "Ann",
            "depend",
            &[
                "--slug",
                "ann-work",
                "--on",
                "bob-work",
                "--reason",
                "needs its api",
            ],
        );
        assert_eq!(ok.code, 0, "{}{}", ok.out, ok.err);
        assert_eq!(ok.json()["dep"]["on_slug"], "bob-work");
        let refused = s.verb(
            "Bob",
            "depend",
            &["--slug", "ann-work", "--on", "loose", "--reason", "x"],
        );
        assert!(refused.error().contains("held by Ann"), "{}", refused.out);
    }

    #[test]
    fn main_declares_for_another_ticket_and_alone_clears_a_link() {
        let s = Suite::new();
        let made = s.verb(
            "Q",
            "depend",
            &["--slug", "ann-work", "--on", "loose", "--reason", "order"],
        );
        assert_eq!(made.code, 0, "{}{}", made.out, made.err);
        let worker = s.verb(
            "Ann",
            "depend",
            &["--slug", "ann-work", "--on", "loose", "--clear"],
        );
        assert!(
            worker.error().contains("only the main session"),
            "{}",
            worker.out
        );
        let main = s.verb(
            "Q",
            "depend",
            &["--slug", "ann-work", "--on", "loose", "--clear"],
        );
        assert_eq!(main.json()["resolved"], true);
    }

    #[test]
    fn a_link_with_no_reason_is_refused() {
        let s = Suite::new();
        let r = s.verb("Ann", "depend", &["--slug", "ann-work", "--on", "bob-work"]);
        assert!(r.error().contains("--reason"), "{}", r.out);
    }

    #[test]
    fn a_pr_a_ticket_owns_is_a_link_not_an_outside_wait() {
        let s = Suite::new();
        s.link("bob-work", "open", 7);
        let r = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "outside-pr-merged",
                "--target",
                PR,
            ],
        );
        assert!(
            r.error().contains("belongs to bob-work")
                && r.error().contains("subject_depend --on bob-work"),
            "{}",
            r.out
        );
        let free = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "outside-pr-merged",
                "--target",
                "https://github.com/acme/app/pull/99",
            ],
        );
        assert_eq!(free.code, 0, "{}{}", free.out, free.err);
    }

    #[test]
    fn several_open_prs_and_no_target_list_them() {
        let s = Suite::new();
        s.link("ann-work", "open", 1);
        s.link("ann-work", "open", 2);
        let r = s.verb(
            "Ann",
            "block",
            &["--slug", "ann-work", "--case", "pr-checks-done"],
        );
        let e = r.error();
        assert!(
            e.contains("pull/1") && e.contains("pull/2") && e.contains("--target"),
            "{}",
            r.out
        );
        let one = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "pr-checks-done",
                "--target",
                "https://github.com/acme/app/pull/2",
            ],
        );
        assert_eq!(one.code, 0, "{}{}", one.out, one.err);
    }

    #[test]
    fn a_single_open_pr_is_the_default_target() {
        let s = Suite::new();
        s.link("ann-work", "open", 5);
        let r = s.verb(
            "Ann",
            "block",
            &["--slug", "ann-work", "--case", "pr-checks-done"],
        );
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        assert_eq!(r.json()["new"], true);
        let card = &stored_cards(&s, "ann-work")[0];
        assert_eq!(
            card.target.as_deref(),
            Some("https://github.com/acme/app/pull/5")
        );
        // The same pull request named by hand in another case is the same card.
        let again = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "pr-checks-done",
                "--target",
                "https://github.com/Acme/App/pull/5",
            ],
        );
        assert_eq!(again.json()["id"], r.json()["id"], "{}", again.out);
    }

    #[test]
    fn checks_with_no_target_and_no_open_pr_are_refused() {
        let s = Suite::new();
        let r = s.verb(
            "Ann",
            "block",
            &["--slug", "ann-work", "--case", "pr-checks-done"],
        );
        assert!(r.error().contains("no open pull request"), "{}", r.out);
    }

    #[test]
    fn a_tickets_own_pr_is_not_outside_and_a_closed_owners_pr_is() {
        let s = Suite::new();
        s.link("ann-work", "open", 7);
        let own = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "outside-pr-merged",
                "--target",
                PR,
            ],
        );
        assert!(own.error().contains("ann-work's own"), "{}", own.out);
        let c = s.run(
            "Q",
            &["subject", "close", "--project", KEY, "--slug", "ann-work"],
        );
        assert_eq!(c.code, 0, "{}{}", c.out, c.err);
        let outside = s.verb(
            "Bob",
            "block",
            &[
                "--slug",
                "bob-work",
                "--case",
                "outside-pr-merged",
                "--target",
                PR,
            ],
        );
        assert_eq!(outside.code, 0, "{}{}", outside.out, outside.err);
    }

    #[test]
    fn a_second_parked_card_with_another_owner_is_refused_and_the_same_one_is_idempotent() {
        let s = Suite::new();
        let first = [
            "--slug",
            "ann-work",
            "--case",
            "parked",
            "--owner",
            "Bob",
            "--condition",
            "when Bob says",
        ];
        let a = s.verb("Ann", "block", &first);
        let b = s.verb("Ann", "block", &first);
        assert_eq!(a.json()["id"], b.json()["id"]);
        let other = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "parked",
                "--owner",
                "user",
                "--condition",
                "when Loup says",
            ],
        );
        assert!(
            other.error().contains("already parked by B"),
            "{}",
            other.out
        );
    }

    #[test]
    fn an_unknown_node_and_an_unknown_session_are_refused() {
        let s = Suite::new();
        let node = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "node-online",
                "--target",
                "ghost",
            ],
        );
        assert!(
            node.error().contains("no node of that name"),
            "{}",
            node.out
        );
        let review = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "agent-review-done",
                "--target",
                "Nobody",
            ],
        );
        assert!(
            review.error().contains("no session of that name"),
            "{}",
            review.out
        );
        let known = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "agent-review-done",
                "--target",
                "Bob",
            ],
        );
        assert_eq!(known.code, 0, "{}{}", known.out, known.err);
    }

    #[test]
    fn an_unknown_sha_for_overlord_live_is_refused() {
        let s = Suite::new();
        let r = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "overlord-live",
                "--target",
                "deadbeef00",
            ],
        );
        assert!(r.error().contains("no such commit"), "{}", r.out);
    }

    #[test]
    fn a_probe_stores_the_script_and_a_card_that_runs_at_its_first_time() {
        let s = Suite::new();
        let probe = [
            "--slug",
            "ann-work",
            "--case",
            "probe",
            "--name",
            "flag-is-live",
            "--description",
            "the flag is at 100%",
            "--script",
            "#!/bin/sh\nexit 1",
            "--every",
            "15m",
        ];
        let r = s.verb("Ann", "block", &probe);
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        let db = overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env)
            .unwrap();
        let stored = crate::store::blockers::probe(&db, KEY, "flag-is-live")
            .unwrap()
            .unwrap();
        assert_eq!(stored.script, "#!/bin/sh\nexit 1");
        let cards = crate::store::blockers::open_of(&db, KEY, "ann-work").unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].name, "probe:flag-is-live");
        assert_eq!(cards[0].every_s, Some(900.0));
        assert!(cards[0].next_ts.is_some());
        let again = s.verb("Ann", "block", &probe);
        assert_eq!(again.json()["id"], r.json()["id"]);
        assert_eq!(again.json()["new"], false);
        let named_only = s.verb(
            "Bob",
            "block",
            &[
                "--slug",
                "bob-work",
                "--case",
                "probe",
                "--name",
                "flag-is-live",
                "--every",
                "15m",
            ],
        );
        assert_eq!(named_only.code, 0, "{}{}", named_only.out, named_only.err);
    }

    #[test]
    fn a_probe_missing_its_fields_or_named_like_a_built_in_is_refused() {
        let s = Suite::new();
        let r = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "probe",
                "--name",
                "flag-is-live",
                "--every",
                "15m",
            ],
        );
        assert!(r.error().contains("--description"), "{}", r.out);
    }

    #[test]
    fn a_parked_card_needs_an_owner_and_a_condition() {
        let s = Suite::new();
        let bare = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "parked",
                "--condition",
                "when Bob says",
            ],
        );
        assert!(bare.error().contains("--owner"), "{}", bare.out);
        let ok = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "parked",
                "--owner",
                "Bob",
                "--condition",
                "when Bob says",
            ],
        );
        assert_eq!(ok.code, 0, "{}{}", ok.out, ok.err);
        let ghost = s.verb(
            "Ann",
            "block",
            &[
                "--slug",
                "ann-work",
                "--case",
                "parked",
                "--owner",
                "Zed",
                "--condition",
                "c",
            ],
        );
        assert!(ghost.error().contains("no session"), "{}", ghost.out);
    }

    #[test]
    fn the_same_block_twice_is_one_card_and_another_worker_cannot_clear_it() {
        let s = Suite::new();
        let args = ["--slug", "ann-work", "--case", "pool-review-done"];
        let first = s.verb("Ann", "block", &args);
        let second = s.verb("Ann", "block", &args);
        assert_eq!(first.json()["id"], second.json()["id"]);
        assert_eq!(second.json()["new"], false);
        let id = first.json()["id"].as_str().unwrap().to_owned();
        let other = s.verb("Bob", "block", &["--slug", "ann-work", "--clear", &id]);
        assert!(other.error().contains("cannot clear B"), "{}", other.out);
        let mine = s.verb("Ann", "block", &["--slug", "ann-work", "--clear", &id]);
        assert_eq!(mine.json()["cleared"], true, "{}", mine.out);
    }

    #[test]
    fn a_block_for_a_ticket_the_caller_does_not_hold_is_refused() {
        let s = Suite::new();
        let r = s.verb(
            "Bob",
            "block",
            &["--slug", "ann-work", "--case", "pool-review-done"],
        );
        assert!(r.error().contains("held by Ann"), "{}", r.out);
        let main = s.verb(
            "Q",
            "block",
            &["--slug", "ann-work", "--case", "pool-review-done"],
        );
        assert_eq!(main.code, 0, "{}{}", main.out, main.err);
    }

    #[test]
    fn block_rule_leaves_an_amber_card_on_the_held_ticket_and_none_without_one() {
        let s = Suite::new();
        let body = r#"{"rule":"gh-pr-merge","call":"gh pr merge 5","reason":"refused\nNo session merges"}"#;
        let out = verb_support::Cli::new(&s.world)
            .args(["subject", "block-rule", "--project", KEY])
            .env("OVERLORD_SESSION", "Ann")
            .env("OVERLORD_KEY", KEY)
            .stdin(body)
            .run();
        assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
        let db = overlord_db::Db::open(&overlord_db::path_in(&s.world.state_dir()), &s.world.env)
            .unwrap();
        let cards = crate::store::blockers::open_of(&db, KEY, "ann-work").unwrap();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].kind, crate::store::blockers::BlockerKind::Rule);
        assert_eq!(cards[0].name, "gh-pr-merge");
        // A session holding nothing records nothing.
        s.run(
            "",
            &[
                "session",
                "add",
                "--profile",
                "worker",
                "--project",
                KEY,
                "--name",
                "Cy",
            ],
        );
        let none = verb_support::Cli::new(&s.world)
            .args(["subject", "block-rule", "--project", KEY])
            .env("OVERLORD_SESSION", "Cy")
            .env("OVERLORD_KEY", KEY)
            .stdin(body)
            .run();
        assert_eq!(none.code, 0, "{}{}", none.stdout, none.stderr);
        assert!(none.stdout.contains("null"), "{}", none.stdout);
    }

    fn block_rule_as(s: &Suite, session: &str, rule: &str) {
        let body = format!(r#"{{"rule":"{rule}","call":"x","reason":"refused"}}"#);
        let out = verb_support::Cli::new(&s.world)
            .args(["subject", "block-rule", "--project", KEY])
            .env("OVERLORD_SESSION", session)
            .env("OVERLORD_KEY", KEY)
            .stdin(&body)
            .run();
        assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    }

    #[test]
    fn clear_rule_ends_the_callers_rule_cards_and_leaves_its_waits_and_other_sessions_cards() {
        let s = Suite::new();
        block_rule_as(&s, "Ann", "opaque-script");
        block_rule_as(&s, "Ann", "gh-pr-merge");
        block_rule_as(&s, "Bob", "opaque-script");
        let wait = s.verb(
            "Ann",
            "block",
            &["--slug", "ann-work", "--case", "pool-review-done"],
        );
        assert_eq!(wait.code, 0, "{}{}", wait.out, wait.err);

        let r = s.verb("Ann", "clear-rule", &[]);
        assert_eq!(r.code, 0, "{}{}", r.out, r.err);
        assert_eq!(
            r.json()["cleared"].as_array().map(Vec::len),
            Some(2),
            "{}",
            r.out
        );

        let ann = stored_cards(&s, "ann-work");
        assert_eq!(ann.len(), 1, "{ann:?}");
        assert_eq!(ann[0].kind, crate::store::blockers::BlockerKind::Wait);
        let bob = stored_cards(&s, "bob-work");
        assert_eq!(bob.len(), 1, "{bob:?}");
        assert_eq!(bob[0].kind, crate::store::blockers::BlockerKind::Rule);

        let again = s.verb("Ann", "clear-rule", &[]);
        assert_eq!(
            again.json()["cleared"],
            serde_json::json!([]),
            "{}",
            again.out
        );
    }
}
