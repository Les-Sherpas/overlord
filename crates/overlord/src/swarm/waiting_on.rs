//! What an open ticket waits on, as the Tasks page says it under its status: the first fact overlord holds that keeps
//! it from moving, read from the stores that own each fact (the session's queue, its start prompt, its asks, its
//! dependency links and Blockers cards, its pull request's checks, its merge slot and base). A ticket
//! none of them explains reads `unknown`, so a stale one stands out. Read only: nothing here queues or merges.

use std::collections::{HashMap, HashSet, hash_map::Entry};

use overlord_core::Error;
use overlord_db::Db;
use serde::Serialize;

use crate::idleness::cases::Case;
use crate::idleness::gate::UNDECLARED_STOP;
use crate::idleness::json::{BlockerJson, blocker_card_json};
use crate::merge::ci::{link_verdict, names, slot_ci};
use crate::merge::policy::{AutoMerge, auto_merge};
use crate::merge::slots::{Slot, SlotState, live_slots, minutes};
use crate::merge::train::{carrying_slot, landed_member, landed_slot_rows};
use crate::sha::short;
use crate::store::asks::{HandoffWait, handoff_wait, handoff_waits, pending_asks};
use crate::store::blockers::{self, BlockerKind, BlockerRow, open_all as open_cards};
use crate::store::sessions::{GONE_SECONDS, read_session};
use crate::store::task_deps::{self, DepRow, open_all as open_deps};
use crate::store::task_links::LinkState;
use crate::store::tickets::Ticket;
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
    /// Its pull request conflicts with its base: overlordd told its session to rebase (`merge::rebase_needed`).
    RebaseNeeded,
    /// It waits on another task (`subject_depend`): a `task_deps` link is open.
    Dep,
    /// A Blockers card holds it: a named wait, a parked hold, a refusing rule or a broken fact.
    Blocker,
    /// Its pull request's checks fail.
    CiFailing,
    /// `merge.auto-merge` keeps its merge for the user: `no`, or `ask` with the slot not yet approved.
    MergeAwaitsUser,
    /// Its merge slot is called: overlord lands it.
    MergeCalled,
    /// Its merge slot's call ran out: its session marks it ready again to requeue it.
    MergeExpired,
    /// Another slot holds it back: that slot holds its base's call, or its session named that slot in its `depends`
    /// and it has not merged.
    BaseBusy,
    /// Its pull request is attached; it has yet to pass all ready gates.
    MergePreparing,
    /// Its slot lacks a passing review on its current target. Only the holder can act; no declared wait.
    MergeNeedsReview,
    /// Ready: the orchestrator calls it in its turn.
    MergeCall,
    /// Its pull request's checks still run.
    CiRunning,
    /// Nothing overlord holds explains it.
    Unknown,
}

/// One ticket's waiting fact: the few words under its status, the sentence its tooltip says, the ticket it waits
/// behind, when one does, and the Blockers card that holds it, when one does.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct WaitingOn {
    pub kind: WaitingKind,
    pub text: String,
    pub detail: String,
    /// The slug of the ticket it waits behind, for a link.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub ticket: Option<String>,
    /// The Blockers card that holds it, as the Blockers list shows it (its kind, its close condition, its probe); only
    /// on a `blocker` fact.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pub card: Option<Box<BlockerJson>>,
}

fn fact(kind: WaitingKind, text: String, detail: String) -> WaitingOn {
    WaitingOn {
        kind,
        text,
        detail,
        ticket: None,
        card: None,
    }
}

/// The one open ticket `slug`'s waiting fact, or none for a closed or unknown ticket.
pub fn waiting_on_one(
    db: &Db,
    key: &str,
    slug: &str,
    now: f64,
) -> Result<Option<WaitingOn>, Error> {
    read_waiting_on_one(db, key, slug, now, |_| true)
}

/// Whether review is actionable apart from the stop card the gate itself would clear.
pub(crate) fn needs_review_for_gate(
    db: &Db,
    key: &str,
    slug: &str,
    now: f64,
) -> Result<bool, Error> {
    Ok(read_waiting_on_one(db, key, slug, now, |card| {
        !(card.kind == BlockerKind::BrokenAgent && card.name == UNDECLARED_STOP)
    })?
    .is_some_and(|waiting| waiting.kind == WaitingKind::MergeNeedsReview))
}

fn read_waiting_on_one(
    db: &Db,
    key: &str,
    slug: &str,
    now: f64,
    show_card: impl FnMut(&BlockerRow) -> bool,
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
    let sessions = t.session.as_slice();
    let deps = task_deps::open_of(db, key, slug)?
        .into_iter()
        .take(1)
        .map(|dep| (slug.to_owned(), dep))
        .collect();
    let cards = blockers::open_of(db, key, slug)?
        .into_iter()
        .find(show_card)
        .into_iter()
        .map(|card| (slug.to_owned(), card))
        .collect();
    let facts = Facts {
        tickets: &tickets,
        queues: SessionQueues::read(
            db,
            key,
            tickets.iter().filter(|q| q.session == t.session),
            now,
        )?,
        asking: pending_asks(db, sessions)?
            .into_iter()
            .filter(|a| !a.is_linked_handoff())
            .map(|a| a.session)
            .collect(),
        live: live_and_carried(db, key)?,
        deps,
        cards,
    };
    waiting_fact_of_ticket(db, key, t, &row, &facts, handoff_wait(db, key, slug)?, now).map(Some)
}

/// The row facts a ticket's derivation reads beside its store row.
struct Row {
    pending_brief: bool,
    /// Its newest link still to land's pull request number ([`LinkState::is_left`]): a pull request closed without
    /// merging, or merged, no longer keeps the ticket waiting on its checks.
    pr: Option<i64>,
    /// The verdict of that pull request's checks, from its link's (`merge::ci::link_verdict`); `None` while none
    /// was read.
    pr_checks: Option<PrChecks>,
}

/// Every open ticket's [`Row`], by slug. Its pull request is its newest link with a number that is still to land
/// (pending or open, [`LinkState::is_left`]).
fn ticket_rows(db: &Db, key: &str) -> Result<HashMap<String, Row>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT s.slug, s.pending_brief IS NOT NULL, p.link_id, p.pr FROM subjects s
           LEFT JOIN task_links p ON p.link_id=(SELECT MAX(l.link_id) FROM task_links l
                                                WHERE l.workspace=s.workspace AND l.slug=s.slug AND l.pr IS NOT NULL
                                                  AND l.state IN (?2, ?3))
          WHERE s.workspace=?1 AND s.closed_ts IS NULL",
    )?;
    let read = stmt
        .query_map(
            rusqlite::params![key, LinkState::Pending.as_str(), LinkState::Open.as_str()],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, bool>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                ))
            },
        )?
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

/// What the workspace's facts say once per read, shared by every ticket.
struct Facts<'t> {
    /// The ticket on another session's active merge call is named from the full snapshot.
    tickets: &'t [Ticket],
    queues: SessionQueues<'t>,
    asking: HashSet<String>,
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
    let (deps, cards) = open_records(db, key)?;
    let queues = SessionQueues::read(db, key, tickets.iter(), now)?;
    let sessions: Vec<String> = queues.sessions.keys().map(|&s| s.to_owned()).collect();
    let facts = Facts {
        tickets,
        queues,
        asking: pending_asks(db, &sessions)?
            .into_iter()
            .filter(|a| !a.is_linked_handoff())
            .map(|a| a.session)
            .collect(),
        live: live_and_carried(db, key)?,
        deps,
        cards,
    };
    let main_questions = handoff_waits(db, key)?;
    let rows = ticket_rows(db, key)?;
    let mut out = HashMap::new();
    for t in tickets.iter().filter(|t| t.closed.is_none()) {
        let Some(row) = rows.get(&t.slug) else {
            continue;
        };
        out.insert(
            t.slug.clone(),
            waiting_fact_of_ticket(
                db,
                key,
                t,
                row,
                &facts,
                main_questions.get(&t.slug).copied(),
                now,
            )?,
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
    handoff: Option<HandoffWait>,
    now: f64,
) -> Result<WaitingOn, Error> {
    let Some(session) = t.session.as_deref() else {
        return Ok(fact(
            WaitingKind::Unassigned,
            "Not given to a session yet".to_owned(),
            "Nobody holds it yet: it waits to be handed to a session.".to_owned(),
        ));
    };
    if let Some(wait) = facts.queues.waiting(t, session) {
        return Ok(wait);
    }
    if row.pending_brief {
        return Ok(fact(
            WaitingKind::Starting,
            "Not started · start prompt pending".to_owned(),
            format!(
                "Its start prompt waits for {session}'s turn to end: overlord sends it once that turn is over."
            ),
        ));
    }
    if facts.asking.contains(session) {
        return Ok(fact(
            WaitingKind::Ask,
            "Waiting on your answer".to_owned(),
            format!("{session} asked you something: answer its ask."),
        ));
    }
    if let Some(wait) = handoff {
        let (text, detail) = match wait {
            HandoffWait::Answer => (
                "Waiting on your answer",
                "The main session asked a question for this ticket.",
            ),
            HandoffWait::Dispatch => (
                "Delivering your answer",
                "Overlord is delivering the main session's linked answer and waking this ticket's holder.",
            ),
        };
        return Ok(fact(WaitingKind::Ask, text.to_owned(), detail.to_owned()));
    }
    let newest = facts
        .live
        .iter()
        .filter(|m| m.slug == t.slug)
        .max_by(|a, b| a.ordered_ts.total_cmp(&b.ordered_ts));
    if let Some(m) = newest
        && let Some(files) = crate::merge::rebase_needed::logged_on_head(db, m)?
    {
        let files = if files.is_empty() {
            "files unknown".to_owned()
        } else {
            files.join(", ")
        };
        return Ok(fact(
            WaitingKind::RebaseNeeded,
            format!("Rebase needed: {files}"),
            format!(
                "{} conflicts with {}: {session} was told to rebase it onto origin/{}.",
                m.name(),
                m.base,
                m.base
            ),
        ));
    }
    if let Some(dep) = facts.deps.get(&t.slug) {
        return Ok(WaitingOn {
            ticket: Some(dep.on_slug.clone()),
            ..fact(
                WaitingKind::Dep,
                format!("Waits on {}", dep.on_slug),
                dep.reason.clone(),
            )
        });
    }
    if let Some(card) = facts.cards.get(&t.slug) {
        let text = match (card.kind, Case::parse(&card.name)) {
            (BlockerKind::Wait, Ok(case)) => case.slug(),
            _ => card.kind.as_str().to_owned(),
        };
        return Ok(WaitingOn {
            card: Some(Box::new(blocker_card_json(db, key, card.clone(), now)?)),
            ..fact(WaitingKind::Blocker, text, card.prose.clone())
        });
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
        ));
    }
    Ok(fact(
        WaitingKind::Unknown,
        "Waiting on: unknown".to_owned(),
        format!(
            "Overlord can see no reason it waits: no task ahead of it, no question for you, nothing {session} said it waits for, no checks running and no merge in line. Ask {session} where it stands."
        ),
    ))
}

struct SessionQueue<'t> {
    head: &'t Ticket,
    waiting: usize,
    gone: Option<&'static str>,
}

#[derive(Default)]
struct SessionQueues<'t> {
    sessions: HashMap<&'t str, SessionQueue<'t>>,
    positions: HashMap<&'t str, usize>,
}

impl<'t> SessionQueues<'t> {
    /// Consume the store's `created_ts, slug` order; `Ticket::created` has already lost subsecond precision.
    fn read(
        db: &Db,
        key: &str,
        tickets: impl Iterator<Item = &'t Ticket>,
        now: f64,
    ) -> Result<Self, Error> {
        let mut queues = Self::default();
        for t in tickets.filter(|t| t.closed.is_none()) {
            let Some(session) = t.session.as_deref() else {
                continue;
            };
            match queues.sessions.entry(session) {
                Entry::Vacant(entry) => {
                    entry.insert(SessionQueue {
                        head: t,
                        waiting: 0,
                        gone: session_gone_reason(db, key, session, now)?,
                    });
                }
                Entry::Occupied(mut entry) => {
                    let queue = entry.get_mut();
                    queue.waiting += 1;
                    queues.positions.insert(t.slug.as_str(), queue.waiting);
                }
            }
        }
        Ok(queues)
    }

    fn waiting(&self, t: &Ticket, session: &str) -> Option<WaitingOn> {
        let queue = self.sessions.get(session)?;
        if let Some(why) = queue.gone {
            return Some(fact(
                WaitingKind::SessionGone,
                format!("Session {session} {why}"),
                format!("{session} {why}: it needs restarting, or handing to another session."),
            ));
        }
        let position = self.positions.get(t.slug.as_str())?;
        let head = queue.head;
        let head_name = name_of(head);
        let place = if queue.waiting > 1 {
            format!(", {position} of {} in its queue", queue.waiting)
        } else {
            String::new()
        };
        Some(WaitingOn {
            kind: WaitingKind::Queued,
            text: format!("Queued behind {head_name} · {}", head.title),
            detail: format!(
                "{session} runs {head_name} first: this one starts once it closes{place}."
            ),
            ticket: Some(head.slug.clone()),
            card: None,
        })
    }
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
            "{} failed on {slot_pr}'s head {}: {session} fixes it and pushes; a red head is neither marked ready nor called.",
            names(&red),
            short(&m.head_sha)
        ),
    )))
}

fn session_gone_reason(
    db: &Db,
    key: &str,
    session: &str,
    now: f64,
) -> Result<Option<&'static str>, Error> {
    Ok(match read_session(db, key, session)? {
        None => Some("is gone"),
        Some(s) if s.retired_ts.is_some() => Some("retired"),
        Some(s) if s.gone_ts.is_some_and(|g| now - g >= GONE_SECONDS) => Some("ended"),
        Some(_) => None,
    })
}

/// The slots in their base, then those a merge train carries, then those that landed with one.
fn live_and_carried(db: &Db, key: &str) -> Result<Vec<Slot>, Error> {
    let mut all = live_slots(db, key)?;
    all.extend(crate::merge::train::carried_slot_rows(db, key)?);
    all.extend(landed_slot_rows(db, key)?);
    Ok(all)
}

/// A merge slot's fact: its train (declared or live), what `merge.auto-merge` holds, its call, then its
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
    // A ready slot a dependency holds back is never called: say which slot, and why it has not merged.
    if slot.state == SlotState::Ready
        && let Some(hold) = crate::merge::slots::depends_hold(db, key, slot, &facts.live, now)?
    {
        // Waiting for our own older slot to merge cannot cover its owner's pending review.
        if let Some(dep) = facts.live.iter().find(|dep| {
            dep.slot_no == hold.slot
                && dep.slug == slot.slug
                && dep.session == slot.session
                && dep.ordered_ts < slot.ordered_ts
        }) && let Some(reason) = crate::merge::slots::review_missing(db, key, dep)?
            && slot_ci(db, key, dep.slot_no)?.is_none_or(|ci| ci.red_on(&dep.head_sha).is_empty())
        {
            let dep_pr = dep.pr.map_or_else(|| dep.label(), |n| format!("#{n}"));
            return Ok(review_fact(dep, &dep_pr, session, &reason));
        }
        return Ok(WaitingOn {
            ticket: Some(hold.slug),
            ..fact(
                WaitingKind::BaseBusy,
                format!("Waiting on slot #{} · {pr}", hold.slot),
                format!("{pr} {}.", hold.line),
            )
        });
    }
    if let Some(reason) = crate::merge::slots::review_missing(db, key, slot)? {
        return Ok(review_fact(slot, &pr, session, &reason));
    }
    Ok(turn_fact(slot, &pr, facts))
}

fn review_fact(slot: &Slot, pr: &str, session: &str, reason: &str) -> WaitingOn {
    fact(
        WaitingKind::MergeNeedsReview,
        format!("Needs review · {pr}"),
        format!(
            "{pr}, slot {}: {reason}. {session} acts on it.",
            slot.label()
        ),
    )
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
    )))
}

/// Ready `slot` held for the user by `merge.auto-merge`: `no`, or `ask` (also `deploys-ask` on a repository
/// `merge.deploys` lists) with its call not yet approved.
fn auto_merge_fact(db: &Db, key: &str, slot: &Slot, pr: &str) -> Result<Option<WaitingOn>, Error> {
    let mode = auto_merge(db, key)?;
    let held = match mode.for_repo(db, key, &slot.repo)? {
        AutoMerge::No if slot.state == SlotState::Ready => Some(format!(
            "merge.auto-merge is no: {pr} waits for you to set it to yes or ask."
        )),
        AutoMerge::Ask
            if slot.state == SlotState::Ready && !crate::merge::slots::approved(db, key, slot)? =>
        {
            Some(format!(
                "{}: {pr} waits for your approval of its call (`overlord merge approve --slot {}`).",
                mode.asks_because(),
                slot.slot_no
            ))
        }
        AutoMerge::Yes | AutoMerge::No | AutoMerge::Ask | AutoMerge::DeploysAsk => None,
    };
    Ok(held.map(|detail| {
        fact(
            WaitingKind::MergeAwaitsUser,
            format!("Merge waits for you · {pr}"),
            detail,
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
            ))
        }
        SlotState::Expired => Some(fact(
            WaitingKind::MergeExpired,
            format!("Merge call expired · {pr}"),
            format!(
                "Slot {}'s call ran out before {pr} merged: {session} marks it ready again to requeue it.",
                slot.label()
            ),
        )),
        _ => None,
    }
}

/// `slot` waiting its turn: still preparing, behind another slot's call on its base, or ready to be called.
fn turn_fact(slot: &Slot, pr: &str, facts: &Facts) -> WaitingOn {
    if slot.state == SlotState::Preparing {
        return fact(
            WaitingKind::MergePreparing,
            format!("Slot {} attached · {pr}", slot.label()),
            format!(
                "{pr} is attached to slot {}: it is ready once the owner records a clean review on its exact head \
                 with `merge_review` and every check is green.",
                slot.label()
            ),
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
            card: None,
        };
    }
    fact(
        WaitingKind::MergeCall,
        format!("Waiting to be called · {pr}"),
        format!(
            "Slot {} is ready: the orchestrator calls it in its turn (`merge_plan`).",
            slot.label()
        ),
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
    use crate::merge::policy::AUTO_MERGE;
    use crate::merge::slots::{Call, NewOrder, Size, Slot, call, order, slot_of_pr};
    use crate::store::blockers::NewBlocker;
    use crate::store::stored::store_value;
    use crate::store::task_links::link_of_task_pr;
    use crate::store::tickets::list;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use crate::tests::slot_support::{ReadySlot, ready_slot};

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

    #[test]
    fn both_waiting_readers_show_a_main_question_only_on_its_linked_ticket() {
        use crate::lenses::questions::{Question, QuestionKind};
        use crate::store::asks::{
            AskState, HandoffWake, ask_of, claim_user_answer, finish_handoff_dispatch,
            handoff_answer_sent, raise_handoff_question, withdraw_question,
        };

        let db = fresh();
        ticket(&db, "waiting", "A", Some("Ann"), 1.0);
        ticket(&db, "unrelated", "B", Some("Bob"), 1.0);
        ticket(&db, "main-work", "C", Some("Lead"), 1.0);
        let question = Question {
            id: "result".to_owned(),
            title: "Did the synthetic check pass?".to_owned(),
            context: Vec::new(),
            recommendation: None,
            kind: QuestionKind::Done {
                command: "Report the result".to_owned(),
            },
        };
        raise_handoff_question(&db, KEY, "Lead", &question, None, "waiting", T0 + 1.0).unwrap();
        let read = || waiting_on_one(&db, KEY, "waiting", NOW).unwrap().unwrap();
        assert_eq!(of(&db, "waiting"), read());
        assert_eq!(read().kind, WaitingKind::Ask);
        assert_eq!(of(&db, "unrelated").kind, WaitingKind::Unknown);
        assert_eq!(of(&db, "main-work").kind, WaitingKind::Unknown);

        assert!(withdraw_question(&db, "Lead", &question.id, T0 + 2.0).unwrap());
        assert_eq!(of(&db, "waiting"), read());
        assert_eq!(read().kind, WaitingKind::Unknown);

        let id =
            raise_handoff_question(&db, KEY, "Lead", &question, None, "waiting", T0 + 3.0).unwrap();
        let ask = ask_of(&db, id).unwrap().unwrap();
        claim_user_answer(&db, &ask, AskState::Cancelled, None, "user", T0 + 4.0).unwrap();
        assert_eq!(of(&db, "waiting"), read());
        assert_eq!(read().text, "Delivering your answer");
        assert!(handoff_answer_sent(&db, id, T0 + 5.0).unwrap());
        finish_handoff_dispatch(&db, id, HandoffWake::Accepted, T0 + 6.0).unwrap();
        assert_eq!(of(&db, "waiting"), read());
        assert_eq!(read().kind, WaitingKind::Unknown);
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
        ticket(&db, "third", "O", Some("Ann"), 0.25);
        ticket(&db, "tasks-row-summary-wrap", "N", Some("Ann"), 0.25);
        ticket(&db, "tasks-state-chips", "M", Some("Ann"), 0.0);
        ticket(&db, "bob-first", "B", Some("Bob"), 0.0);
        ticket(&db, "bob-second", "C", Some("Bob"), 0.25);
        ticket(&db, "closed", "D", Some("Ann"), -1.0);
        set(&db, "closed", "closed_ts", &T0);

        let n = of(&db, "tasks-row-summary-wrap");
        assert_eq!(n.kind, WaitingKind::Queued);
        assert_eq!(n.text, "Queued behind M · Title of tasks-state-chips");
        assert_eq!(n.ticket.as_deref(), Some("tasks-state-chips"));
        assert_eq!(
            n.detail,
            "Ann runs M first: this one starts once it closes, 1 of 2 in its queue."
        );
        assert!(of(&db, "third").detail.contains("2 of 2 in its queue"));
        assert_eq!(
            waiting_on_one(&db, KEY, "tasks-row-summary-wrap", NOW).unwrap(),
            Some(n)
        );
        assert_eq!(of(&db, "bob-second").ticket.as_deref(), Some("bob-first"));

        set(&db, "tasks-state-chips", "closed_ts", &T0);
        set(&db, "tasks-row-summary-wrap", "id", &Option::<String>::None);
        assert_eq!(of(&db, "tasks-row-summary-wrap").kind, WaitingKind::Unknown);
        let promoted = of(&db, "third");
        assert_eq!(
            promoted.text,
            "Queued behind tasks-row-summary-wrap · Title of tasks-row-summary-wrap"
        );
        assert_eq!(
            promoted.detail,
            "Ann runs tasks-row-summary-wrap first: this one starts once it closes."
        );
        assert_eq!(
            waiting_on_one(&db, KEY, "third", NOW).unwrap(),
            Some(promoted)
        );
        assert_eq!(
            waiting_on_one(&db, KEY, "tasks-state-chips", NOW).unwrap(),
            None
        );

        db.conn()
            .execute(
                "UPDATE sessions SET retired_ts=? WHERE workspace=? AND name='Ann'",
                params![T0, KEY],
            )
            .unwrap();
        let retired = of(&db, "third");
        assert_eq!(retired.kind, WaitingKind::SessionGone);
        assert_eq!(
            waiting_on_one(&db, KEY, "third", NOW).unwrap(),
            Some(retired)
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
    fn one_tickets_read_matches_the_tables_for_a_wait_a_call_and_a_ci_run() {
        let db = fresh();
        ticket(&db, "w", "W", Some("Bob"), 0.0);
        crate::store::blockers::raise(
            &db,
            KEY,
            &NewBlocker {
                slug: "w",
                kind: BlockerKind::Wait,
                name: "outside-pr-merged",
                target: Some("https://github.com/o/vigie/pull/2"),
                prose: "Waits for o/vigie#2 to merge",
                detail: None,
                owner: None,
                raised_by: "Bob",
                next_ts: None,
                every_s: None,
            },
            T0,
        )
        .unwrap();
        let one = waiting_on_one(&db, KEY, "w", NOW).unwrap().unwrap();
        assert_eq!(
            (one.kind, one.text.as_str()),
            (WaitingKind::Blocker, "wait-outside-pr-merged")
        );
        assert_eq!(one, of(&db, "w"), "the one ticket's read is the table's");

        requested(&db, "i");
        let called = waiting_on_one(&db, KEY, "i", NOW).unwrap().unwrap();
        assert_eq!(called.kind, WaitingKind::MergeCall);
        assert_eq!(called, of(&db, "i"));

        ticket(&db, "c", "C", Some("Orch"), 0.0);
        checks(&db, "c", 7, Some(CheckState::Pending));
        assert_eq!(
            waiting_on_one(&db, KEY, "c", NOW).unwrap().unwrap(),
            of(&db, "c")
        );
        assert_eq!(of(&db, "c").text, "CI running · #7");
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
            WaitingKind::MergeCall,
            "the merge slot says more than running checks"
        );
    }

    #[test]
    fn a_pull_request_closed_without_merging_keeps_no_ticket_waiting_on_its_checks() {
        let db = fresh();
        ticket(&db, "t", "A", Some("Ann"), 0.0);
        checks(&db, "t", 6352, Some(CheckState::Pending));
        assert_eq!(of(&db, "t").text, "CI running · #6352");
        db.conn()
            .execute(
                "UPDATE task_links SET state='closed' WHERE workspace=? AND slug='t' AND pr=6352",
                params![KEY],
            )
            .unwrap();
        assert_eq!(
            of(&db, "t").kind,
            WaitingKind::Unknown,
            "a superseded pull request's never-run checks are no wait"
        );
        checks(&db, "t", 6353, Some(CheckState::Pending));
        assert_eq!(
            of(&db, "t").text,
            "CI running · #6353",
            "the open pull request beside it still waits on its checks"
        );
    }

    #[test]
    fn a_slot_waiting_on_a_red_head_says_which_check_failed() {
        use crate::merge::ci::{record_ci, rollup_of};

        let db = fresh();
        let slot = requested(&db, "i");
        assert_eq!(of(&db, "i").kind, WaitingKind::MergeCall);
        let red = rollup_of(&["linux-rust", "linux-web"], &[]);
        record_ci(&db, KEY, slot.slot_no, SHA, &red, T0).unwrap();
        let waiting = of(&db, "i");
        assert_eq!(waiting.kind, WaitingKind::CiFailing);
        assert_eq!(waiting.text, "CI red: linux-rust, linux-web · #10");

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
        // Green again on the slot's head: the slot waits for its call as before.
        record_ci(&db, KEY, slot.slot_no, SHA, &[], T0).unwrap();
        assert_eq!(of(&db, "i").kind, WaitingKind::MergeCall);
    }

    #[test]
    fn a_ready_slot_waits_for_its_call_with_no_review_between() {
        let db = fresh();
        requested(&db, "i");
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
        db.conn()
            .execute("UPDATE merge_slot SET state='preparing' WHERE pr=10", [])
            .unwrap();
        let prep = of(&db, "i");
        assert_eq!(
            (prep.kind, prep.text.as_str()),
            (WaitingKind::MergeNeedsReview, "Needs review · #10")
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
    fn a_green_preparing_slot_missing_an_agent_review_waits_on_its_holder() {
        let db = fresh();
        requested(&db, "i");
        db.conn()
            .execute("UPDATE merge_slot SET state='preparing' WHERE pr=10", [])
            .unwrap();
        let missing = of(&db, "i");
        assert_eq!(
            (missing.kind, missing.text.as_str()),
            (WaitingKind::MergeNeedsReview, "Needs review · #10")
        );
        assert!(
            missing
                .detail
                .contains("no authenticated review on 1111111: use `merge_review_start`"),
            "{}",
            missing.detail
        );
    }

    #[test]
    fn a_later_slot_cannot_hide_its_own_tickets_required_review() {
        let db = fresh();
        let first = requested(&db, "i");
        let later = ready_slot(
            &db,
            KEY,
            &ReadySlot {
                repo: REPO,
                base: "main",
                pr: 11,
                slug: "i",
                session: "Ann",
                head: SHA,
            },
            T0 + 1.0,
        );
        db.conn()
            .execute(
                "UPDATE merge_slot SET state='preparing' WHERE workspace=?1 AND slot_no=?2",
                params![KEY, first.slot_no],
            )
            .unwrap();
        db.conn()
            .execute(
                "UPDATE merge_slot SET depends=?3 WHERE workspace=?1 AND slot_no=?2",
                params![KEY, later.slot_no, format!("[{}]", first.slot_no)],
            )
            .unwrap();

        let wait = of(&db, "i");
        assert_eq!(wait.kind, WaitingKind::MergeNeedsReview);
        assert_eq!(wait.text, "Needs review · #10");
        assert_eq!(waiting_on_one(&db, KEY, "i", NOW).unwrap(), Some(wait));

        db.conn()
            .execute(
                "UPDATE merge_slot SET hold_reason='explicit hold' WHERE workspace=?1 AND slot_no=?2",
                params![KEY, first.slot_no],
            )
            .unwrap();
        assert_eq!(of(&db, "i").kind, WaitingKind::BaseBusy);
    }

    #[test]
    fn a_called_slot_waits_on_overlords_land_and_the_slots_of_its_base_wait_behind_it() {
        use crate::merge::slots::{NewSelfReview, ReviewTool, Update, refresh, test_record_review};

        let db = fresh();
        let slot = requested(&db, "i");
        let request = Call {
            slot_no: slot.slot_no,
            caller: "Orch",
            current_head: SHA,
            depends: false,
            ttl_minutes: 45,
        };
        let refused = call(&db, KEY, &request, T0).unwrap_err();
        assert!(refused.message().contains("no authenticated review"));

        test_record_review(
            &db,
            KEY,
            &slot,
            &NewSelfReview {
                sha: SHA,
                tool: ReviewTool::OmpReview,
                findings: 0,
                summary: "clean",
                session: "Ann",
            },
            T0,
        )
        .unwrap();
        refresh(
            &db,
            KEY,
            slot.slot_no,
            &Update {
                ready: true,
                ..Update::default()
            },
            T0,
        )
        .unwrap();
        call(&db, KEY, &request, T0).unwrap();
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
        let mate = of(&db, "mate");
        assert_eq!(mate.kind, WaitingKind::BaseBusy);
        assert_eq!(mate.ticket.as_deref(), Some("i"));
        assert!(slot_of_pr(&db, KEY, REPO, 11).unwrap().is_some());
    }

    #[test]
    fn auto_merge_no_or_an_unapproved_ask_waits_for_the_user_before_the_call() {
        let db = fresh();
        let slot = requested(&db, "i");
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
