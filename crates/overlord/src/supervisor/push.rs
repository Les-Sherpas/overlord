//! The pushes overlordd sends each pass for whatever
//! [`tickets`] says is due, worded from templates over the same facts: a nudge goes to the ticket's session, a tell to
//! the main session, each a notice from overlord. No model writes a word of them. Each sent push is a
//! `supervisor_pushes` row, which is what makes it not due again; one that fails to send stays due and goes out on the
//! next pass.
//!
//! Light model: the ETA, done and ship templates and the quoted progress note go with their facts (see
//! [`super::tickets`]).

use std::collections::BTreeSet;

use overlord_core::Error;
use overlord_core::state::iso;
use overlord_db::Db;
use serde::Serialize;

use super::tickets::{Due, DueKind, Observed, Ticket, js_round, tickets};
use crate::notice::{Notice, Notify, OVERLORD, tell as tell_session};
use crate::store::sessions::main_name;

/// A push's whole text is one line at most this long.
pub const TEXT_MAX: usize = 300;

/// One push sent, in TS's key order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Push {
    pub at: Option<String>,
    /// The ticket's id; null for a row from before ids.
    pub id: Option<String>,
    pub kind: String,
    pub mark: String,
    pub slug: String,
    pub text: String,
    pub to: String,
}

fn minutes(seconds: Option<i64>) -> i64 {
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "ages in seconds, far below f64's exact range"
    )]
    let s = seconds.unwrap_or(0) as f64;
    js_round(s / 60.0).max(0)
}

/// The text on one line, at most `max` characters (an ellipsis when cut).
fn cut(text: &str, max: usize) -> String {
    let one = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() <= max {
        return one;
    }
    let mut out: String = one.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The pull request and sha READY holds on, as far as overlord knows them.
fn ready_line(m: &Ticket) -> String {
    let sha = m
        .ready
        .as_ref()
        .and_then(|r| r.sha.as_deref())
        .map(|s| s.chars().take(7).collect::<String>());
    [m.pr.as_ref().map(|p| format!("#{}", p.number)), sha]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The ci-red nudge to the session and its escalation to the main session: the failed checks with their pages.
fn ci_red_text(m: &Ticket, name: &str, kind: DueKind) -> String {
    let (head, red, checks) = m.ci_red.as_ref().map_or_else(
        || (String::new(), 0, String::new()),
        |c| {
            (
                c.head.chars().take(7).collect(),
                c.red_s,
                crate::merge::ci::described(&c.checks),
            )
        },
    );
    let pr =
        m.pr.as_ref()
            .map_or_else(String::new, |p| format!(" #{}", p.number));
    if kind == DueKind::CiRed {
        format!(
            "{name}: CI has been red on{pr} {head} for {}m and you are not on it: {checks}. Fix it, push, `merge_update` the \
             slot's head, mark it ready once green; never wait for a review on a red head.",
            minutes(Some(red))
        )
    } else {
        format!(
            "{name}: {} did not act on the CI-red nudge: {checks} red on{pr} {head} for {}m.",
            m.session,
            minutes(Some(red))
        )
    }
}

/// One due push on one ticket, as its template words it; every line starts with the ticket's id and slug.
pub fn push_text(m: &Ticket, kind: DueKind) -> String {
    let name = format!("{} {}", m.id_text(), m.slug);
    match kind {
        DueKind::NudgeIdle if m.all_merged => format!(
            "{name}: idle {}m, every pull request of it merged. Your next step (a release, a check, a follow-up), or \
             `subject_close` once its work is done: overlord never closes it for you.",
            minutes(m.idle_s)
        ),
        DueKind::NudgeIdle => format!(
            "{name}: idle {}m. Your next step, or a new ETA.",
            minutes(m.idle_s)
        ),
        DueKind::Escalate => format!(
            "{name}: {} ignored {} nudges, idle {}m.",
            m.session,
            m.nudges.ignored,
            minutes(m.idle_s)
        ),
        DueKind::Stuck => {
            let ready = ready_line(m);
            let held = m.merge.as_ref().map_or_else(
                || "no ready or called merge slot".to_owned(),
                |t| {
                    if t.note.is_empty() {
                        format!("its merge slot is {}", t.state)
                    } else {
                        format!("its merge slot is {} ({})", t.state, t.note)
                    }
                },
            );
            format!(
                "{name}: READY{}, no progress for {}m: {held}.",
                if ready.is_empty() {
                    String::new()
                } else {
                    format!(" {ready}")
                },
                minutes(m.ready.as_ref().map(|r| r.age_s))
            )
        }
        DueKind::CiRed | DueKind::CiRedEscalate => ci_red_text(m, &name, kind),
        DueKind::Blocked => format!(
            "{name}: {} has waited {}m on your answer. Answer it (your message ends its wait), or clear its wait.",
            m.session,
            minutes(m.main_wait_s)
        ),
    }
}

/// What a send needs.
#[derive(Debug, Clone, Copy)]
pub struct PushDeps<'a> {
    pub db: &'a std::sync::Mutex<Db>,
    pub key: &'a str,
    pub now: f64,
    pub notify: &'a dyn Notify,
    pub observed: &'a Observed,
}

fn lock<'a>(d: &PushDeps<'a>) -> std::sync::MutexGuard<'a, Db> {
    d.db.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What one push records.
struct Record<'a> {
    id: Option<&'a str>,
    kind: &'a str,
    slug: &'a str,
    session: Option<&'a str>,
    mark: &'a str,
    text: String,
}

fn record(d: &PushDeps<'_>, push: Record<'_>, to: &str) -> Result<Push, Error> {
    lock(d).conn().execute(
        "INSERT INTO supervisor_pushes (workspace, kind, slug, session, mark, text, ts)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
        rusqlite::params![
            d.key,
            push.kind,
            push.slug,
            push.session,
            push.mark,
            push.text,
            d.now
        ],
    )?;
    Ok(Push {
        at: iso(Some(d.now)),
        id: push.id.map(str::to_owned),
        kind: push.kind.to_owned(),
        mark: push.mark.to_owned(),
        slug: push.slug.to_owned(),
        text: push.text,
        to: to.to_owned(),
    })
}

/// Tell a ticket's session its nudge: `[<slug>] supervisor nudge: <id> <slug>`, from overlord.
async fn nudge(d: &PushDeps<'_>, m: &Ticket, due: &Due) -> Result<Push, Error> {
    let text = cut(&push_text(m, due.kind), TEXT_MAX);
    let subject = format!("supervisor nudge: {} {}", m.id_text(), m.slug);
    let notice = Notice {
        tag: &m.slug,
        subject: &subject,
        from: OVERLORD,
        body: &text,
    };
    tell_session(d.notify, &m.session, &notice).await?;
    record(
        d,
        Record {
            id: m.id.as_deref(),
            kind: "nudge",
            slug: &m.slug,
            session: Some(&m.session),
            mark: &due.mark,
            text,
        },
        &m.session,
    )
}

/// Tell the main session an escalation or a stuck ticket: `[supervisor] <kind>: <id> <slug>`, from overlord.
async fn tell(d: &PushDeps<'_>, m: &Ticket, due: &Due) -> Result<Push, Error> {
    let main_session = main_name(&lock(d), d.key)?;
    let text = cut(&push_text(m, due.kind), TEXT_MAX);
    let subject = format!("{}: {} {}", due.kind.as_str(), m.id_text(), m.slug);
    let notice = Notice {
        tag: "supervisor",
        subject: &subject,
        from: OVERLORD,
        body: &text,
    };
    tell_session(d.notify, &main_session, &notice).await?;
    record(
        d,
        Record {
            id: m.id.as_deref(),
            kind: due.kind.as_str(),
            slug: &m.slug,
            session: None,
            mark: &due.mark,
            text,
        },
        &main_session,
    )
}

/// Send every push due now, oldest ticket first, and answer what went out. [`tickets`] reads the throttles once, so
/// this pass holds them itself: one nudge per session, and one tell per kind and mark (a session's escalation is due on
/// each of its tickets). A push that fails to send is logged and left unrecorded, so it is still due on the next pass;
/// the others go out regardless.
pub async fn send_due(d: &PushDeps<'_>) -> Result<Vec<Push>, Error> {
    let all = tickets(&lock(d), d.key, d.now, d.observed)?;
    let mut taken: BTreeSet<String> = BTreeSet::new();
    let mut sent = Vec::new();
    for m in &all.tickets {
        for due in &m.due {
            let once = if due.kind.nudging() {
                format!("nudge:{}", m.session)
            } else {
                format!("{}:{}", due.kind.as_str(), due.mark)
            };
            if !taken.insert(once) {
                continue;
            }
            let out = if due.kind.nudging() {
                nudge(d, m, due).await
            } else {
                tell(d, m, due).await
            };
            match out {
                Ok(push) => sent.push(push),
                Err(e) => tracing::info!(
                    "supervisor push {}: {} {} {} not sent: {}",
                    d.key,
                    due.kind.as_str(),
                    m.id_text(),
                    m.slug,
                    e.message()
                ),
            }
        }
    }
    Ok(sent)
}
