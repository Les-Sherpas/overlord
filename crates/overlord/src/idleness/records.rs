//! What covers a stop, and who may end a card. A stop is declared when an open ask, task link, wait or parked card,
//! derived wait or (while `subjects.auto-close` is on) merged pull request covers it ([`covered`]); the cards Overlord
//! itself opens for a broken stop
//! ([`open_broken`], [`clear_broken`]) and the spec's "Who clears" table ([`may_clear`]) live here too.

use overlord_core::Error;
use overlord_db::Db;

use crate::store::asks::{pending_asks, pending_handoff};
use crate::store::blockers::{self, BlockerKind, BlockerRow, NewBlocker};
use crate::store::sessions::main_name;
use crate::store::task_deps;
use crate::store::task_links::{LinkRow, LinkState, links_of};
use crate::swarm::waiting_on::{WaitingKind, waiting_on_one};

/// Who ends a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clearer<'a> {
    Overlord,
    User,
    Session(&'a str),
}

/// What records a ticket's stop, source by source: one flag or count per source, the shape the gate reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "one independent flag per record source"
)]
pub struct Covered {
    /// The session has an open ask, or main has an open question for this ticket.
    pub ask: bool,
    /// Open task links the ticket holds.
    pub deps: usize,
    /// Open wait and parked cards.
    pub cards: usize,
    /// `waiting_on` derives a wait Overlord opens a card for itself.
    pub derived: bool,
    /// Every pull request link merged, with at least one.
    pub all_merged: bool,
    /// The workspace's `subjects.auto-close` is on: overlord closes a ticket whose every pull request merged, so
    /// [`Self::all_merged`] records the stop. Off, a merged ticket's session still owes its stop a record
    /// (`subject_close`, or a wait for what comes after the merge).
    pub merge_closes: bool,
}

impl Covered {
    /// Overlord's autoclose ends the ticket: every pull request merged and `subjects.auto-close` on.
    pub fn done_by_merge(&self) -> bool {
        self.all_merged && self.merge_closes
    }

    /// Any source records it: `ask || deps > 0 || cards > 0 || derived || done_by_merge()`.
    pub fn declared(&self) -> bool {
        self.ask || self.deps > 0 || self.cards > 0 || self.derived || self.done_by_merge()
    }
}

/// What records `slug`'s stop. `session` is the holder whose own open ask counts. `derived` is true
/// when `waiting_on` gives `CiRunning`, `MergePreparing`, `MergeCall`, `MergeCalled` or `BaseBusy`; never on
/// `MergeNeedsReview`: a green slot with no clean review on its head and none of overlord's in flight waits on its
/// holder alone.
pub fn covered(
    db: &Db,
    key: &str,
    slug: &str,
    session: Option<&str>,
    now: f64,
) -> Result<Covered, Error> {
    let ask = match session {
        Some(s) => {
            !pending_asks(db, &[s.to_owned()])?.is_empty() || pending_handoff(db, key, slug)?
        }
        None => false,
    };
    let cards = blockers::open_of(db, key, slug)?
        .iter()
        .filter(|c| matches!(c.kind, BlockerKind::Wait | BlockerKind::Parked))
        .count();
    let derived = waiting_on_one(db, key, slug, now)?.is_some_and(|w| {
        matches!(
            w.kind,
            WaitingKind::CiRunning
                | WaitingKind::MergePreparing
                | WaitingKind::MergeCall
                | WaitingKind::MergeCalled
                | WaitingKind::BaseBusy
        )
    });
    let links = links_of(db, key, slug)?;
    let all_merged =
        links.iter().any(|l| l.state == LinkState::Merged) && !links.iter().any(LinkRow::left);
    Ok(Covered {
        ask,
        deps: task_deps::open_of(db, key, slug)?.len(),
        cards,
        derived,
        all_merged,
        merge_closes: crate::config::stored::auto_close(db, key)?,
    })
}

/// Open the broken-infra or broken-agent card `cause` on `slug`, raised by Overlord. Idempotent on
/// `(slug, kind, cause)`: the open card's id comes back.
#[allow(
    clippy::too_many_arguments,
    reason = "the contract the gate, the ladder and the infra cards call (docs/plans/2026-12-17-agent-idleness.md)"
)]
pub fn open_broken(
    db: &Db,
    key: &str,
    slug: &str,
    kind: BlockerKind,
    cause: &str,
    prose: &str,
    detail: Option<&str>,
    now: f64,
) -> Result<i64, Error> {
    if !matches!(kind, BlockerKind::BrokenInfra | BlockerKind::BrokenAgent) {
        return Err(Error::internal(format!(
            "open_broken opens broken-infra and broken-agent cards, not {}",
            kind.as_str()
        )));
    }
    let (id, _) = blockers::raise(
        db,
        key,
        &NewBlocker {
            slug,
            kind,
            name: cause,
            target: None,
            prose,
            detail,
            owner: None,
            raised_by: "overlord",
            next_ts: None,
            every_s: None,
        },
        now,
    )?;
    Ok(id)
}

/// Clear every open broken card `cause` of `slug`, by Overlord. Whether one was open.
pub fn clear_broken(db: &Db, key: &str, slug: &str, cause: &str, now: f64) -> Result<bool, Error> {
    let mut any = false;
    for card in blockers::open_of(db, key, slug)? {
        if matches!(
            card.kind,
            BlockerKind::BrokenInfra | BlockerKind::BrokenAgent
        ) && card.name == cause
        {
            any |= blockers::clear(db, key, card.id, "overlord", "cleared", now)?;
        }
    }
    Ok(any)
}

/// Whether `who` may end `row`: the user and the main session may end any card; Overlord ends what its own proof ends;
/// a wait card also its raiser; a parked card its owner. A rule, broken-infra or broken-agent card is Overlord's and
/// the main session's alone. The refusal names who may.
pub fn may_clear(db: &Db, key: &str, row: &BlockerRow, who: Clearer<'_>) -> Result<(), Error> {
    let name = match who {
        Clearer::User | Clearer::Overlord => return Ok(()),
        Clearer::Session(name) => name,
    };
    if main_name(db, key)? == name {
        return Ok(());
    }
    let allowed = match row.kind {
        BlockerKind::Wait => (row.raised_by == name).then_some(()).ok_or(
            "a wait card is ended by Overlord when its proof ends, by the session that raised it, or by the main session",
        ),
        BlockerKind::Parked => (row.owner.as_deref() == Some(name)).then_some(()).ok_or(
            "a parked card is ended by its owner or by the main session",
        ),
        BlockerKind::Rule => Err("a rule card is ended by the main session"),
        BlockerKind::BrokenInfra => {
            Err("a broken-infra card clears when its fact clears, or by the main session")
        }
        BlockerKind::BrokenAgent => Err(
            "a broken-agent card clears when its session declares what it waits on, or by the main session",
        ),
    };
    allowed.map_err(|why| Error::refused(format!("{name} cannot clear B{}: {why}", row.id)))
}

/// One Blockers entry ended by hand ([`clear_entry`]): its `B<n>`, the ticket it held, and what it said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearedEntry {
    pub id: String,
    pub slug: String,
    pub prose: String,
}

/// End the Blockers entry numbered `id`, a card or a task link (both share the `B<n>` sequence), by hand: `by` is
/// recorded as who ended it and `outcome` as why. Refused when there is no such entry, when `who` may not end it
/// ([`may_clear`] for a card; a link is the user's, Overlord's and the main session's to drop), and when it already
/// ended.
pub fn clear_entry(
    db: &Db,
    key: &str,
    id: i64,
    who: Clearer<'_>,
    by: &str,
    outcome: &str,
    now: f64,
) -> Result<ClearedEntry, Error> {
    if let Some(row) = blockers::get(db, key, id)? {
        may_clear(db, key, &row, who)?;
        if !blockers::clear(db, key, id, by, outcome, now)? {
            return Err(Error::refused(format!("B{id} has already ended")));
        }
        return Ok(ClearedEntry {
            id: format!("B{id}"),
            slug: row.slug,
            prose: row.prose,
        });
    }
    let dep = task_deps::by_card(db, key, id)?
        .ok_or_else(|| Error::NotFound(format!("no blocker B{id} in {key}")))?;
    if let Clearer::Session(name) = who
        && main_name(db, key)? != name
    {
        return Err(Error::refused(format!(
            "{name} cannot clear B{id}: a task link is ended when the task it waits on closes, or by the main session"
        )));
    }
    if !task_deps::clear_card(db, key, id, by, outcome, now)? {
        return Err(Error::refused(format!("B{id} has already ended")));
    }
    Ok(ClearedEntry {
        id: format!("B{id}"),
        prose: format!("Waits on {}: {}", dep.on_slug, dep.reason),
        slug: dep.slug,
    })
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;
    use crate::store::asks::{Ask, add_ask};
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use overlord_db::testdb;
    use rusqlite::params;

    const KEY: &str = "/test/records";
    const T0: f64 = 1_800_000_000.0;

    fn world() -> Db {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
        for name in ["Ann", "Bob"] {
            db.conn()
                .execute(
                    "INSERT INTO sessions (workspace, name, profile, created_ts) VALUES (?, ?, 'worker', ?)",
                    params![KEY, name, T0],
                )
                .unwrap();
        }
        for (slug, session) in [("a", "Ann"), ("b", "Bob")] {
            db.conn()
                .execute(
                    "INSERT INTO subjects (workspace, slug, session, created_ts) VALUES (?, ?, ?, ?)",
                    params![KEY, slug, session, T0],
                )
                .unwrap();
        }
        db
    }

    fn card(
        db: &Db,
        kind: BlockerKind,
        name: &str,
        raised_by: &str,
        owner: Option<&str>,
    ) -> BlockerRow {
        let (id, _) = blockers::raise(
            db,
            KEY,
            &NewBlocker {
                slug: "a",
                kind,
                name,
                target: None,
                prose: "p",
                detail: None,
                owner,
                raised_by,
                next_ts: None,
                every_s: None,
            },
            T0,
        )
        .unwrap();
        blockers::get(db, KEY, id).unwrap().unwrap()
    }

    #[test]
    fn covered_counts_each_source_and_a_ticket_with_none_is_not_declared() {
        let db = world();
        let none = covered(&db, KEY, "a", Some("Ann"), T0).unwrap();
        assert_eq!(none, Covered::default());
        assert!(!none.declared());

        add_ask(
            &db,
            &Ask {
                session: "Ann",
                pid: 1,
                request: "r",
                html: "<form></form>",
            },
            T0,
        )
        .unwrap();
        let ask = covered(&db, KEY, "a", Some("Ann"), T0).unwrap();
        assert!(ask.ask && ask.declared());
        assert!(!covered(&db, KEY, "b", Some("Bob"), T0).unwrap().ask);

        task_deps::declare(&db, KEY, "a", "b", "b ships it", "Ann", T0).unwrap();
        assert_eq!(covered(&db, KEY, "a", None, T0).unwrap().deps, 1);

        card(&db, BlockerKind::Wait, "pr-merged", "Ann", None);
        card(&db, BlockerKind::Parked, "parked", "Ann", Some("user"));
        card(&db, BlockerKind::Rule, "no-push", "overlord", None);
        card(
            &db,
            BlockerKind::BrokenAgent,
            "undeclared-stop",
            "overlord",
            None,
        );
        let c = covered(&db, KEY, "a", None, T0).unwrap();
        assert_eq!(
            c.cards, 2,
            "a rule and a broken card record nothing the agent declared"
        );
    }

    fn link(db: &Db, state: &str, pr: i64) -> i64 {
        db.conn()
            .execute(
                "INSERT INTO task_links (workspace, slug, repo, pr, state, how, seen_ts)
                 VALUES (?1, 'a', 'o/r', ?2, ?3, 'branch', 0)",
                params![KEY, pr, state],
            )
            .unwrap();
        db.conn().last_insert_rowid()
    }

    #[test]
    fn a_ticket_whose_every_link_merged_is_declared_and_one_with_a_link_left_is_not() {
        let db = world();
        link(&db, "merged", 1);
        assert!(covered(&db, KEY, "a", None, T0).unwrap().all_merged);
        link(&db, "open", 2);
        assert!(!covered(&db, KEY, "a", None, T0).unwrap().all_merged);
    }

    #[test]
    fn a_ticket_waiting_on_its_checks_is_covered_by_the_derived_wait() {
        use crate::store::task_link_checks::record;
        use overlord_core::github::{CheckRead, CheckState, CiCheck};
        let db = world();
        let id = link(&db, "open", 1);
        assert!(!covered(&db, KEY, "a", Some("Ann"), T0).unwrap().derived);
        let read = CheckRead {
            check: CiCheck {
                name: "ci".to_owned(),
                url: String::new(),
            },
            state: CheckState::Pending,
            queued: false,
            started: None,
            finished: None,
        };
        record(
            &db,
            KEY,
            id,
            "1111111111111111111111111111111111111111",
            &[read],
            T0,
        )
        .unwrap();
        let c = covered(&db, KEY, "a", Some("Ann"), T0 + 1.0).unwrap();
        assert!(c.derived && c.declared(), "{c:?}");
    }

    #[test]
    fn a_green_preparing_slot_is_covered_while_overlord_reviews_it_and_not_once_its_review_failed()
    {
        use crate::tests::slot_support::{ReadySlot, ready_slot};
        const SHA: &str = "1111111111111111111111111111111111111111";
        let db = world();
        let slot = ready_slot(
            &db,
            KEY,
            &ReadySlot {
                repo: "o/r",
                base: "main",
                pr: 10,
                slug: "a",
                session: "Ann",
                head: SHA,
            },
            T0,
        );
        db.conn()
            .execute(
                "UPDATE merge_slot SET state='preparing' WHERE workspace=?1 AND slot_no=?2",
                params![KEY, slot.slot_no],
            )
            .unwrap();
        db.conn()
            .execute(
                "INSERT INTO merge_head_reviews (workspace, repo, pr, sha, slot_no, state, due_ts, queued_ts)
                 VALUES (?1, 'o/r', 10, ?2, ?3, 'running', ?4, ?4)",
                params![KEY, SHA, slot.slot_no, T0],
            )
            .unwrap();
        let reviewing = covered(&db, KEY, "a", Some("Ann"), T0 + 1.0).unwrap();
        assert!(
            reviewing.derived && reviewing.declared(),
            "overlord's review runs on the head: the slot waits on overlord, {reviewing:?}"
        );

        db.conn()
            .execute(
                "UPDATE merge_head_reviews SET state='failed', error='omp died', ended_ts=?1 WHERE sha=?2",
                params![T0 + 1.0, SHA],
            )
            .unwrap();
        let failed = covered(&db, KEY, "a", Some("Ann"), T0 + 2.0).unwrap();
        assert!(
            !failed.derived && !failed.declared(),
            "green with overlord's review failed: only its holder can move it, {failed:?}"
        );
    }

    #[test]
    fn broken_cards_open_once_per_cause_and_clear_by_cause() {
        let db = world();
        let id = open_broken(
            &db,
            KEY,
            "a",
            BlockerKind::BrokenAgent,
            "undeclared-stop",
            "Stopped.",
            None,
            T0,
        )
        .unwrap();
        assert_eq!(
            open_broken(
                &db,
                KEY,
                "a",
                BlockerKind::BrokenAgent,
                "undeclared-stop",
                "Again.",
                None,
                T0 + 1.0
            )
            .unwrap(),
            id
        );
        assert!(open_broken(&db, KEY, "a", BlockerKind::Wait, "x", "p", None, T0).is_err());
        assert!(!clear_broken(&db, KEY, "a", "hung", T0).unwrap());
        assert!(clear_broken(&db, KEY, "a", "undeclared-stop", T0 + 2.0).unwrap());
        let row = blockers::get(&db, KEY, id).unwrap().unwrap();
        assert_eq!(row.cleared_by.as_deref(), Some("overlord"));
        assert_eq!(blockers::open_of(&db, KEY, "a").unwrap().len(), 0);
    }

    #[test]
    fn who_may_clear_follows_the_table_row_by_row() {
        let db = world();
        let wait = card(&db, BlockerKind::Wait, "pr-merged", "Ann", None);
        let parked = card(&db, BlockerKind::Parked, "parked", "Ann", Some("Bob"));
        let rule = card(&db, BlockerKind::Rule, "no-push", "overlord", None);
        let infra = card(&db, BlockerKind::BrokenInfra, "pane-gone", "overlord", None);
        let agent = card(
            &db,
            BlockerKind::BrokenAgent,
            "undeclared-stop",
            "overlord",
            None,
        );
        let ok = |row: &BlockerRow, who| may_clear(&db, KEY, row, who).is_ok();
        for row in [&wait, &parked, &rule, &infra, &agent] {
            assert!(ok(row, Clearer::User));
            assert!(ok(row, Clearer::Overlord));
            assert!(
                ok(row, Clearer::Session("Lead")),
                "the main session clears any card"
            );
        }
        assert!(
            ok(&wait, Clearer::Session("Ann")),
            "the raiser ends its wait"
        );
        assert!(
            !ok(&wait, Clearer::Session("Bob")),
            "another session does not"
        );
        assert!(
            ok(&parked, Clearer::Session("Bob")),
            "the owner ends a parked card"
        );
        assert!(!ok(&parked, Clearer::Session("Ann")), "not even its raiser");
        for row in [&rule, &infra, &agent] {
            assert!(!ok(row, Clearer::Session("Ann")));
        }
        let refused = may_clear(&db, KEY, &wait, Clearer::Session("Bob")).unwrap_err();
        assert!(
            refused.message().contains("Bob cannot clear B"),
            "{}",
            refused.message()
        );
    }
}
