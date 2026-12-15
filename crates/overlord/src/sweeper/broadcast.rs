//! Telling the others what the sweeper resolved: one short message per recipient and pass, batching every note resolved
//! since the last. The recipients are the main session and each working session (one holding a ticket; never an idle
//! spare, a reviewer or the orchestrator) the note concerns.

use std::collections::BTreeSet;
use std::sync::Mutex;

use overlord_core::Error;
use overlord_db::Db;

use crate::notice::{Notice, Notify, tell};
use crate::pins::{PinView, Store, UntilKind};
use crate::profile::Profile;
use crate::store::sessions::{ListOptions, ListScope, list_sessions, main_name};
use crate::store::tickets::ticket_session_of;

/// The most words of a message (rule `quiet`).
pub const WORDS_MAX: usize = 30;

/// The notes `pin` names: its title, body, command, links, end and evidence, lower-cased, to look a session's name or
/// ticket up in.
fn haystack(pin: &PinView) -> String {
    let mut parts = vec![pin.title.clone(), pin.text.clone()];
    parts.extend(pin.cmd.clone());
    parts.extend(pin.links.iter().cloned());
    parts.extend(pin.until.as_ref().map(|u| u.reference.clone()));
    parts.extend(pin.evidence.clone());
    parts.join(" ").to_lowercase()
}

/// The sessions holding the ticket or the pull request `pin` ends on, whether or not it is still open; none for an
/// unassigned ticket.
fn owners(db: &Db, key: &str, pin: &PinView) -> Result<Vec<String>, Error> {
    let Some(until) = &pin.until else {
        return Ok(Vec::new());
    };
    let sql = match until.kind {
        UntilKind::Ticket => {
            return Ok(ticket_session_of(db, key, &until.reference)?
                .into_iter()
                .collect());
        }
        UntilKind::Pr => {
            "SELECT session FROM merge_slot WHERE workspace=?1 AND (repo || '#' || pr)=lower(?2)"
        }
        UntilKind::Todo => return Ok(Vec::new()),
    };
    let mut stmt = db.conn().prepare(sql)?;
    let rows = stmt
        .query_map([key, until.reference.as_str()], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// The working sessions the resolved `pins` concern, by name: a session holding a ticket whose slug or own name the note
/// names, or that holds the ticket or the pull request it ended on.
pub fn concerned(
    db: &Db,
    key: &str,
    now: f64,
    pins: &[PinView],
) -> Result<BTreeSet<String>, Error> {
    let workers = list_sessions(
        db,
        key,
        now,
        ListOptions {
            include_retired: false,
            scope: ListScope::Every,
            include_main: false,
        },
    )?;
    let mut out = BTreeSet::new();
    for pin in pins {
        let text = haystack(pin);
        let owned = owners(db, key, pin)?;
        for w in &workers {
            if w.profile != Some(Profile::Worker) || w.idle {
                continue;
            }
            let named = text.contains(&w.name.to_lowercase())
                || w.open_subjects
                    .split_whitespace()
                    .any(|slug| text.contains(&slug.to_lowercase()));
            if named || owned.contains(&w.name) {
                out.insert(w.name.clone());
            }
        }
    }
    Ok(out)
}

/// `text` cut to at most [`WORDS_MAX`] words, a closing `…` marking the cut.
fn clip_words(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let kept: Vec<&str> = words.iter().take(WORDS_MAX).copied().collect();
    if words.len() <= WORDS_MAX {
        return kept.join(" ");
    }
    format!("{}…", kept.join(" "))
}

/// The one message for `pins`: what was resolved and the evidence, at most [`WORDS_MAX`] words.
pub fn message(pins: &[PinView]) -> String {
    let titles: Vec<String> = pins.iter().map(|p| format!("\"{}\"", p.title)).collect();
    let evidence = pins
        .first()
        .and_then(|p| p.evidence.as_deref())
        .unwrap_or_default();
    clip_words(&format!(
        "Resolved: {}. Evidence: {evidence}",
        titles.join(", ")
    ))
}

/// What a flush did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Told {
    /// The notes told, by id.
    pub pins: Vec<String>,
    /// Who was messaged, by name.
    pub to: Vec<String>,
}

/// Tell the others of every note the sweeper resolved and nobody was told of: the main session of all of them, each
/// concerned working session of its own, one message each. Each note is told once, whether or not a message reached.
pub async fn flush(
    db: &Mutex<Db>,
    key: &str,
    now: f64,
    notify: &dyn Notify,
    sweeper: &str,
) -> Result<Told, Error> {
    let (pins, main, per_session) = {
        let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let pins = Store::new(&db, key).resolved_untold()?;
        if pins.is_empty() {
            return Ok(Told::default());
        }
        let main = main_name(&db, key)?;
        let sessions = concerned(&db, key, now, &pins)?;
        let per_session: Vec<(String, Vec<PinView>)> = sessions
            .into_iter()
            .map(|name| {
                let mine = pins
                    .iter()
                    .filter(|p| {
                        concerned(&db, key, now, std::slice::from_ref(p))
                            .is_ok_and(|names| names.contains(&name))
                    })
                    .cloned()
                    .collect();
                (name, mine)
            })
            .collect();
        (pins, main, per_session)
    };
    let mut to = Vec::new();
    let mut sends = vec![(main.clone(), message(&pins))];
    sends.extend(
        per_session
            .iter()
            .filter(|(name, _)| *name != main)
            .map(|(name, mine)| (name.clone(), message(mine))),
    );
    for (name, text) in sends {
        let notice = Notice {
            tag: "sweeper",
            subject: &text,
            from: sweeper,
            body: "",
        };
        match tell(notify, &name, &notice).await {
            Ok(()) => to.push(name),
            Err(e) => tracing::info!("sweeper {key}: told {name}: {}", e.message()),
        }
    }
    let ids: Vec<String> = pins.iter().map(|p| p.id.clone()).collect();
    {
        let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Store::new(&db, key).mark_told(&ids, now)?;
    }
    Ok(Told { pins: ids, to })
}
