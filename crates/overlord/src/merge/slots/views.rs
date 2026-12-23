//! A slot as JSON and as a text line.

use super::rows::{Slot, SlotState};
use super::self_review::{self_review_label, self_review_on};
use crate::merge::facts::head_facts;
use crate::store::tickets::{ticket_id_of, ticket_label};
use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;
use rusqlite::params;
use serde_json::{Value, json};

/// How a ready or called slot's head passed the ready gate without green checks, until its head moves or goes red
/// again: the kind (`ci-override`, `no-ci`) and its detail (the override's reason, `ready_gate::NO_CI`).
fn standing_gate_pass(db: &Db, slot: &Slot) -> Result<Option<(String, String)>, Error> {
    if !matches!(slot.state, SlotState::Ready | SlotState::Called) {
        return Ok(None);
    }
    let last: Option<(String, String)> = db
        .conn()
        .query_row(
            "SELECT kind, detail FROM merge_event WHERE workspace=?1 AND slot_no=?2
               AND kind IN ('ci-override','no-ci','head-moved','ci-red') ORDER BY id DESC LIMIT 1",
            params![slot.workspace, slot.slot_no],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(last.filter(|(kind, _)| kind == "ci-override" || kind == "no-ci"))
}

/// The reason a ready or called slot was marked ready over its CI, until its head moves or goes red again.
fn standing_ci_override(db: &Db, slot: &Slot) -> Result<Option<String>, Error> {
    Ok(standing_gate_pass(db, slot)?
        .filter(|(kind, _)| kind == "ci-override")
        .map(|(_, reason)| reason))
}

/// Whether a ready or called slot's head passed with no check because its repository runs no CI, until it moves.
fn standing_no_ci(db: &Db, slot: &Slot) -> Result<bool, Error> {
    Ok(standing_gate_pass(db, slot)?.is_some_and(|(kind, _)| kind == "no-ci"))
}

/// The checks of the slot's own head that failed at the slot pass's last read, `rust, web`.
fn red_checks_text(db: &Db, slot: &Slot) -> Result<Option<String>, Error> {
    let Some(ci) = crate::merge::ci::slot_ci(db, &slot.workspace, slot.slot_no)? else {
        return Ok(None);
    };
    let red = ci.red_on(&slot.head_sha);
    Ok((!red.is_empty()).then(|| crate::merge::ci::names(&red)))
}

/// A slot as `merge status --json` and the CLI's answers show it.
pub fn slot_json(db: &Db, slot: &Slot, now: f64) -> Result<Value, Error> {
    let train = crate::merge::train::carrying_slot(db, &slot.workspace, slot.slot_no)?;
    let files = slot
        .pr
        .map(|pr| head_facts(db, &slot.workspace, &slot.repo, pr, &slot.head_sha))
        .transpose()?
        .flatten()
        .map(|f| f.files);
    let mut value = json!({
        "slot": slot.slot_no,
        "label": slot.label(),
        "repo": slot.repo,
        "pr": slot.pr,
        "base": slot.base,
        "default_base": slot.default_base,
        "off_default": slot.off_default(),
        "slug": slot.slug,
        "id": ticket_id_of(db, &slot.workspace, &slot.slug)?,
        "session": slot.session,
        "head": slot.head_sha,
        "state": slot.state.as_str(),
        "areas": slot.areas,
        "size": slot.size.as_str(),
        "eta_minutes": slot.eta_minutes,
        "depends": slot.depends,
        "ordered_ts": slot.ordered_ts,
        "called_ts": slot.called_ts,
        "expires_ts": slot.expires_ts,
        "age_seconds": (now - slot.ordered_ts).max(0.0).round(),
        "self_review": self_review_on(db, &slot.workspace, slot)?,
        "note": slot.note,
        "files": files,
        "ci_red": red_checks_text(db, slot)?,
        "migrations": sequenced_text(db, slot)?,
        "rebase_needed": rebase_text(db, slot)?,
        "ci_override": standing_ci_override(db, slot)?,
        "no_ci": standing_no_ci(db, slot)?,
        "hold": slot.hold,
        "carries": match slot.pr {
            Some(pr) => crate::merge::train::carried_prs(db, &slot.workspace, &slot.repo, pr)?,
            None => Vec::new(),
        },
        "carried_by": train.as_ref().and_then(|r| r.train_pr),
        "train": train.as_ref().map(|r| r.id),
        "train_state": train.as_ref().map(|r| r.state.as_str()),
        "train_driver": train.as_ref().map(|r| r.driver.as_str()),
    });
    if let Some(status) = super::super::execution::status_for_slot(db, slot)?
        && let Some(fields) = value.as_object_mut()
    {
        fields.insert("execution_status".to_owned(), json!(status.description()));
        fields.insert(
            "execution".to_owned(),
            serde_json::to_value(status).map_err(Error::internal)?,
        );
    }
    Ok(value)
}

/// What the board says of a slot's sequenced paths on its head: the base changed one since its branch point (the
/// orchestrator renumbers it at its call), and the live slots of its base that change the same one; `None` when neither.
fn sequenced_text(db: &Db, slot: &Slot) -> Result<Option<String>, Error> {
    let mut parts = Vec::new();
    if let Some(c) = crate::merge::sequenced::logged_collision(db, slot)? {
        parts.push(format!("{}: renumbered at its call", c.text(&slot.base)));
    }
    for claim in crate::merge::sequenced::logged_claims(db, slot)? {
        parts.push(format!(
            "`{}` also changed by #{}",
            claim.entry, claim.slot_no
        ));
    }
    Ok((!parts.is_empty()).then(|| parts.join("; ")))
}

/// `rebase needed: <files>` while its session was told its head conflicts with its base; `None` otherwise.
fn rebase_text(db: &Db, slot: &Slot) -> Result<Option<String>, Error> {
    Ok(
        crate::merge::rebase_needed::logged_on_head(db, slot)?.map(|files| {
            if files.is_empty() {
                "rebase needed: files unknown".to_owned()
            } else {
                format!("rebase needed: {}", files.join(", "))
            }
        }),
    )
}

/// `seconds` as the nearest whole minute (rounded, negatives kept), for the lines a session reads.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "whole minutes for a line a session reads"
)]
pub fn minutes(seconds: f64) -> i64 {
    (seconds / 60.0).round() as i64
}

/// One line per slot: `#452 owner/repo#n ready 12m · self-review: omp-review on abc1234, 0 findings · Ann`.
pub fn slot_line(db: &Db, slot: &Slot, now: f64) -> Result<String, Error> {
    let expires = match (slot.state, slot.expires_ts) {
        (SlotState::Called, Some(e)) => format!(" · expires in {}m", minutes(e - now).max(0)),
        _ => String::new(),
    };
    let session = if slot.session.is_empty() {
        "nobody"
    } else {
        &slot.session
    };
    let note = slot
        .note
        .as_deref()
        .map_or_else(String::new, |n| format!(" · {n}"));
    let note = match (red_checks_text(db, slot)?, standing_gate_pass(db, slot)?) {
        (Some(red), _) if !note.contains("CI red") => format!("{note} · CI red: {red}"),
        (_, Some((kind, reason))) if kind == "ci-override" => {
            format!("{note} · CI override: {reason}")
        }
        (_, Some((_, no_ci))) => format!("{note} · {no_ci}"),
        _ => note,
    };
    let note = match sequenced_text(db, slot)? {
        Some(text) => format!("{note} · {text}"),
        None => note,
    };
    let note = match rebase_text(db, slot)? {
        Some(text) => format!("{note} · {text}"),
        None => note,
    };
    let note = match slot.hold.as_deref() {
        Some(reason) => format!("{note} · held: {reason}"),
        None => note,
    };
    let carried = match slot.pr {
        Some(pr) => crate::merge::train::carried_prs(db, &slot.workspace, &slot.repo, pr)?,
        None => Vec::new(),
    };
    let train = if !carried.is_empty() {
        format!(
            " · train carrying {}",
            crate::merge::train::pr_list(&carried)
        )
    } else if let Some(by) = crate::merge::train::carrying_slot(db, &slot.workspace, slot.slot_no)?
    {
        match by.train_pr {
            Some(pr) => format!(" · carried by #{pr}"),
            None => format!(
                " · in merge train (assembling) by {}, id {}",
                by.driver, by.id
            ),
        }
    } else {
        String::new()
    };
    let execution = super::super::execution::status_for_slot(db, slot)?
        .map_or_else(String::new, |status| format!(" · {}", status.description()));
    Ok(format!(
        "{} {} {}m{expires} · self-review: {}{train} · {session} · {}{note}{execution}",
        slot.label(),
        slot.name(),
        minutes(now - slot.ordered_ts).max(0),
        self_review_label(db, &slot.workspace, slot)?,
        ticket_label(db, &slot.workspace, &slot.slug)?
    ))
}
