//! A slot whose head's migration steps collide with its base's is not callable. A pull request that adds a database
//! migration appends a step to `MIGRATIONS` in [`MIGRATIONS_FILE`], numbered after the last step its branch saw; when
//! the base gains steps meanwhile, or another pull request claims the same number, nothing in its diff, review or CI
//! shows it, and merged as is its step N never runs on a db already at N.
//!
//! Each round the slots pass checks every live slot whose head changes [`MIGRATIONS_FILE`] (its head facts,
//! `super::facts`; a head whose files were never read is not checked): it reads the step list on the head and on the
//! base branch now and compares them ([`collision`]), by what each step runs: a step whose text differs in comments
//! alone collides with nothing, and the round that first reads such a head logs its steps ([`comment_only_changes`]).
//! A collision is logged once per head and per base's last step as a [`COLLISION`] event, `<head> <base's last step>
//! <why>`, and the slot's session is told to renumber; a ready slot goes back to preparing and its orchestrator is
//! told. `ready` is refused on a head with a logged collision (`slots::refresh`), and the plan, `merge_status` and the
//! slot's line name it ([`logged_collision`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use overlord_core::Error;
use overlord_core::exec::Exec;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use super::facts::head_facts;
use super::gh::file_at;
use super::policy::gh_account;
use super::slots::{
    Slot, SlotState, event, event_logged, slot_of_no, tell_orchestrator, tell_worker,
};
use crate::swarm::Swarm;

/// The file whose `MIGRATIONS` list numbers the database's steps.
pub const MIGRATIONS_FILE: &str = "crates/overlord-db/src/migrations.rs";

/// The event logged when a slot's head collides with its base: detail `<head> <base's last step> <why>`.
pub const COLLISION: &str = "migration-collision";

/// Heads whose step lists the pass keeps between rounds before it forgets them all.
const HEADS_KEPT: usize = 64;

/// The steps of a `MIGRATIONS` list in file order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Steps {
    entries: Vec<Step>,
}

/// One entry of a `MIGRATIONS` list.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    /// Its `// N` or `// N: …` comment's number.
    number: i64,
    /// Its text as written, that comment included, each line's trailing blanks dropped.
    text: String,
    /// What it runs ([`executed_code`]): what [`collision`] compares, so a comment-only change never collides.
    code: String,
}

impl Steps {
    /// The highest step number; 0 for an empty list.
    pub fn last(&self) -> i64 {
        self.entries.iter().map(|e| e.number).max().unwrap_or(0)
    }
}

/// The steps of the `pub const MIGRATIONS` array in `source`, up to its closing `];`.
pub fn parse_steps(source: &str) -> Steps {
    let mut entries: Vec<(i64, String)> = Vec::new();
    let mut inside = false;
    for line in source.lines() {
        if !inside {
            inside = line.starts_with("pub const MIGRATIONS:");
            continue;
        }
        if line == "];" {
            break;
        }
        if let Some(n) = step_number(line) {
            entries.push((n, String::new()));
        }
        if let Some((_, text)) = entries.last_mut() {
            text.push_str(line.trim_end());
            text.push('\n');
        }
    }
    let entries = entries
        .into_iter()
        .map(|(number, text)| Step {
            number,
            code: executed_code(&text),
            text,
        })
        .collect();
    Steps { entries }
}

/// `entry` with its Rust comments dropped: `//` comments, on their own line or trailing, and `/* */` blocks, outside
/// string and char literals (a step's SQL holds `//` in `'https://…'`). A line a dropped comment leaves blank goes;
/// every other line keeps its text, trailing blanks dropped, so a whitespace change to the code still shows.
fn executed_code(entry: &str) -> String {
    #[derive(Clone, Copy)]
    enum At {
        Code,
        Str,
        RawStr(usize),
        LineComment,
        Block(usize),
    }
    let chars: Vec<char> = entry.chars().collect();
    let mut rest: &[char] = &chars;
    let mut out = String::with_capacity(entry.len());
    let mut line = String::new();
    let mut commented = false;
    let mut at = At::Code;
    let mut after_ident = false;
    while !rest.is_empty() {
        // How many chars of `rest` this step reads, and whether they are code kept on the line.
        let (taken, kept) = match (at, rest) {
            (_, ['\n', ..]) => {
                end_line(&mut out, &mut line, commented);
                if matches!(at, At::LineComment) {
                    at = At::Code;
                }
                commented = matches!(at, At::Block(_));
                (1, false)
            }
            (At::Code, ['/', '/', ..]) => {
                at = At::LineComment;
                commented = true;
                (2, false)
            }
            (At::Code, ['/', '*', ..]) => {
                at = At::Block(1);
                commented = true;
                (2, false)
            }
            (At::Code, ['"', ..]) => {
                at = At::Str;
                (1, true)
            }
            (At::Code, ['r', tail @ ..]) if !after_ident && raw_string_hashes(tail).is_some() => {
                let hashes = raw_string_hashes(tail).unwrap_or_default();
                at = At::RawStr(hashes);
                (2 + hashes, true)
            }
            (At::Code, ['\'', '\\', _, tail @ ..]) => {
                let closing = tail
                    .iter()
                    .position(|q| *q == '\'')
                    .map_or(tail.len(), |p| p + 1);
                (3 + closing, true)
            }
            (At::Code, ['\'', _, '\'', ..]) => (3, true),
            (At::Str, ['\\', escaped, ..]) if *escaped != '\n' => (2, true),
            (At::Str, ['"', ..]) => {
                at = At::Code;
                (1, true)
            }
            (At::RawStr(hashes), ['"', tail @ ..])
                if tail.iter().take(hashes).filter(|h| **h == '#').count() == hashes =>
            {
                at = At::Code;
                (1 + hashes, true)
            }
            (At::Block(1), ['*', '/', ..]) => {
                at = At::Code;
                (2, false)
            }
            (At::Block(depth), ['*', '/', ..]) => {
                at = At::Block(depth - 1);
                (2, false)
            }
            (At::Block(depth), ['/', '*', ..]) => {
                at = At::Block(depth + 1);
                (2, false)
            }
            (At::LineComment | At::Block(_), _) => (1, false),
            _ => (1, true),
        };
        let (read, tail) = rest.split_at_checked(taken).unwrap_or((rest, &[]));
        if kept {
            line.extend(read);
        }
        after_ident = read
            .last()
            .is_some_and(|p| p.is_alphanumeric() || *p == '_');
        rest = tail;
    }
    if !line.is_empty() {
        end_line(&mut out, &mut line, commented);
    }
    out
}

/// The number of `#` of a raw string literal whose `r` comes just before `tail`; `None` when `tail` opens none.
fn raw_string_hashes(tail: &[char]) -> Option<usize> {
    let hashes = tail.iter().take_while(|h| **h == '#').count();
    (tail.get(hashes) == Some(&'"')).then_some(hashes)
}

/// Close `line` into `out`, trailing blanks dropped; a line a dropped comment (`commented`) left blank goes.
fn end_line(out: &mut String, line: &mut String, commented: bool) {
    let kept = line.trim_end();
    if !(commented && kept.trim_start().is_empty()) {
        out.push_str(kept);
        out.push('\n');
    }
    line.clear();
}

/// The number a step's opening comment gives: `// 58` or `// 58: what it does`.
fn step_number(line: &str) -> Option<i64> {
    let rest = line.trim_start().strip_prefix("// ")?;
    let digits = rest.split_once(':').map_or(rest, |(digits, _)| digits);
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

/// How a head's steps collide with its base's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collision {
    /// The base's last step when it was found.
    pub base_last: i64,
    /// `step 58 already on main`.
    pub why: String,
}

impl Collision {
    /// `step 58 already on main (main ends at step 61)`.
    pub fn text(&self, base: &str) -> String {
        format!("{} ({base} ends at step {})", self.why, self.base_last)
    }

    /// What the slot's session does about it.
    pub fn renumber(&self, base: &str) -> String {
        format!(
            "{base} now has step {last}: renumber yours to {next}, rebase on origin/{base}, re-gate, push and \
             `merge_update` the slot's `head`",
            last = self.base_last,
            next = self.base_last + 1
        )
    }
}

/// How `head`'s steps collide with `base`'s (named `base_name`): a number the head holds twice, a number both hold
/// with different code (comments aside), or a step the base lacks that does not follow the base's last one in sequence.
/// `None` when the head only holds the base's steps (all or a prefix) and appends after its last one.
pub fn collision(head: &Steps, base: &Steps, base_name: &str) -> Option<Collision> {
    let base_last = base.last();
    let found = |why: String| Some(Collision { base_last, why });
    let mut seen = BTreeSet::new();
    for e in &head.entries {
        if !seen.insert(e.number) {
            return found(format!("step {} appears twice on its head", e.number));
        }
    }
    let on_base: BTreeMap<i64, &Step> = base.entries.iter().map(|e| (e.number, e)).collect();
    for e in &head.entries {
        if on_base.get(&e.number).is_some_and(|b| b.code != e.code) {
            return found(format!("step {} already on {base_name}", e.number));
        }
    }
    let mut added: Vec<i64> = head
        .entries
        .iter()
        .map(|e| e.number)
        .filter(|n| !on_base.contains_key(n))
        .collect();
    added.sort_unstable();
    for (expected, n) in (base_last + 1..).zip(&added) {
        if *n != expected {
            return found(format!(
                "step {n} leaves a gap: the step after {base_name}'s last is {expected}"
            ));
        }
    }
    None
}

/// The steps `head` and `base` both hold whose text differs in comments alone: [`collision`] lets them through.
pub fn comment_only_changes(head: &Steps, base: &Steps) -> Vec<i64> {
    let on_base: BTreeMap<i64, &Step> = base.entries.iter().map(|e| (e.number, e)).collect();
    head.entries
        .iter()
        .filter(|e| {
            on_base
                .get(&e.number)
                .is_some_and(|b| b.code == e.code && b.text != e.text)
        })
        .map(|e| e.number)
        .collect()
}

/// The collision logged on the slot's current head, the latest one; `None` when none is.
pub fn logged_collision(db: &Db, s: &Slot) -> Result<Option<Collision>, Error> {
    if s.head_sha.is_empty() {
        return Ok(None);
    }
    let prefix = format!("{} ", s.head_sha);
    let detail: Option<String> = db
        .conn()
        .query_row(
            "SELECT detail FROM merge_event WHERE workspace=?1 AND slot_no=?2 AND kind=?3
               AND substr(detail, 1, length(?4)) = ?4 ORDER BY id DESC LIMIT 1",
            params![s.workspace, s.slot_no, COLLISION, prefix],
            |r| r.get(0),
        )
        .optional()?;
    Ok(detail.and_then(|d| {
        let (last, why) = d.strip_prefix(&prefix)?.split_once(' ')?;
        Some(Collision {
            base_last: last.parse().ok()?,
            why: why.to_owned(),
        })
    }))
}

/// The step lists the slots pass read: each head's kept across rounds (a commit never changes), each base branch's
/// read again every round (it moves).
#[derive(Debug, Default)]
pub struct StepReads {
    heads: HashMap<(String, String), Arc<Steps>>,
    bases: HashMap<(String, String), Arc<Steps>>,
}

impl StepReads {
    /// Forget the base branches read last round, and every head once too many are kept.
    pub fn new_round(&mut self) {
        self.bases.clear();
        if self.heads.len() > HEADS_KEPT {
            self.heads.clear();
        }
    }
}

/// The step list of [`MIGRATIONS_FILE`] at `git_ref` of `repo`, read off GitHub as `account`.
async fn read_steps(
    exec: &Arc<dyn Exec>,
    account: Option<&str>,
    repo: &str,
    git_ref: &str,
) -> Result<Arc<Steps>, Error> {
    let reader = Arc::clone(exec);
    let (who, repo, git_ref) = (
        account.map(str::to_owned),
        repo.to_owned(),
        git_ref.to_owned(),
    );
    tokio::task::spawn_blocking(move || {
        let text = file_at(
            reader.as_ref(),
            who.as_deref(),
            &repo,
            MIGRATIONS_FILE,
            &git_ref,
        )?;
        let steps = parse_steps(&text);
        if steps.entries.is_empty() {
            return Err(Error::internal(format!(
                "{repo}@{git_ref}: {MIGRATIONS_FILE} holds no `MIGRATIONS` step"
            )));
        }
        Ok(Arc::new(steps))
    })
    .await
    .map_err(Error::internal)?
}

/// Check slot `slot_no`'s head against its base; every failure is logged and the next round tries again.
pub async fn check_slot(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    reads: &mut StepReads,
    key: &str,
    slot_no: i64,
    now: f64,
) {
    if let Err(e) = check(s, exec, reads, key, slot_no, now).await {
        tracing::info!(
            "overlordd: slots {key}: #{slot_no}: migration steps: {}",
            e.message()
        );
    }
}

async fn check(
    s: &Swarm,
    exec: &Arc<dyn Exec>,
    reads: &mut StepReads,
    key: &str,
    slot_no: i64,
    now: f64,
) -> Result<(), Error> {
    let (t, account) = {
        let db = s.db();
        let Some(t) = slot_of_no(&db, key, slot_no)? else {
            return Ok(());
        };
        let Some(pr) = t.pr.filter(|_| t.state.is_live()) else {
            return Ok(());
        };
        let touches = head_facts(&db, key, &t.repo, pr, &t.head_sha)?
            .is_some_and(|f| f.files.iter().any(|f| f == MIGRATIONS_FILE));
        if !touches {
            return Ok(());
        }
        let account = gh_account(&db, key, &t.repo)?;
        (t, account)
    };
    let base_key = (t.repo.to_ascii_lowercase(), t.base.clone());
    let base = if let Some(steps) = reads.bases.get(&base_key) {
        Arc::clone(steps)
    } else {
        let steps = read_steps(exec, account.as_deref(), &t.repo, &t.base).await?;
        reads.bases.insert(base_key, Arc::clone(&steps));
        steps
    };
    let head_key = (t.repo.to_ascii_lowercase(), t.head_sha.clone());
    let (head, head_read_now) = if let Some(steps) = reads.heads.get(&head_key) {
        (Arc::clone(steps), false)
    } else {
        let steps = read_steps(exec, account.as_deref(), &t.repo, &t.head_sha).await?;
        reads.heads.insert(head_key, Arc::clone(&steps));
        (steps, true)
    };
    let Some(c) = collision(&head, &base, &t.base) else {
        if head_read_now {
            let comment_only = comment_only_changes(&head, &base);
            if !comment_only.is_empty() {
                tracing::info!(
                    "overlordd: slots {key}: {}: migration steps {comment_only:?} differ from {}'s in comments only: \
                     no collision",
                    t.label(),
                    t.base
                );
            }
        }
        return Ok(());
    };
    let detail = format!("{} {} {}", t.head_sha, c.base_last, c.why);
    let (first, demoted) = {
        let db = s.db();
        let first = !event_logged(&db, key, slot_no, COLLISION, &detail)?;
        if !first && t.state != SlotState::Ready {
            return Ok(());
        }
        db.tx(|_| -> Result<(bool, bool), Error> {
            let demoted = t.state == SlotState::Ready
                && db.conn().execute(
                    "UPDATE merge_slot SET state='preparing', phase_ts=?1, updated_ts=?1
                     WHERE workspace=?2 AND slot_no=?3 AND state='ready' AND head_sha=?4",
                    params![now, key, slot_no, t.head_sha],
                )? > 0;
            if first {
                event(&db, key, slot_no, now, COLLISION, &detail)?;
            }
            Ok((first, demoted))
        })?
    };
    tracing::info!(
        "overlordd: slots {key}: {}: migration steps collide: {}{}",
        t.label(),
        c.text(&t.base),
        if demoted { ": back to preparing" } else { "" }
    );
    tell(s, &t, &c, first, demoted).await;
    Ok(())
}

/// Tell the slot's session of a collision found on its head now (`first`), and its orchestrator of a ready slot that
/// went back to preparing (`demoted`). Best effort: a failure is logged.
async fn tell(s: &Swarm, t: &Slot, c: &Collision, first: bool, demoted: bool) {
    let notify = s.notify.as_ref();
    let label = t.label();
    let what = c.text(&t.base);
    let renumber = c.renumber(&t.base);
    if first {
        let body = if demoted {
            format!(
                "slot {label} went back to preparing: its migration steps collide with {}: {what}. {renumber}, then \
                 mark it ready again.",
                t.base
            )
        } else if t.state == SlotState::Called {
            format!(
                "slot {label} is called, but its migration steps collide with {}: {what}. Do not merge it as is: \
                 {renumber}, then merge within your call.",
                t.base
            )
        } else {
            format!(
                "slot {label}'s migration steps collide with {}: {what}. {renumber}; `ready` is refused on this head.",
                t.base
            )
        };
        if let Err(e) = tell_worker(&s.db, notify, t, None, &body).await {
            tracing::warn!(
                "overlordd: slots {}: {label}: migration collision: its session not told: {}",
                t.workspace,
                e.message()
            );
        }
    }
    if demoted {
        let body = format!(
            "slot {label} (`{}`) went back to preparing: its migration steps collide with {}: {what}. Do not call \
             it: its session renumbers them and marks it ready again.",
            t.name(),
            t.base
        );
        if let Err(e) = tell_orchestrator(&s.db, notify, t, None, &body).await {
            tracing::warn!(
                "overlordd: slots {}: {label}: migration collision: nobody told: {}",
                t.workspace,
                e.message()
            );
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    /// A `migrations.rs` whose `MIGRATIONS` holds `steps`, each `(number, code)`.
    fn file(steps: &[(i64, &str)]) -> String {
        let body = steps
            .iter()
            .map(|(n, code)| {
                format!(
                    "    // {n}: step {n}\n    &|c: &Connection| c.execute_batch(\"{code}\"),\n"
                )
            })
            .collect::<Vec<_>>()
            .concat();
        format!(
            "//! doc\n\npub const OTHER: &[i64] = &[\n    // 9: not a step\n];\n\npub const MIGRATIONS: &[Step<'static>] = &[\n{body}];\n\nfn after() {{}}\n"
        )
    }

    fn main_at(last: i64) -> Steps {
        let steps: Vec<(i64, String)> = (1..=last).map(|n| (n, format!("main {n}"))).collect();
        let refs: Vec<(i64, &str)> = steps.iter().map(|(n, c)| (*n, c.as_str())).collect();
        parse_steps(&file(&refs))
    }

    /// Main's steps 1 to `upto`, then `added`.
    fn branch(upto: i64, added: &[(i64, &str)]) -> Steps {
        let mut steps: Vec<(i64, String)> = (1..=upto).map(|n| (n, format!("main {n}"))).collect();
        steps.extend(added.iter().map(|(n, c)| (*n, (*c).to_owned())));
        let refs: Vec<(i64, &str)> = steps.iter().map(|(n, c)| (*n, c.as_str())).collect();
        parse_steps(&file(&refs))
    }

    /// A `MIGRATIONS` array holding `entries` as written.
    fn array(entries: &str) -> Steps {
        parse_steps(&format!(
            "pub const MIGRATIONS: &[Step<'static>] = &[\n{entries}];\n"
        ))
    }

    #[test]
    fn parse_steps_reads_the_migrations_array_alone_with_each_entrys_text_and_code() {
        let steps = parse_steps(&file(&[(1, "a"), (2, "b")]));
        assert_eq!(steps.last(), 2);
        let read: Vec<(i64, &str, &str)> = steps
            .entries
            .iter()
            .map(|e| (e.number, e.text.as_str(), e.code.as_str()))
            .collect();
        assert_eq!(
            read,
            [
                (
                    1,
                    "    // 1: step 1\n    &|c: &Connection| c.execute_batch(\"a\"),\n",
                    "    &|c: &Connection| c.execute_batch(\"a\"),\n"
                ),
                (
                    2,
                    "    // 2: step 2\n    &|c: &Connection| c.execute_batch(\"b\"),\n",
                    "    &|c: &Connection| c.execute_batch(\"b\"),\n"
                ),
            ]
        );
    }

    const OLD_STEP: &str = "    // 1: the first step.\n    // why it exists\n    &|c: &Connection| {\n        \
        c.execute_batch(\n            \"CREATE TABLE t (u TEXT); -- the table\n             \
        UPDATE t SET u = 'https://example.test/x' WHERE u = 'a b' /* kept */;\",\n        )\n    },\n";

    #[test]
    fn a_comment_only_change_to_a_base_step_does_not_collide_and_is_named() {
        let base = array(OLD_STEP);
        let changes = [
            OLD_STEP.replace(
                "    // why it exists\n",
                "    // why it exists\n    // added\n",
            ),
            OLD_STEP.replace("    // why it exists\n", ""),
            OLD_STEP.replace("// 1: the first step.", "// 1: the first step, reworded."),
            OLD_STEP.replace("c.execute_batch(\n", "c.execute_batch( // runs once\n"),
            OLD_STEP.replace("    },\n", "    }, /* a block\n       comment */\n"),
            OLD_STEP.replace("    },\n", "    },   \n"),
        ];
        for changed in changes {
            let head = array(&changed);
            assert_eq!(collision(&head, &base, "main"), None, "{changed}");
            let named = comment_only_changes(&head, &base);
            let expected: &[i64] = if changed.contains("},   ") { &[] } else { &[1] };
            assert_eq!(named, expected, "{changed}");
        }
        assert_eq!(comment_only_changes(&base, &base), Vec::<i64>::new());
    }

    #[test]
    fn a_code_or_whitespace_change_to_a_base_step_collides() {
        let base = array(OLD_STEP);
        let reordered = OLD_STEP
            .replace("CREATE TABLE t (u TEXT); -- the table", "@")
            .replace(
                "UPDATE t SET u = 'https://example.test/x' WHERE u = 'a b' /* kept */;",
                "CREATE TABLE t (u TEXT); -- the table",
            )
            .replace(
                '@',
                "UPDATE t SET u = 'https://example.test/x' WHERE u = 'a b' /* kept */;",
            );
        for changed in [
            OLD_STEP.replace("u TEXT", "u TEXT NOT NULL"),
            OLD_STEP.replace("example.test/x", "example.test/y"),
            OLD_STEP.replace("-- the table", "-- a table"),
            OLD_STEP.replace("/* kept */", "/* changed */"),
            OLD_STEP.replace("'a b'", "'a  b'"),
            reordered,
            OLD_STEP.replace("        )\n", "\n        )\n"),
            OLD_STEP.replace("CREATE TABLE t", "CREATE  TABLE t"),
        ] {
            assert_ne!(changed, OLD_STEP);
            let found = collision(&array(&changed), &base, "main");
            assert_eq!(
                found.map(|c| c.why),
                Some("step 1 already on main".to_owned()),
                "{changed}"
            );
        }
    }

    #[test]
    fn executed_code_keeps_comment_markers_inside_literals() {
        let entry = "    f(\"a // b\", r#\"c /* d */ \"e\"#, '\"', '\\'', 'x'); // gone\n    g::<'static>(); /* gone */\n";
        assert_eq!(
            executed_code(entry),
            "    f(\"a // b\", r#\"c /* d */ \"e\"#, '\"', '\\'', 'x');\n    g::<'static>();\n"
        );
    }

    #[test]
    fn step_number_takes_a_bare_or_described_number_and_nothing_else() {
        assert_eq!(step_number("    // 58"), Some(58));
        assert_eq!(step_number("    // 58: a note's body"), Some(58));
        assert_eq!(step_number("    // 58 shipped in v8.5.0"), None);
        assert_eq!(step_number("    // the step after 57"), None);
        assert_eq!(step_number("    &pin_titles_step,"), None);
    }

    #[test]
    fn the_shipped_migrations_file_parses_to_one_step_per_entry() {
        let shipped = include_str!("../../../overlord-db/src/migrations.rs");
        let steps = parse_steps(shipped);
        assert_eq!(
            usize::try_from(steps.last()).unwrap(),
            overlord_db::MIGRATIONS.len()
        );
        assert_eq!(steps.entries.len(), overlord_db::MIGRATIONS.len());
        assert_eq!(collision(&steps, &steps, "main"), None);
    }

    #[test]
    fn rewording_every_comment_of_the_shipped_steps_does_not_collide() {
        let shipped = include_str!("../../../overlord-db/src/migrations.rs");
        let reworded: String = shipped
            .lines()
            .map(|line| {
                if line.trim_start().starts_with("// ") {
                    format!("{line} reworded\n")
                } else {
                    format!("{line}\n")
                }
            })
            .collect();
        let (base, head) = (parse_steps(shipped), parse_steps(&reworded));
        assert_eq!(collision(&head, &base, "main"), None);
        assert_eq!(comment_only_changes(&head, &base).len(), base.entries.len());
    }

    #[test]
    fn a_head_behind_its_base_that_adds_no_step_never_collides() {
        assert_eq!(collision(&branch(57, &[]), &main_at(61), "main"), None);
    }

    #[test]
    fn a_step_the_base_already_numbers_collides() {
        let found = collision(&branch(57, &[(58, "mine")]), &main_at(61), "main").unwrap();
        assert_eq!(found.why, "step 58 already on main");
        assert_eq!(found.base_last, 61);
        assert_eq!(
            found.text("main"),
            "step 58 already on main (main ends at step 61)"
        );
        assert!(
            found.renumber("main").starts_with(
                "main now has step 61: renumber yours to 62, rebase on origin/main, re-gate"
            ),
            "{}",
            found.renumber("main")
        );
    }

    #[test]
    fn a_step_renumbered_after_the_bases_last_does_not_collide_rebased_or_not() {
        assert_eq!(
            collision(&branch(57, &[(62, "mine")]), &main_at(61), "main"),
            None
        );
        assert_eq!(
            collision(&branch(61, &[(62, "mine")]), &main_at(61), "main"),
            None
        );
    }

    #[test]
    fn a_step_past_the_next_free_number_leaves_a_gap() {
        let found = collision(&branch(61, &[(63, "mine")]), &main_at(61), "main").unwrap();
        assert_eq!(
            found.why,
            "step 63 leaves a gap: the step after main's last is 62"
        );
    }

    #[test]
    fn a_number_the_head_holds_twice_collides() {
        let found = collision(&branch(61, &[(62, "a"), (62, "b")]), &main_at(61), "main").unwrap();
        assert_eq!(found.why, "step 62 appears twice on its head");
    }
}
