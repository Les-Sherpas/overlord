//! What an open ticket waits on, as the Tasks page says it under its status: the first fact overlord holds that keeps
//! it from moving, read from the stores that own each fact (the session's queue, its start prompt, its asks, the main
//! session's pins tied to it, its declared waits, its pull request's checks, its merge slot, review and base). A ticket
//! none of them explains reads `unknown`, so a stale one stands out. Read only: nothing here queues, merges or reviews.

use std::collections::{HashMap, HashSet};

use overlord_core::Error;
use overlord_db::Db;
use serde::Serialize;

use super::waits::waits_of;
use crate::idleness::cases::Case;
use crate::merge::ci::{link_verdict, names, slot_ci};
use crate::merge::policy::{AutoMerge, auto_merge};
use crate::merge::slots::{
    ReviewState, Slot, SlotState, live_slots, minutes, review_gate, review_state,
};
use crate::merge::train::{carrying_slot, landed_member, landed_slot_rows};
use crate::pins::{PinKind, Store as Pins, UntilKind};
use crate::reviewer::requests::{RequestState, open_merge_request};
use crate::sha::short;
use crate::store::asks::pending_asks;
use crate::store::blockers::{BlockerKind, BlockerRow, open_all as open_cards};
use crate::store::sessions::{GONE_SECONDS, read_session};
use crate::store::task_deps::{DepRow, open_all as open_deps};
use crate::store::tickets::{Ticket, open_of_session};
use overlord_core::github::PrChecks;

/// Why a ticket waits, first match wins in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum WaitingKind {
    /// No session holds it.
    Unassigned,
    /// Its session retired, or its home has been gone past `GONE_SECONDS`.
    SessionGone,
    /// Its session runs another ticket first.
    Queued,
    /// Its start prompt waits for its session's turn to end.
    Starting,
    /// Its session asked the user a form.
    Ask,
    /// A main session pin ends with it: a question for the user.
    Question,
    /// It waits on another task (`subject_depend`): a `task_deps` link is open.
    Dep,
    /// A Blockers card holds it: a named wait, a parked hold, a refusing rule or a broken fact.
    Blocker,
    /// Its session declared a wait overlord has not released.
    Wait,
    /// Its pull request's checks fail.
    CiFailing,
    /// `merge.auto-merge` keeps its merge for the user: `no`, or `ask` with the slot not yet approved.
    MergeAwaitsUser,
    /// Its merge slot is called: overlord lands it.
    MergeCalled,
    /// Its merge slot's call ran out: its session marks it ready again to requeue it.
    MergeExpired,
    /// Its review asked for changes.
    ReviewChanges,
    /// Its review waits for a pool reviewer.
    ReviewWaiting,
    /// A pool reviewer reviews it now.
    InReview,
    /// Another slot holds its base's call.
    BaseBusy,
    /// Its pull request is attached to its slot and approved (or needs no review): its session marks it ready once its
    /// gate is green.
    MergePreparing,
    /// Ready and approved (or no review needed): the orchestrator calls it in its turn.
    MergeCall,
    /// Its pull request's checks still run.
    CiRunning,
    /// Nothing overlord holds explains it.
    Unknown,
}

/// One ticket's waiting fact: the few words under its status, the sentence its tooltip says, the ticket it waits
/// behind, when one does, and the object of the wait as the watcher's state names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct WaitingOn {
    pub kind: WaitingKind,
    pub text: String,
    pub detail: String,
    /// The slug of the ticket it waits behind, for a link.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub ticket: Option<String>,
    /// The pin's title that the wait quotes: one line of plain text, what a row shows and what names the note.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub note: Option<String>,
    /// The pin's optional Markdown body: drawn as a block under the title, never inlined in a sentence; absent when the
    /// note is a title alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub note_body: Option<String>,
    /// What it waits on in a few words, for the watcher's `waiting_on` (`CI on #7`, `o/r#7 to merge`); empty where the
    /// kind names no object of its own. Never on the wire.
    #[serde(skip)]
    pub object: String,
}

fn fact(kind: WaitingKind, text: String, detail: String, object: String) -> WaitingOn {
    WaitingOn {
        kind,
        text,
        detail,
        ticket: None,
        note: None,
        note_body: None,
        object,
    }
}

/// The one open ticket `slug`'s waiting fact, or none for a closed or unknown ticket.
pub fn waiting_on_one(
    db: &Db,
    key: &str,
    slug: &str,
    now: f64,
) -> Result<Option<WaitingOn>, Error> {
    let tickets = crate::store::tickets::list(db, key)?;
    let Some(t) = tickets
        .iter()
        .find(|t| t.slug == slug && t.closed.is_none())
    else {
        return Ok(None);
    };
    let Some(row) = ticket_rows(db, key)?.remove(slug) else {
        return Ok(None);
    };
    let sessions: Vec<String> = t.session.iter().cloned().collect();
    let (deps, cards) = open_records(db, key)?;
    let facts = Facts {
        tickets: &tickets,
        asking: pending_asks(db, &sessions)?
            .into_iter()
            .map(|a| a.session)
            .collect(),
        questions: ticket_questions(db, key)?,
        live: live_and_carried(db, key)?,
        deps,
        cards,
    };
    waiting_fact_of_ticket(db, key, t, &row, &facts, now).map(Some)
}

/// The row facts a ticket's derivation reads beside its store row.
struct Row {
    pending_brief: bool,
    /// Its newest link's pull request number.
    pr: Option<i64>,
    /// The verdict of that pull request's checks, from its link's (`merge::ci::link_verdict`); `None` while none
    /// was read.
    pr_checks: Option<PrChecks>,
}

/// Every open ticket's [`Row`], by slug.
fn ticket_rows(db: &Db, key: &str) -> Result<HashMap<String, Row>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT s.slug, s.pending_brief IS NOT NULL, p.link_id, p.pr FROM subjects s
           LEFT JOIN task_links p ON p.link_id=(SELECT MAX(l.link_id) FROM task_links l
                                                WHERE l.workspace=s.workspace AND l.slug=s.slug AND l.pr IS NOT NULL)
          WHERE s.workspace=? AND s.closed_ts IS NULL",
    )?;
    let read = stmt
        .query_map([key], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, bool>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, Option<i64>>(3)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut rows = HashMap::new();
    for (slug, pending_brief, link, pr) in read {
        let pr_checks = match link {
            Some(link) => link_verdict(db, key, link)?,
            None => None,
        };
        rows.insert(
            slug,
            Row {
                pending_brief,
                pr,
                pr_checks,
            },
        );
    }
    Ok(rows)
}

/// `merged:https://github.com/o/r/pull/7` reads `o/r#7 to merge`; `live:<sha>` reads `abc1234 to go live`;
/// `node:laptop` reads `node laptop to come back`.
fn wait_words(kind: &str, target: &str) -> String {
    if kind == crate::node::offline::WAIT_KIND {
        return format!("node {target} to come back");
    }
    let what = target
        .strip_prefix("https://github.com/")
        .and_then(|rest| {
            let (repo, n) = rest.split_once("/pull/")?;
            Some(format!("{repo}#{n}"))
        })
        .unwrap_or_else(|| short(target).to_owned());
    match kind {
        "merged" => format!("{what} to merge"),
        "live" => format!("{what} to go live"),
        _ => "the main session's answer".to_owned(),
    }
}

/// The object of a wait on the user (an ask, a pin tied to the ticket).
const USER_ANSWER: &str = "the user's answer";

/// A pin asking the user about a ticket: its title and its optional Markdown body.
type Question = (String, Option<String>);

/// The main session's open notes tied to a ticket, by its slug: a question for the user. A document tied to one is
/// read for the user, never a question.
fn ticket_questions(db: &Db, key: &str) -> Result<HashMap<String, Question>, Error> {
    let mut questions = HashMap::new();
    for pin in Pins::new(db, key).list(false)? {
        if let Some(until) = pin.until.filter(|u| {
            u.kind == UntilKind::Ticket && pin.source.is_none() && pin.kind == PinKind::Note
        }) {
            let body = (!pin.text.is_empty()).then_some(pin.text);
            questions
                .entry(until.reference)
                .or_insert((pin.title, body));
        }
    }
    Ok(questions)
}

/// What the workspace's facts say once per read, shared by every ticket.
struct Facts<'t> {
    /// The workspace's ticket list (`store::tickets::list`): a ticket waited behind is named from it.
    tickets: &'t [Ticket],
    asking: HashSet<String>,
    questions: HashMap<String, Question>,
    live: Vec<Slot>,
    /// Each ticket's oldest open task link.
    deps: HashMap<String, DepRow>,
    /// Each ticket's oldest open Blockers card.
    cards: HashMap<String, BlockerRow>,
}

/// Each ticket's oldest open link and oldest open card, by slug.
type OpenRecords = (HashMap<String, DepRow>, HashMap<String, BlockerRow>);

/// The oldest open link and the oldest open card of every ticket, by slug.
fn open_records(db: &Db, key: &str) -> Result<OpenRecords, Error> {
    let mut deps = HashMap::new();
    for d in open_deps(db, key)? {
        deps.entry(d.slug.clone()).or_insert(d);
    }
    let mut cards = HashMap::new();
    for c in open_cards(db, key)? {
        cards.entry(c.slug.clone()).or_insert(c);
    }
    Ok((deps, cards))
}

/// Every open ticket's waiting fact, by slug. `tickets` is the workspace's ticket list (`store::tickets::list`).
pub fn waiting_on(
    db: &Db,
    key: &str,
    tickets: &[Ticket],
    now: f64,
) -> Result<HashMap<String, WaitingOn>, Error> {
    let open: Vec<&Ticket> = tickets.iter().filter(|t| t.closed.is_none()).collect();
    let sessions: Vec<String> = open
        .iter()
        .filter_map(|t| t.session.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let (deps, cards) = open_records(db, key)?;
    let facts = Facts {
        tickets,
        asking: pending_asks(db, &sessions)?
            .into_iter()
            .map(|a| a.session)
            .collect(),
        questions: ticket_questions(db, key)?,
        live: live_and_carried(db, key)?,
        deps,
        cards,
    };
    let rows = ticket_rows(db, key)?;
    let mut out = HashMap::new();
    for t in open {
        let Some(row) = rows.get(&t.slug) else {
            continue;
        };
        out.insert(
            t.slug.clone(),
            waiting_fact_of_ticket(db, key, t, row, &facts, now)?,
        );
    }
    Ok(out)
}

/// A ticket's name as a row shows it: its id, else its slug.
fn name_of(t: &Ticket) -> &str {
    t.id.as_deref().unwrap_or(&t.slug)
}

/// Ticket `t`'s waiting fact: the first of the facts below that holds, in [`WaitingKind`]'s order.
fn waiting_fact_of_ticket(
    db: &Db,
    key: &str,
    t: &Ticket,
    row: &Row,
    facts: &Facts,
    now: f64,
) -> Result<WaitingOn, Error> {
    let Some(session) = t.session.as_deref() else {
        return Ok(fact(
            WaitingKind::Unassigned,
            "Not given to a session yet".to_owned(),
            "Nobody holds it yet: it waits to be handed to a session.".to_owned(),
            String::new(),
        ));
    };
    if let Some(gone) = session_gone(db, key, session, now)? {
        return Ok(gone);
    }
    if let Some(queued) = queued_fact(db, key, session, t, facts.tickets)? {
        return Ok(queued);
    }
    if row.pending_brief {
        return Ok(fact(
            WaitingKind::Starting,
            "Not started · start prompt pending".to_owned(),
            format!(
                "Its start prompt waits for {session}'s turn to end: overlord sends it once that turn is over."
            ),
            String::new(),
        ));
    }
    if facts.asking.contains(session) {
        return Ok(fact(
            WaitingKind::Ask,
            "Waiting on your answer".to_owned(),
            format!("{session} asked you something: answer its ask."),
            USER_ANSWER.to_owned(),
        ));
    }
    if let Some((title, body)) = facts.questions.get(&t.slug) {
        return Ok(WaitingOn {
            note: Some(title.clone()),
            note_body: body.clone(),
            ..fact(
                WaitingKind::Question,
                "Waiting on you".to_owned(),
                "A pin tied to it waits on you.".to_owned(),
                USER_ANSWER.to_owned(),
            )
        });
    }
    if let Some(dep) = facts.deps.get(&t.slug) {
        return Ok(WaitingOn {
            ticket: Some(dep.on_slug.clone()),
            ..fact(
                WaitingKind::Dep,
                format!("Waits on {}", dep.on_slug),
                dep.reason.clone(),
                format!("{} to finish", dep.on_slug),
            )
        });
    }
    if let Some(card) = facts.cards.get(&t.slug) {
        let text = match (card.kind, Case::parse(&card.name)) {
            (BlockerKind::Wait, Ok(case)) => case.slug(),
            _ => card.kind.as_str().to_owned(),
        };
        return Ok(fact(
            WaitingKind::Blocker,
            text.clone(),
            card.prose.clone(),
            text,
        ));
    }
    let newest = facts
        .live
        .iter()
        .filter(|m| m.slug == t.slug)
        .max_by(|a, b| a.ordered_ts.total_cmp(&b.ordered_ts));
    if let Some(wait) = wait_fact(db, key, t, session, newest)? {
        return Ok(wait);
    }
    if let Some(red) = slot_red_fact(db, key, session, newest)? {
        return Ok(red);
    }
    let pr = row.pr.map(|n| format!("#{n}"));
    let checks = row.pr_checks;
    if let (Some(pr), Some(PrChecks::Fail)) = (&pr, checks) {
        return Ok(fact(
            WaitingKind::CiFailing,
            format!("CI failing · {pr}"),
            format!("Checks fail on {pr}: {session} fixes them."),
            format!("CI fix on {pr}"),
        ));
    }
    // An ordered slot holds no pull request yet: the ticket waits on its own session's work, not on the merge.
    if let Some(m) = newest.filter(|m| m.state != SlotState::Ordered) {
        return merge_fact(db, key, m, facts, now);
    }
    if let (Some(pr), Some(PrChecks::Pending)) = (&pr, checks) {
        return Ok(fact(
            WaitingKind::CiRunning,
            format!("CI running · {pr}"),
            format!("Checks still run on {pr}."),
            format!("CI on {pr}"),
        ));
    }
    Ok(fact(
        WaitingKind::Unknown,
        "Waiting on: unknown".to_owned(),
        format!(
            "Overlord can see no reason it waits: no task ahead of it, no question for you, nothing {session} said it waits for, no checks running and no merge in line. Ask {session} where it stands."
        ),
        String::new(),
    ))
}

/// Ticket `t` queued behind the open ticket its `session` runs first, if it is. A session holds one ticket, but
/// `subject assign`/`reassign` can hand it a second: the oldest open one runs.
fn queued_fact(
    db: &Db,
    key: &str,
    session: &str,
    t: &Ticket,
    tickets: &[Ticket],
) -> Result<Option<WaitingOn>, Error> {
    let mut open = open_of_session(db, key, session)?.into_iter();
    let head = open.next();
    let queued: Vec<String> = open.map(|q| q.slug).collect();
    let (Some(position), Some(head)) = (queued.iter().position(|s| s == &t.slug), head.as_ref())
    else {
        return Ok(None);
    };
    let head_name = tickets
        .iter()
        .find(|h| h.slug == head.slug)
        .map_or(head.slug.as_str(), name_of);
    let place = if queued.len() > 1 {
        format!(", {} of {} in its queue", position + 1, queued.len())
    } else {
        String::new()
    };
    Ok(Some(WaitingOn {
        kind: WaitingKind::Queued,
        text: format!("Queued behind {head_name} · {}", head.title),
        detail: format!("{session} runs {head_name} first: this one starts once it closes{place}."),
        ticket: Some(head.slug.clone()),
        note: None,
        note_body: None,
        object: format!("{head_name} to close"),
    }))
}

/// The waits `session` declared for ticket `t` that overlord has not released, if any. A wait on the merge of the pull
/// request of `newest`, its newest live slot, says less than that slot does, so it is left out.
fn wait_fact(
    db: &Db,
    key: &str,
    t: &Ticket,
    session: &str,
    newest: Option<&Slot>,
) -> Result<Option<WaitingOn>, Error> {
    let own = newest.and_then(|m| {
        m.pr.map(|pr| format!("https://github.com/{}/pull/{pr}", m.repo))
    });
    let waits: Vec<String> = waits_of(db, key, &t.slug)?
        .into_iter()
        .filter(|w| w.released.is_none())
        .filter(|w| {
            !(w.kind == "merged"
                && own
                    .as_ref()
                    .is_some_and(|o| o.eq_ignore_ascii_case(&w.target)))
        })
        .map(|w| wait_words(&w.kind, &w.target))
        .collect();
    let Some(first) = waits.first() else {
        return Ok(None);
    };
    let more = if waits.len() > 1 {
        format!(" +{}", waits.len() - 1)
    } else {
        String::new()
    };
    Ok(Some(fact(
        WaitingKind::Wait,
        format!("Waiting for {first}{more}"),
        format!(
            "{session} declared a wait: overlord wakes it once every fact holds ({}).",
            waits.join(", ")
        ),
        format!("{first}{more}"),
    )))
}

/// The checks that failed on the own head of `newest`, the ticket's newest live slot, while it prepares, is ready or
/// its call expired. A slot whose own head was read red names the failed checks; the verdict of the ticket's pull
/// request's checks (its link's, whatever head GitHub shows) only says that some fail.
fn slot_red_fact(
    db: &Db,
    key: &str,
    session: &str,
    newest: Option<&Slot>,
) -> Result<Option<WaitingOn>, Error> {
    let Some(m) = newest.filter(|m| {
        matches!(
            m.state,
            SlotState::Preparing | SlotState::Ready | SlotState::Expired
        )
    }) else {
        return Ok(None);
    };
    let Some(ci) = slot_ci(db, key, m.slot_no)? else {
        return Ok(None);
    };
    let red = ci.red_on(&m.head_sha);
    if red.is_empty() {
        return Ok(None);
    }
    let slot_pr = m.pr.map_or_else(|| m.label(), |n| format!("#{n}"));
    Ok(Some(fact(
        WaitingKind::CiFailing,
        format!("CI red: {} · {slot_pr}", names(&red)),
        format!(
            "{} failed on {slot_pr}'s head {}: {session} fixes it and pushes; a red head is neither reviewed nor called.",
            names(&red),
            short(&m.head_sha)
        ),
        format!("CI fix on {slot_pr}"),
    )))
}

fn session_gone(db: &Db, key: &str, session: &str, now: f64) -> Result<Option<WaitingOn>, Error> {
    let row = read_session(db, key, session)?;
    let why = match row {
        None => "is gone",
        Some(s) if s.retired_ts.is_some() => "retired",
        Some(s) if s.gone_ts.is_some_and(|g| now - g >= GONE_SECONDS) => "ended",
        Some(_) => return Ok(None),
    };
    Ok(Some(fact(
        WaitingKind::SessionGone,
        format!("Session {session} {why}"),
        format!("{session} {why}: it needs restarting, or handing to another session."),
        String::new(),
    )))
}

/// The slots in their base, then those a merge train carries, then those that landed with one.
fn live_and_carried(db: &Db, key: &str) -> Result<Vec<Slot>, Error> {
    let mut all = live_slots(db, key)?;
    all.extend(crate::merge::train::carried_slot_rows(db, key)?);
    all.extend(landed_slot_rows(db, key)?);
    Ok(all)
}

/// A merge slot's fact: its train (declared or live), what `merge.auto-merge` holds, its call, its review, then its
/// base's other call.
fn merge_fact(
    db: &Db,
    key: &str,
    slot: &Slot,
    facts: &Facts,
    now: f64,
) -> Result<WaitingOn, Error> {
    let pr = match slot.pr {
        Some(pr) => format!("#{pr}"),
        None => slot.label(),
    };
    if let Some(train) = train_fact(db, key, slot, &pr)? {
        return Ok(train);
    }
    if let Some(held) = auto_merge_fact(db, key, slot, &pr)? {
        return Ok(held);
    }
    let session = if slot.session.is_empty() {
        "its session"
    } else {
        slot.session.as_str()
    };
    if let Some(call) = call_fact(slot, &pr, session, now) {
        return Ok(call);
    }
    if let Some(review) = review_fact(db, key, slot, &pr, session, now)? {
        return Ok(review);
    }
    Ok(turn_fact(slot, &pr, session, facts))
}

/// `slot` (its pull request `pr` as named) on a merge train: landed with one, or carried by one, declared or live.
fn train_fact(db: &Db, key: &str, slot: &Slot, pr: &str) -> Result<Option<WaitingOn>, Error> {
    if let Some((train_pr, sha, _)) = landed_member(db, key, &slot.repo, slot.pr.unwrap_or(0))? {
        let train = train_pr.map_or_else(|| "its train".to_owned(), |n| format!("#{n}"));
        return Ok(Some(fact(
            WaitingKind::MergeCall,
            format!("Landed in merge train {train} · {pr}"),
            format!(
                "{pr}'s commits are on {} already, merged with train {train} as {}: its own pull request is \
                 redundant.",
                slot.base,
                short(&sha)
            ),
            format!("merge of train {train}"),
        )));
    }
    let Some(train) = carrying_slot(db, key, slot.slot_no)? else {
        return Ok(None);
    };
    let name = train.label();
    let shown = if train.train_pr.is_some() {
        format!("{name} ({})", train.state.as_str())
    } else {
        name.clone()
    };
    Ok(Some(fact(
        WaitingKind::MergeCall,
        format!("In merge train {shown} · {pr}"),
        if train.state == crate::merge::train::TrainState::Assembling {
            format!(
                "{pr} rides the merge train {} {driver} declared, which has no pull request yet: it is called \
                 on nothing of its own, and merges when the train's pull request does.",
                train.name(),
                driver = train.driver
            )
        } else {
            format!("{pr} rides merge train {name}: it merges when the train does.")
        },
        format!("merge of train {name}"),
    )))
}

/// Ready `slot` held for the user by `merge.auto-merge`: `no`, or `ask` with its call not yet approved.
fn auto_merge_fact(db: &Db, key: &str, slot: &Slot, pr: &str) -> Result<Option<WaitingOn>, Error> {
    let held = match auto_merge(db, key)? {
        AutoMerge::No if slot.state == SlotState::Ready => Some(format!(
            "merge.auto-merge is no: {pr} waits for you to set it to yes or ask."
        )),
        AutoMerge::Ask
            if slot.state == SlotState::Ready && !crate::merge::slots::approved(db, key, slot)? =>
        {
            Some(format!(
                "merge.auto-merge is ask: {pr} waits for your approval of its call (`overlord merge approve --slot {}`).",
                slot.slot_no
            ))
        }
        AutoMerge::Yes | AutoMerge::No | AutoMerge::Ask => None,
    };
    Ok(held.map(|detail| {
        fact(
            WaitingKind::MergeAwaitsUser,
            format!("Merge waits for you · {pr}"),
            detail,
            "merge approval".to_owned(),
        )
    }))
}

/// `slot`'s call: called, overlord lands it; expired, its `session` marks it ready again.
fn call_fact(slot: &Slot, pr: &str, session: &str, now: f64) -> Option<WaitingOn> {
    match slot.state {
        SlotState::Called => {
            let expires = slot.expires_ts.map_or_else(String::new, |e| {
                format!(" within {}m", minutes(e - now).max(0))
            });
            Some(fact(
                WaitingKind::MergeCalled,
                format!("Merge called · {pr}"),
                format!(
                    "Slot {} is called: overlord lands {pr}{expires}{step}.",
                    slot.label(),
                    step = slot
                        .note
                        .as_deref()
                        .map_or_else(String::new, |n| format!(" ({n})"))
                ),
                format!("merge of {pr}"),
            ))
        }
        SlotState::Expired => Some(fact(
            WaitingKind::MergeExpired,
            format!("Merge call expired · {pr}"),
            format!(
                "Slot {}'s call ran out before {pr} merged: {session} marks it ready again to requeue it.",
                slot.label()
            ),
            format!("requeue of {pr}"),
        )),
        _ => None,
    }
}

/// `slot`'s review when it holds the merge: changes asked, or waiting for (or under) a pool reviewer.
fn review_fact(
    db: &Db,
    key: &str,
    slot: &Slot,
    pr: &str,
    session: &str,
    now: f64,
) -> Result<Option<WaitingOn>, Error> {
    let gate = review_gate(db, key, &slot.repo)?;
    match review_state(db, key, slot, gate)? {
        ReviewState::Changes => Ok(Some(fact(
            WaitingKind::ReviewChanges,
            format!("Changes requested · {pr}"),
            format!(
                "The review asked for changes on {pr}'s head: {session} fixes them and asks again."
            ),
            format!("review fixes on {pr}"),
        ))),
        ReviewState::Pending => {
            let request =
                open_merge_request(db, key, &slot.repo, slot.pr.unwrap_or(0), &slot.head_sha)?;
            Ok(Some(match request {
                Some(r) if r.state == RequestState::Assigned => {
                    let who = r.reviewer.unwrap_or_else(|| "a reviewer".to_owned());
                    fact(
                        WaitingKind::InReview,
                        format!("Under review by {who} · {pr}"),
                        format!("{who} reviews {pr} at {}.", short(&slot.head_sha)),
                        format!("review of {pr}"),
                    )
                }
                waiting => {
                    let waited = waiting
                        .as_ref()
                        .map_or(0, |r| crate::reviewer::requests::waited_minutes(r, now));
                    let detail = if waited >= 1 {
                        format!("{pr}'s review has waited {waited} min for a reviewer.")
                    } else {
                        format!("{pr}'s review waits for a free pool reviewer.")
                    };
                    fact(
                        WaitingKind::ReviewWaiting,
                        format!("Waiting for a reviewer · {pr}"),
                        detail,
                        format!("a reviewer for {pr}"),
                    )
                }
            }))
        }
        ReviewState::Approved => Ok(None),
    }
}

/// Approved `slot` waiting its turn: still preparing, behind another slot's call on its base, or ready to be called.
fn turn_fact(slot: &Slot, pr: &str, session: &str, facts: &Facts) -> WaitingOn {
    if slot.state == SlotState::Preparing {
        return fact(
            WaitingKind::MergePreparing,
            format!("Slot {} attached · {pr}", slot.label()),
            format!(
                "{pr} is attached to slot {}: {session} marks it ready once its gate is green.",
                slot.label()
            ),
            format!("gate on {pr}"),
        );
    }
    let holder = facts.live.iter().find(|o| {
        o.state == SlotState::Called
            && o.slug != slot.slug
            && o.repo.eq_ignore_ascii_case(&slot.repo)
            && o.base == slot.base
    });
    if let Some(o) = holder {
        let other = facts
            .tickets
            .iter()
            .find(|t| t.slug == o.slug)
            .map_or(o.slug.as_str(), name_of);
        return WaitingOn {
            kind: WaitingKind::BaseBusy,
            text: format!("Waiting behind a merge on {} · {pr}", slot.base),
            detail: format!(
                "{other} ({}) holds {} {}'s call: {pr} is called once it merges.",
                o.label(),
                slot.repo,
                slot.base
            ),
            ticket: Some(o.slug.clone()),
            note: None,
            note_body: None,
            object: format!("merge base of {pr}"),
        };
    }
    fact(
        WaitingKind::MergeCall,
        format!("Waiting to be called · {pr}"),
        format!(
            "Slot {} is ready: the orchestrator calls it in its turn (`merge_plan`).",
            slot.label()
        ),
        format!("merge call for {pr}"),
    )
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use overlord_core::github::CheckState;
    use overlord_db::testdb;
    use rusqlite::params;

    use super::*;
    use crate::merge::policy::{AUTO_MERGE, ReviewGate};
    use crate::merge::slots::{
        Call, NewOrder, NewVerdict, Size, Slot, Verdict, ask_review, call, order,
        reassign_reviewer_of_pr, record_verdict, slot_of_pr,
    };
    use crate::pins::PinInput;
    use crate::reviewer::requests::assign;
    use crate::store::stored::store_value;
    use crate::store::task_links::link_of_task_pr;
    use crate::store::tickets::list;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use crate::tests::slot_support::{ReadySlot, ready_slot};
    use overlord_core::levels::Level;

    const KEY: &str = "/test/waiting";
    const REPO: &str = "acme/app";
    const SHA: &str = "1111111111111111111111111111111111111111";
    const T0: f64 = 1_800_000_000.0;
    const NOW: f64 = T0 + 600.0;

    fn fresh() -> Db {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
        store_value(&db, KEY, AUTO_MERGE, "yes", T0).unwrap();
        for (name, profile) in [
            ("Ann", "worker"),
            ("Bob", "worker"),
            ("Orch", "orchestrator"),
        ] {
            db.conn()
                .execute(
                    "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES (?1, ?2, ?3, ?4)",
                    params![KEY, name, profile, T0],
                )
                .unwrap();
        }
        db
    }

    /// An open ticket, `at` seconds after T0, held by `session`.
    fn ticket(db: &Db, slug: &str, id: &str, session: Option<&str>, at: f64) {
        db.conn()
            .execute(
                "INSERT INTO subjects (workspace, slug, id, title, session, created_ts) VALUES (?, ?, ?, ?, ?, ?)",
                params![KEY, slug, id, format!("Title of {slug}"), session, T0 + at],
            )
            .unwrap();
    }

    fn set(db: &Db, slug: &str, column: &str, value: &dyn rusqlite::ToSql) {
        db.conn()
            .execute(
                &format!("UPDATE subjects SET {column}=? WHERE workspace=? AND slug=?"),
                params![value, KEY, slug],
            )
            .unwrap();
    }

    /// The checks of `slug`'s pull request `pr` on SHA: one check saying `state`, none when `None`. Its link is the
    /// slot's when one holds it, else one by branch.
    fn checks(db: &Db, slug: &str, pr: i64, state: Option<CheckState>) {
        use crate::store::task_link_checks::record;
        use overlord_core::github::{CheckRead, CiCheck};

        let link = link_of_task_pr(db, KEY, slug, pr)
            .unwrap()
            .unwrap_or_else(|| {
                db.conn()
                    .execute(
                        "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
                     VALUES (?1, ?2, 'o/r', ?3, 'open', 'branch', 0)",
                        params![KEY, slug, pr],
                    )
                    .unwrap();
                db.conn().last_insert_rowid()
            });
        let reads: Vec<CheckRead> = state
            .map(|state| CheckRead {
                check: CiCheck {
                    name: "ci".to_owned(),
                    url: String::new(),
                },
                state,
                queued: false,
                started: None,
                finished: None,
            })
            .into_iter()
            .collect();
        record(db, KEY, link, SHA, &reads, T0).unwrap();
    }

    fn of(db: &Db, slug: &str) -> WaitingOn {
        waiting_on(db, KEY, &list(db, KEY).unwrap(), NOW)
            .unwrap()
            .remove(slug)
            .unwrap()
    }

    /// `slug`, held by Ann, with PR #10 on SHA in a ready slot.
    fn requested(db: &Db, slug: &str) -> Slot {
        ticket(db, slug, "I", Some("Ann"), 0.0);
        ready_slot(
            db,
            KEY,
            &ReadySlot {
                repo: REPO,
                base: "main",
                pr: 10,
                slug,
                session: "Ann",
                head: SHA,
            },
            T0,
        )
    }

    fn approve(db: &Db) {
        reassign_reviewer_of_pr(db, KEY, REPO, 10, Some("Rev"), T0).unwrap();
        record_verdict(
            db,
            KEY,
            &NewVerdict {
                severe: false,
                repo: REPO,
                pr: 10,
                sha: SHA,
                reviewer: "Rev",
                verdict: Verdict::Approved,
                note: "ok",
            },
            T0,
        )
        .unwrap();
    }

    #[test]
    fn a_ticket_no_session_holds_is_unassigned() {
        let db = fresh();
        ticket(&db, "loose", "A", None, 0.0);
        assert_eq!(of(&db, "loose").kind, WaitingKind::Unassigned);
    }

    #[test]
    fn a_ticket_whose_session_retired_or_ended_says_so() {
        let db = fresh();
        ticket(&db, "a", "A", Some("Ann"), 0.0);
        ticket(&db, "b", "B", Some("Bob"), 0.0);
        db.conn()
            .execute(
                "UPDATE sessions SET retired_ts=? WHERE workspace=? AND name='Ann'",
                params![T0, KEY],
            )
            .unwrap();
        db.conn()
            .execute(
                "UPDATE sessions SET gone_ts=? WHERE workspace=? AND name='Bob'",
                params![NOW - GONE_SECONDS, KEY],
            )
            .unwrap();
        let a = of(&db, "a");
        assert_eq!(
            (a.kind, a.text.as_str()),
            (WaitingKind::SessionGone, "Session Ann retired")
        );
        assert_eq!(of(&db, "b").text, "Session Bob ended");
        db.conn()
            .execute(
                "UPDATE sessions SET gone_ts=? WHERE workspace=? AND name='Bob'",
                params![NOW - 1.0, KEY],
            )
            .unwrap();
        assert_ne!(
            of(&db, "b").kind,
            WaitingKind::SessionGone,
            "a home missing for a second is not gone yet"
        );
    }

    #[test]
    fn a_ticket_behind_its_sessions_head_is_queued_behind_it_by_id_and_title() {
        let db = fresh();
        ticket(&db, "tasks-state-chips", "M", Some("Ann"), 0.0);
        ticket(&db, "tasks-row-summary-wrap", "N", Some("Ann"), 10.0);
        ticket(&db, "third", "O", Some("Ann"), 20.0);
        let n = of(&db, "tasks-row-summary-wrap");
        assert_eq!(n.kind, WaitingKind::Queued);
        assert_eq!(n.text, "Queued behind M · Title of tasks-state-chips");
        assert_eq!(n.ticket.as_deref(), Some("tasks-state-chips"));
        assert!(of(&db, "third").detail.contains("2 of 2 in its queue"));
        assert_eq!(
            of(&db, "tasks-state-chips").kind,
            WaitingKind::Unknown,
            "the head itself is not queued"
        );
    }

    #[test]
    fn a_head_whose_start_prompt_waits_is_starting() {
        let db = fresh();
        ticket(&db, "t", "A", Some("Ann"), 0.0);
        set(&db, "t", "pending_brief", &"[t] start");
        assert_eq!(of(&db, "t").kind, WaitingKind::Starting);
    }

    #[test]
    fn a_pending_ask_of_its_session_waits_on_the_users_answer() {
        let db = fresh();
        ticket(&db, "t", "A", Some("Ann"), 0.0);
        db.conn()
            .execute(
                "INSERT INTO asks (session, pid, request, html, created_ts) VALUES ('Ann', 1, 'r', '<form></form>', ?)",
                [T0],
            )
            .unwrap();
        assert_eq!(of(&db, "t").kind, WaitingKind::Ask);
    }

    #[test]
    fn a_main_pin_ending_on_the_ticket_is_a_question_for_the_user() {
        let db = fresh();
        ticket(&db, "t", "A", Some("Ann"), 0.0);
        Pins::new(&db, KEY)
            .add(
                T0,
                &PinInput {
                    title: "Pick the queue library".to_owned(),
                    text: String::new(),
                    links: Vec::new(),
                    cmd: None,
                    level: Level::None,
                    until: Some(crate::pins::Until::Ticket("t".to_owned())),
                    expires_in: None,
                    doc: None,
                },
            )
            .unwrap();
        let q = of(&db, "t");
        assert_eq!(
            (
                q.kind,
                q.text.as_str(),
                q.note.as_deref(),
                q.note_body.as_deref()
            ),
            (
                WaitingKind::Question,
                "Waiting on you",
                Some("Pick the queue library"),
                None
            )
        );
        assert!(!q.detail.contains("Pick the queue library"));
    }

    #[test]
    fn a_pin_with_a_body_waits_with_its_title_and_its_markdown_apart_from_every_sentence() {
        let db = fresh();
        ticket(&db, "t", "A", Some("Ann"), 0.0);
        Pins::new(&db, KEY)
            .add(
                T0,
                &PinInput {
                    title: "Mac VM pool: nearly done".to_owned(),
                    text: "**Left**\n- ✅ PR merged\n- run `just check`".to_owned(),
                    links: Vec::new(),
                    cmd: None,
                    level: Level::None,
                    until: Some(crate::pins::Until::Ticket("t".to_owned())),
                    expires_in: None,
                    doc: None,
                },
            )
            .unwrap();
        let q = of(&db, "t");
        assert_eq!(q.note.as_deref(), Some("Mac VM pool: nearly done"));
        assert_eq!(
            q.note_body.as_deref(),
            Some("**Left**\n- ✅ PR merged\n- run `just check`")
        );
        assert!(!q.text.contains("Mac VM") && !q.detail.contains("Mac VM"));
    }

    #[test]
    fn an_unreleased_wait_names_its_facts_and_a_released_one_does_not_hold() {
        let db = fresh();
        ticket(&db, "t", "A", Some("Ann"), 0.0);
        db.conn()
            .execute(
                "INSERT INTO waits (workspace, slug, session, kind, target, declared_ts)
                 VALUES (?, 't', 'Ann', 'merged', 'https://github.com/o/r/pull/7', ?)",
                params![KEY, T0],
            )
            .unwrap();
        let w = of(&db, "t");
        assert_eq!(
            (w.kind, w.text.as_str()),
            (WaitingKind::Wait, "Waiting for o/r#7 to merge")
        );
        db.conn()
            .execute(
                "UPDATE waits SET released_ts=? WHERE workspace=?",
                params![T0, KEY],
            )
            .unwrap();
        assert_eq!(of(&db, "t").kind, WaitingKind::Unknown);
    }

    #[test]
    fn a_wait_on_a_node_reads_as_the_node_coming_back() {
        let db = fresh();
        ticket(&db, "t", "A", Some("Ann"), 0.0);
        db.conn()
            .execute(
                "INSERT INTO waits (workspace, slug, session, kind, target, declared_ts)
                 VALUES (?, 't', 'Ann', 'node', 'laptop-work-fpwffdbk', ?)",
                params![KEY, T0],
            )
            .unwrap();
        let w = of(&db, "t");
        assert_eq!(
            (w.kind, w.text.as_str()),
            (
                WaitingKind::Wait,
                "Waiting for node laptop-work-fpwffdbk to come back"
            )
        );
    }

    #[test]
    fn a_ticket_whose_pull_request_rides_a_train_says_which_and_one_that_landed_with_it_says_so() {
        let db = fresh();
        let slot = requested(&db, "i");
        // Declared: the train has no pull request to name yet.
        let (train, _) = crate::merge::train::declare_train(
            &db,
            KEY,
            &crate::merge::train::NewTrain {
                repo: REPO,
                base: "main",
                driver: "Bob",
                slots: &[slot.slot_no],
                note: None,
            },
            T0,
        )
        .unwrap();
        let w = of(&db, "i");
        assert_eq!(
            (w.kind, w.text.as_str()),
            (WaitingKind::MergeCall, "In merge train (assembling) · #10")
        );
        assert!(w.detail.contains("Bob declared"), "{}", w.detail);
        // Its train merged and the squash carried its patch: its own pull request is redundant, not waiting.
        db.conn()
            .execute(
                "UPDATE merge_train_member SET landed_sha='abcdef1234', landed_ts=?1 WHERE train_id=?2",
                params![T0, train.id],
            )
            .unwrap();
        db.conn()
            .execute("UPDATE merge_slot SET state='merged' WHERE pr=10", [])
            .unwrap();
        let w = of(&db, "i");
        assert_eq!(w.text, "Landed in merge train its train · #10");
        assert!(w.detail.contains("abcdef1"), "{}", w.detail);
    }

    #[test]
    fn a_wait_on_its_own_pr_gives_way_to_its_live_merge_slot() {
        let db = fresh();
        requested(&db, "i");
        db.conn()
            .execute(
                "INSERT INTO waits (workspace, slug, session, kind, target, declared_ts)
                 VALUES (?, 'i', 'Ann', 'merged', 'https://github.com/acme/app/pull/10', ?)",
                params![KEY, T0],
            )
            .unwrap();
        assert_eq!(of(&db, "i").kind, WaitingKind::ReviewWaiting);
        db.conn()
            .execute(
                "INSERT INTO waits (workspace, slug, session, kind, target, declared_ts)
                 VALUES (?, 'i', 'Ann', 'merged', 'https://github.com/o/r/pull/7', ?)",
                params![KEY, T0],
            )
            .unwrap();
        assert_eq!(
            of(&db, "i").text,
            "Waiting for o/r#7 to merge",
            "another PR's wait still holds"
        );
    }

    #[test]
    fn the_watchers_object_names_the_wait_the_call_and_the_ci_run() {
        let db = fresh();
        ticket(&db, "w", "W", Some("Bob"), 0.0);
        db.conn()
            .execute(
                "INSERT INTO waits (workspace, slug, session, kind, target, declared_ts)
                 VALUES (?, 'w', 'Bob', 'merged', 'https://github.com/o/vigie/pull/2', ?)",
                params![KEY, T0],
            )
            .unwrap();
        let one = waiting_on_one(&db, KEY, "w", NOW).unwrap().unwrap();
        assert_eq!(
            (one.kind, one.object.as_str()),
            (WaitingKind::Wait, "o/vigie#2 to merge")
        );
        assert_eq!(one, of(&db, "w"), "the one ticket's read is the table's");

        requested(&db, "i");
        approve(&db);
        let called = waiting_on_one(&db, KEY, "i", NOW).unwrap().unwrap();
        assert_eq!(
            (called.kind, called.object.as_str()),
            (WaitingKind::MergeCall, "merge call for #10")
        );

        ticket(&db, "c", "C", Some("Orch"), 0.0);
        checks(&db, "c", 7, Some(CheckState::Pending));
        assert_eq!(of(&db, "c").object, "CI on #7");
        assert!(
            serde_json::to_value(of(&db, "c"))
                .unwrap()
                .get("object")
                .is_none(),
            "never on the wire"
        );
        assert_eq!(waiting_on_one(&db, KEY, "missing", NOW).unwrap(), None);
    }

    #[test]
    fn a_task_link_reads_as_a_dep_naming_its_target_and_beats_a_running_check() {
        use crate::store::task_deps::{declare, resolve};

        let db = fresh();
        ticket(&db, "t", "A", Some("Ann"), 0.0);
        ticket(&db, "u", "B", Some("Bob"), 1.0);
        ticket(&db, "v", "C", Some("Orch"), 2.0);
        checks(&db, "t", 7, Some(CheckState::Pending));
        assert_eq!(of(&db, "t").kind, WaitingKind::CiRunning);
        declare(
            &db,
            KEY,
            "t",
            "v",
            "v ships the API t calls",
            "Ann",
            T0 + 5.0,
        )
        .unwrap();
        declare(&db, KEY, "t", "u", "u renames it", "Ann", T0 + 6.0).unwrap();
        let dep = of(&db, "t");
        // The oldest open link wins.
        assert_eq!(dep.kind, WaitingKind::Dep);
        assert_eq!(dep.text, "Waits on v");
        assert_eq!(dep.detail, "v ships the API t calls");
        assert_eq!(dep.ticket.as_deref(), Some("v"));
        assert_eq!(
            waiting_on_one(&db, KEY, "t", NOW).unwrap().unwrap().kind,
            WaitingKind::Dep
        );
        resolve(&db, KEY, "t", "v", "done:v", T0 + 7.0).unwrap();
        assert_eq!(of(&db, "t").ticket.as_deref(), Some("u"));
        resolve(&db, KEY, "t", "u", "done:u", T0 + 8.0).unwrap();
        assert_eq!(of(&db, "t").kind, WaitingKind::CiRunning);
    }

    #[test]
    fn a_blockers_card_reads_as_a_blocker_saying_its_case_or_kind() {
        use crate::store::blockers::{BlockerKind, NewBlocker, clear, raise};

        let db = fresh();
        ticket(&db, "t", "A", Some("Ann"), 0.0);
        let card = |kind, name: &str, prose: &str| {
            raise(
                &db,
                KEY,
                &NewBlocker {
                    slug: "t",
                    kind,
                    name,
                    target: None,
                    prose,
                    detail: None,
                    owner: None,
                    raised_by: "Ann",
                    next_ts: None,
                    every_s: None,
                },
                T0,
            )
            .unwrap()
            .0
        };
        assert_eq!(of(&db, "t").kind, WaitingKind::Unknown);
        let wait = card(BlockerKind::Wait, "node-online", "Waits for laptop.");
        let on = of(&db, "t");
        assert_eq!(
            (on.kind, on.text.as_str(), on.detail.as_str()),
            (
                WaitingKind::Blocker,
                "wait-node-online",
                "Waits for laptop."
            )
        );
        clear(&db, KEY, wait, "overlord", "online", T0 + 1.0).unwrap();
        card(BlockerKind::Parked, "parked", "Parked until Friday.");
        assert_eq!(of(&db, "t").text, "parked");
    }

    #[test]
    fn failing_checks_win_over_the_merge_slot_and_running_ones_only_without_one() {
        let db = fresh();
        ticket(&db, "t", "A", Some("Ann"), 0.0);
        checks(&db, "t", 887, Some(CheckState::Pending));
        assert_eq!(of(&db, "t").text, "CI running · #887");
        checks(&db, "t", 887, Some(CheckState::Pass));
        assert_eq!(
            of(&db, "t").kind,
            WaitingKind::Unknown,
            "a green PR with no merge slot is stale"
        );
        let db = fresh();
        requested(&db, "i");
        checks(&db, "i", 10, Some(CheckState::Fail));
        assert_eq!(of(&db, "i").kind, WaitingKind::CiFailing);
        checks(&db, "i", 10, Some(CheckState::Pending));
        assert_eq!(
            of(&db, "i").kind,
            WaitingKind::ReviewWaiting,
            "the merge slot says more than running checks"
        );
    }

    #[test]
    fn a_slot_waiting_on_a_red_head_says_which_check_failed() {
        use crate::merge::ci::{record_ci, rollup_of};

        let db = fresh();
        let slot = requested(&db, "i");
        assert_eq!(of(&db, "i").kind, WaitingKind::ReviewWaiting);
        let red = rollup_of(&["linux-rust", "linux-web"], &[]);
        record_ci(&db, KEY, slot.slot_no, SHA, &red, T0).unwrap();
        let waiting = of(&db, "i");
        assert_eq!(waiting.kind, WaitingKind::CiFailing);
        assert_eq!(waiting.text, "CI red: linux-rust, linux-web · #10");
        assert_eq!(waiting.object, "CI fix on #10");

        // Read on another head: that is the pull request's head now, red, though the slot has not settled on it yet.
        record_ci(
            &db,
            KEY,
            slot.slot_no,
            "2222222222222222222222222222222222222222",
            &red,
            T0,
        )
        .unwrap();
        let moved = of(&db, "i");
        assert_eq!(
            (moved.kind, moved.text.as_str()),
            (WaitingKind::CiFailing, "CI failing · #10")
        );
        // Green again on the slot's head: the slot is waiting on its review as before.
        record_ci(&db, KEY, slot.slot_no, SHA, &[], T0).unwrap();
        assert_eq!(of(&db, "i").kind, WaitingKind::ReviewWaiting);
    }

    #[test]
    fn a_ready_slot_waits_for_a_reviewer_then_its_review_then_its_call() {
        let db = fresh();
        let m = requested(&db, "i");
        assert_eq!(of(&db, "i").text, "Waiting for a reviewer · #10");
        ask_review(&db, KEY, &m, ReviewGate::Required, T0).unwrap();
        assert_eq!(of(&db, "i").kind, WaitingKind::ReviewWaiting);
        db.conn()
            .execute(
                "INSERT INTO sessions (workspace, name, profile, instance, pane, created_ts) VALUES (?, 'Rev', 'reviewer', '1', 'p9', ?)",
                params![KEY, T0],
            )
            .unwrap();
        assert_eq!(assign(&db, KEY, T0).unwrap().len(), 1);
        assert_eq!(of(&db, "i").text, "Under review by Rev · #10");
        approve(&db);
        assert_eq!(of(&db, "i").text, "Waiting to be called · #10");
    }

    #[test]
    fn an_ordered_slot_is_its_sessions_work_an_attached_one_runs_its_gate_and_an_expired_call_waits_to_requeue()
     {
        let db = fresh();
        ticket(&db, "o", "O", Some("Ann"), 0.0);
        order(
            &db,
            KEY,
            &NewOrder {
                repo: REPO,
                base: "main",
                default_base: "main",
                slug: "o",
                session: "Ann",
                branch: "feat/x",
                areas: &[],
                size: Size::Small,
                eta_minutes: Some(30),
                depends: &[],
                note: None,
            },
            T0,
        )
        .unwrap();
        assert_eq!(
            of(&db, "o").kind,
            WaitingKind::Unknown,
            "an ordered slot holds no pull request: nothing of the merge explains a wait"
        );
        requested(&db, "i");
        approve(&db);
        db.conn()
            .execute("UPDATE merge_slot SET state='preparing' WHERE pr=10", [])
            .unwrap();
        let prep = of(&db, "i");
        assert_eq!(
            (prep.kind, prep.text.as_str()),
            (WaitingKind::MergePreparing, "Slot #2 attached · #10")
        );
        db.conn()
            .execute("UPDATE merge_slot SET state='expired' WHERE pr=10", [])
            .unwrap();
        let expired = of(&db, "i");
        assert_eq!(expired.kind, WaitingKind::MergeExpired);
        assert!(
            expired.detail.contains("Ann marks it ready again"),
            "{}",
            expired.detail
        );
    }

    #[test]
    fn a_review_asking_for_changes_waits_on_its_session() {
        let db = fresh();
        requested(&db, "i");
        reassign_reviewer_of_pr(&db, KEY, REPO, 10, Some("Rev"), T0).unwrap();
        record_verdict(
            &db,
            KEY,
            &NewVerdict {
                severe: false,
                repo: REPO,
                pr: 10,
                sha: SHA,
                reviewer: "Rev",
                verdict: Verdict::Changes,
                note: "fix",
            },
            T0,
        )
        .unwrap();
        assert_eq!(of(&db, "i").kind, WaitingKind::ReviewChanges);
    }

    #[test]
    fn a_called_slot_waits_on_overlords_land_and_the_slots_of_its_base_wait_behind_it() {
        let db = fresh();
        let slot = requested(&db, "i");
        approve(&db);
        call(
            &db,
            KEY,
            &Call {
                slot_no: slot.slot_no,
                caller: "Orch",
                current_head: SHA,
                depends: false,
                ttl_minutes: 45,
            },
            T0,
        )
        .unwrap();
        let i = of(&db, "i");
        assert_eq!(i.kind, WaitingKind::MergeCalled);
        assert!(
            i.detail.contains("overlord lands #10 within 35m"),
            "{}",
            i.detail
        );
        ticket(&db, "mate", "J", Some("Bob"), 5.0);
        ready_slot(
            &db,
            KEY,
            &ReadySlot {
                repo: REPO,
                base: "main",
                pr: 11,
                slug: "mate",
                session: "Bob",
                head: SHA,
            },
            T0,
        );
        reassign_reviewer_of_pr(&db, KEY, REPO, 11, Some("Rev"), T0).unwrap();
        record_verdict(
            &db,
            KEY,
            &NewVerdict {
                severe: false,
                repo: REPO,
                pr: 11,
                sha: SHA,
                reviewer: "Rev",
                verdict: Verdict::Approved,
                note: "ok",
            },
            T0,
        )
        .unwrap();
        let mate = of(&db, "mate");
        assert_eq!(mate.kind, WaitingKind::BaseBusy);
        assert_eq!(mate.ticket.as_deref(), Some("i"));
        assert!(slot_of_pr(&db, KEY, REPO, 11).unwrap().is_some());
    }

    #[test]
    fn auto_merge_no_or_an_unapproved_ask_waits_for_the_user_before_the_call() {
        let db = fresh();
        let slot = requested(&db, "i");
        approve(&db);
        store_value(&db, KEY, AUTO_MERGE, "no", T0).unwrap();
        let held = of(&db, "i");
        assert_eq!(
            (held.kind, held.text.as_str()),
            (WaitingKind::MergeAwaitsUser, "Merge waits for you · #10")
        );
        assert!(
            held.detail.contains("merge.auto-merge is no"),
            "{}",
            held.detail
        );

        store_value(&db, KEY, AUTO_MERGE, "ask", T0).unwrap();
        assert_eq!(of(&db, "i").kind, WaitingKind::MergeAwaitsUser);
        assert!(
            of(&db, "i")
                .detail
                .contains("overlord merge approve --slot")
        );
        crate::merge::slots::approve(&db, KEY, slot.slot_no, T0).unwrap();
        assert_eq!(of(&db, "i").kind, WaitingKind::MergeCall);

        store_value(&db, KEY, AUTO_MERGE, "yes", T0).unwrap();
        assert_eq!(of(&db, "i").kind, WaitingKind::MergeCall);
    }

    #[test]
    fn a_closed_ticket_has_no_fact() {
        let db = fresh();
        ticket(&db, "t", "A", Some("Ann"), 0.0);
        set(&db, "t", "closed_ts", &T0);
        assert!(
            waiting_on(&db, KEY, &list(&db, KEY).unwrap(), NOW)
                .unwrap()
                .is_empty()
        );
    }
}
