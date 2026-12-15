//! A role's stack: the parts its sessions read, in order, and the one renderer that builds a session's prompt from it.
//!
//! The shipped stacks (the binary's default, `shipped_stack`):
//!
//! ```text
//! Main session   Common → Delegate to omp → Lead System → Lead Personality
//! Worker         Common → Merge → Peers → Delivery basics → Delegate to omp → Worker
//! Documentalist  Common → Peers → Documentalist
//! Reviewer       Common → Merge → Peers → Delivery basics → Reviewer
//! Orchestrator   Common → Merge → Peers → Delivery basics → Orchestrator
//! Sweeper        Common → Merge → Peers → Sweeper
//! ```
//!
//! Each rule a part cites by id (``rule `gate` ``) is one its readers' stacks hold: Delivery basics is shared so the
//! orchestrator's citation of its rules resolves, Delegate to omp so the Lead System's does; the merge procedure, which
//! the sweeper reads without Delivery basics, describes the gate and the title instead of citing their rules.
//!
//! A workspace may set its own (`role_stacks`); without a row a role reads the shipped one. A session's prompt file is
//! the fixed section, then each part of its stack rendered with the one value set (`brief::prompt_values`), one line
//! between two parts; a prose part reads one blank line after the part before it. The role's own parts (local to it)
//! are its brief, written to its brief file and read back from it into the prompt file, so a session's brief is what
//! its prompt file holds.
//!
//! [`check_stack`] holds a stack to its invariants: Common first and once, every part once, a part local to another
//! role refused, the role's own parts together, a switched-off rule one its part has (never Common's identity rule),
//! every rule id once across the stack, and nothing a template reads that the value set does not fill. Every save of a
//! part's layer runs it for each role that reads the part ([`check_part_change`]).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use overlord_core::Error;
use overlord_core::prompt_doc::PromptDoc;
use overlord_core::template::{Values, render, unknown_placeholders};
use overlord_db::Db;
use regex::Regex;
use rusqlite::{OptionalExtension as _, params};
use serde::{Deserialize, Serialize};

use crate::profile::{LEAD_PERSONALITY_PROMPT_ID, Profile};
use crate::swarm::brief::{PromptFields, prompt_values};
use crate::swarm::parts::{
    COMMON, DELEGATE_TO_OMP, DELIVERY_BASICS, IDENTITY_RULE, Kind, MERGE, PEERS, Part, Scope,
    effective_doc, effective_prose, part, rule_places_peers,
};
use crate::swarm::rules::digest;

/// One part of a role's stack, and the rules of it this role does not read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Include {
    pub part: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub disabled_rules: Vec<String>,
}

impl Include {
    fn of(part: &str) -> Include {
        Include {
            part: part.to_owned(),
            disabled_rules: Vec::new(),
        }
    }
}

/// The stack the binary ships for `role`: Common, the shared parts the role reads, then the role's own parts. The main
/// session never merges and a documentalist never opens the delivery cycle: neither reads the merge procedure or
/// delivery basics; the sweeper opens no pull request and reads no delivery basics; the main session's peers are its
/// Lead System's.
pub fn shipped_stack(role: Profile) -> Vec<Include> {
    let shared: &[&str] = match role {
        Profile::Lead => &[DELEGATE_TO_OMP],
        Profile::Worker => &[MERGE, PEERS, DELIVERY_BASICS, DELEGATE_TO_OMP],
        Profile::Documentalist => &[PEERS],
        Profile::Reviewer | Profile::Orchestrator => &[MERGE, PEERS, DELIVERY_BASICS],
        Profile::Sweeper => &[MERGE, PEERS],
    };
    let own: &[&str] = match role {
        Profile::Lead => &[Profile::Lead.prompt_id(), LEAD_PERSONALITY_PROMPT_ID],
        _ => &[role.prompt_id()],
    };
    std::iter::once(COMMON)
        .chain(shared.iter().copied())
        .chain(own.iter().copied())
        .map(Include::of)
        .collect()
}

/// The role a session reads the stack of: the main session's is the Lead's, a bare session's the worker's.
pub fn role_of(main: bool, profile: Option<Profile>) -> Profile {
    if main {
        Profile::Lead
    } else {
        profile.unwrap_or(Profile::Worker)
    }
}

/// Workspace `key`'s stack for `role`: its own when it set one, else the shipped one.
pub fn role_stack(db: &Db, key: &str, role: Profile) -> Result<Vec<Include>, Error> {
    let row: Option<String> = db
        .conn()
        .query_row(
            "SELECT includes FROM role_stacks WHERE workspace=? AND role=?",
            [key, role.name()],
            |r| r.get(0),
        )
        .optional()?;
    match row {
        None => Ok(shipped_stack(role)),
        Some(json) => serde_json::from_str(&json)
            .map_err(|e| Error::internal(format!("role_stacks {key} {role}: {e}"))),
    }
}

/// The hash a set stack remembers of the shipped one it was set over.
fn stack_hash(stack: &[Include]) -> Result<String, Error> {
    Ok(digest(
        &serde_json::to_string(stack).map_err(Error::internal)?,
    ))
}

/// Where workspace `key`'s stack for `role` stands against the shipped one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StackState {
    /// The workspace set its own stack.
    pub edited: bool,
    /// The shipped stack changed since the workspace set its own.
    pub shipped_moved: bool,
}

/// [`role_stack_state`] as the `(edited, shipped_moved)` pair the API reader destructures.
pub fn stack_state(db: &Db, key: &str, role: Profile) -> Result<(bool, bool), Error> {
    role_stack_state(db, key, role).map(|s| (s.edited, s.shipped_moved))
}

/// Whether workspace `key` set its own stack for `role`, and whether the shipped one changed since.
pub fn role_stack_state(db: &Db, key: &str, role: Profile) -> Result<StackState, Error> {
    let row: Option<Option<String>> = db
        .conn()
        .query_row(
            "SELECT base_hash FROM role_stacks WHERE workspace=? AND role=?",
            [key, role.name()],
            |r| r.get(0),
        )
        .optional()?;
    let shipped = stack_hash(&shipped_stack(role))?;
    Ok(match row {
        None => StackState {
            edited: false,
            shipped_moved: false,
        },
        Some(base) => StackState {
            edited: true,
            shipped_moved: base.is_some_and(|b| b != shipped),
        },
    })
}

/// Workspace `key`'s revision of `role`'s stack: its newest save, 0 before any.
pub fn stack_revision(db: &Db, key: &str, role: Profile) -> Result<i64, Error> {
    Ok(db.conn().query_row(
        "SELECT coalesce(max(rev), 0) FROM role_stack_revisions WHERE workspace=? AND role=?",
        [key, role.name()],
        |r| r.get(0),
    )?)
}

/// The rules placing overlord's peers text that `stack` reads, as (part, rule): its parts that resolve, less the rules
/// it switches off. That text is read-only, so a stack that stops reading one the saved stack reads (switching it off,
/// or leaving its part out) is refused ([`save_stack`]). A part that is gone holds none.
fn peers_read(db: &Db, key: &str, stack: &[Include]) -> Result<BTreeSet<(String, String)>, Error> {
    let mut out = BTreeSet::new();
    for inc in stack {
        let p = match part(db, key, &inc.part) {
            Ok(p) => p,
            Err(e) if e.is_refusal() => continue,
            Err(e) => return Err(e),
        };
        if p.kind != Kind::Ruled {
            continue;
        }
        for r in effective_doc(db, key, &p)?.rules {
            if !inc.disabled_rules.contains(&r.id) && rule_places_peers(&r) {
                out.insert((p.id.clone(), r.id));
            }
        }
    }
    Ok(out)
}

/// Set workspace `key`'s stack for `role` (`None`, or the shipped stack itself: the shipped one, no row) and append the
/// revision holding it, in one transaction. Unchecked but for overlord's peers text: a stack that stops reading a rule
/// placing it that the saved stack reads is refused (a stack saved without it stays). The caller holds the stack to
/// its other invariants. The revision.
pub fn save_stack(
    db: &Db,
    key: &str,
    role: Profile,
    stack: Option<&[Include]>,
    by: &str,
    now: f64,
) -> Result<i64, Error> {
    let shipped = shipped_stack(role);
    let before = peers_read(db, key, &role_stack(db, key, role)?)?;
    let after = peers_read(db, key, stack.unwrap_or(shipped.as_slice()))?;
    if let Some((part, rule)) = before.difference(&after).next() {
        return Err(Error::refused(format!(
            "rule `{rule}` of part `{part}` holds overlord's generated peers text: the {role} stack cannot switch it \
             off or leave its part out"
        )));
    }
    let stack = stack.filter(|s| *s != shipped.as_slice());
    let includes = stack
        .map(serde_json::to_string)
        .transpose()
        .map_err(Error::internal)?;
    let base = stack_hash(&shipped)?;
    db.atomically(|| -> Result<i64, Error> {
        let c = db.conn();
        match &includes {
            None => {
                c.execute(
                    "DELETE FROM role_stacks WHERE workspace=? AND role=?",
                    [key, role.name()],
                )?;
            }
            Some(json) => {
                c.execute(
                    "INSERT INTO role_stacks (workspace, role, includes, base_hash, set_ts) VALUES (?, ?, ?, ?, ?)
                     ON CONFLICT (workspace, role) DO UPDATE SET includes=excluded.includes,
                        base_hash=excluded.base_hash, set_ts=excluded.set_ts",
                    params![key, role.name(), json, base, now],
                )?;
            }
        }
        let rev = stack_revision(db, key, role)? + 1;
        c.execute(
            "INSERT INTO role_stack_revisions (workspace, role, rev, includes, by, ts) VALUES (?, ?, ?, ?, ?, ?)",
            params![key, role.name(), rev, includes, by, now],
        )?;
        Ok(rev)
    })
}

/// One part of a stack as a session reads it: its rules this role switched off already left out.
enum Read {
    Ruled(PromptDoc),
    Prose(String),
}

/// The parts of `stack`, each as workspace `key` reads it; `candidate` stands in for one part's doc (a change not
/// saved yet).
fn read_parts(
    db: &Db,
    key: &str,
    stack: &[Include],
    candidate: Option<(&str, &Read)>,
) -> Result<Vec<(Part, Read)>, Error> {
    stack
        .iter()
        .map(|inc| {
            let p = part(db, key, &inc.part)?;
            let read = match candidate {
                Some((id, Read::Ruled(doc))) if id == p.id => Read::Ruled(doc.clone()),
                Some((id, Read::Prose(text))) if id == p.id => Read::Prose(text.clone()),
                _ => match p.kind {
                    Kind::Ruled => Read::Ruled(effective_doc(db, key, &p)?),
                    Kind::Prose => Read::Prose(effective_prose(db, key, &p)?),
                },
            };
            let read = match read {
                Read::Ruled(mut doc) => {
                    doc.rules.retain(|r| !inc.disabled_rules.contains(&r.id));
                    Read::Ruled(doc)
                }
                Read::Prose(text) => Read::Prose(text),
            };
            Ok((p, read))
        })
        .collect()
}

/// The values a stack is checked with: the one value set, its session and main session stood in for.
fn check_values(db: &Db, key: &str, role: Profile) -> Result<Values, Error> {
    let vocab = crate::vocab::vocabulary(db, key)?;
    Ok(prompt_values(&PromptFields {
        key,
        name: "Session",
        main: "Main",
        workspace_label: None,
        vocab: &vocab,
        profile: role,
        instance: None,
    }))
}

/// Refuse `stack` as `role`'s in workspace `key` unless it holds every invariant of the module's doc; the refusal names
/// the rule broken and what breaks it.
pub fn check_stack(db: &Db, key: &str, role: Profile, stack: &[Include]) -> Result<(), Error> {
    check_with(db, key, role, stack, None)
}

fn check_with(
    db: &Db,
    key: &str,
    role: Profile,
    stack: &[Include],
    candidate: Option<(&str, &Read)>,
) -> Result<(), Error> {
    match problems_with(db, key, role, stack, candidate)?
        .into_iter()
        .find(Problem::blocks)
    {
        Some(p) => Err(Error::refused(p.detail)),
        None => Ok(()),
    }
}

/// What breaks, or may break, a role's stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProblemKind {
    /// A template reads a value the stack's value set does not fill.
    PlaceholderMissing,
    /// Two parts of the stack give a rule the same id.
    IdCollision,
    /// A text cites a rule by id (``rule `gate` ``) that the stack does not read: a warning, never a refusal.
    DanglingRef,
    /// The stack's own shape: Common first and once, a part twice, another role's part, the role's own parts apart, a
    /// switched-off rule the part lacks or that carries the session's identity, a part the workspace does not have.
    Stack,
    /// A template the engine does not render.
    Template,
}

/// What a problem is about, whatever order the stack reads its parts in: two problems with the same subject in the
/// same role are one problem, however their words differ.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProblemSubject {
    /// A broken shape, as worded: the checks stop at it.
    Stack(String),
    /// A rule id more than one part gives: every part of the stack that gives it.
    IdCollision {
        rule: String,
        parts: BTreeSet<String>,
    },
    PlaceholderMissing {
        part: String,
        name: String,
    },
    /// A template of `part` the engine does not render, as the engine words it.
    Template {
        part: String,
        error: String,
    },
    DanglingRef {
        part: String,
        rule: String,
    },
}

/// One problem of one role's stack, in words that name the part, the rule or the value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub role: Profile,
    pub subject: ProblemSubject,
    pub detail: String,
}

impl Problem {
    pub fn kind(&self) -> ProblemKind {
        match self.subject {
            ProblemSubject::Stack(_) => ProblemKind::Stack,
            ProblemSubject::IdCollision { .. } => ProblemKind::IdCollision,
            ProblemSubject::PlaceholderMissing { .. } => ProblemKind::PlaceholderMissing,
            ProblemSubject::Template { .. } => ProblemKind::Template,
            ProblemSubject::DanglingRef { .. } => ProblemKind::DanglingRef,
        }
    }

    /// Whether a write that brings it is refused: every kind but a dangling reference.
    pub fn blocks(&self) -> bool {
        self.kind() != ProblemKind::DanglingRef
    }

    /// The problem's identity across a write: its role and its subject, never its words.
    pub fn identity(&self) -> (Profile, &ProblemSubject) {
        (self.role, &self.subject)
    }

    /// Whether this problem is no more than `before` was: the same one, or a collision of the same rule in the same
    /// role among fewer of the parts that held it.
    pub fn within(&self, before: &Problem) -> bool {
        if self.role != before.role {
            return false;
        }
        match (&self.subject, &before.subject) {
            (
                ProblemSubject::IdCollision { rule, parts },
                ProblemSubject::IdCollision {
                    rule: was_rule,
                    parts: was_parts,
                },
            ) => rule == was_rule && parts.is_subset(was_parts),
            (now, was) => now == was,
        }
    }
}

/// A rule cited by id in a prompt's text: ``rule `gate` ``.
static RULE_REF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"rule `([a-z][a-z0-9-]*(?:\.[a-z][a-z0-9-]*)?)`").unwrap_or_else(|_| unreachable!())
});

/// Every problem of `stack` as `role`'s in workspace `key`, in the order the checks meet them: the stack's own shape,
/// then each part in stack order, its shape before its content. A broken shape stops the checks at it.
pub fn stack_problems(
    db: &Db,
    key: &str,
    role: Profile,
    stack: &[Include],
) -> Result<Vec<Problem>, Error> {
    problems_with(db, key, role, stack, None)
}

fn problems_with(
    db: &Db,
    key: &str,
    role: Profile,
    stack: &[Include],
    candidate: Option<(&str, &Read)>,
) -> Result<Vec<Problem>, Error> {
    let stop = |mut out: Vec<Problem>, detail: String| {
        out.push(Problem {
            role,
            subject: ProblemSubject::Stack(detail.clone()),
            detail,
        });
        Ok(out)
    };
    if let Some(detail) = stack_shape_break(db, key, role, stack)? {
        return stop(Vec::new(), detail);
    }
    let parts = read_parts(db, key, stack, candidate)?;
    if let Some(detail) = own_parts_apart(role, &parts) {
        return stop(Vec::new(), detail);
    }
    let holders = rule_holders(&parts);
    let values = check_values(db, key, role)?;
    let names: BTreeSet<String> = values.keys().cloned().collect();
    let mut out = Vec::new();
    // Each rule id read so far → the part that gave it first.
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    let mut cited: BTreeSet<(String, String)> = BTreeSet::new();
    for ((p, read), inc) in parts.iter().zip(stack) {
        if let Some(detail) = part_shape_break(db, key, role, p, inc)? {
            return stop(out, detail);
        }
        let texts: Vec<String> = match read {
            Read::Ruled(doc) => {
                id_collisions(role, p, doc, &holders, &mut ids, &mut out);
                doc_texts(doc)
            }
            Read::Prose(text) => vec![text.clone()],
        };
        for text in texts {
            out.extend(template_problem(role, p, &text, &names, &values));
            for c in RULE_REF.captures_iter(&text) {
                if let Some(id) = c.get(1) {
                    cited.insert((p.id.clone(), id.as_str().to_owned()));
                }
            }
        }
    }
    for (from, id) in cited {
        if !ids.contains_key(&id) {
            out.push(Problem {
                role,
                detail: format!(
                    "part `{from}` cites rule `{id}`, which the {role} stack does not read"
                ),
                subject: ProblemSubject::DanglingRef {
                    part: from,
                    rule: id,
                },
            });
        }
    }
    Ok(out)
}

/// The first break in the shape of `stack` as a list of part ids, worded: Common not first, a part read twice, a part
/// the workspace does not have.
fn stack_shape_break(
    db: &Db,
    key: &str,
    role: Profile,
    stack: &[Include],
) -> Result<Option<String>, Error> {
    if stack.first().map(|i| i.part.as_str()) != Some(COMMON) {
        return Ok(Some(format!(
            "the {role} stack must open with the common prompt: it carries the session's identity"
        )));
    }
    let mut seen = BTreeSet::new();
    for inc in stack {
        if !seen.insert(inc.part.as_str()) {
            return Ok(Some(format!(
                "the {role} stack reads part `{}` twice",
                inc.part
            )));
        }
        if let Err(e) = part(db, key, &inc.part) {
            if e.is_refusal() {
                return Ok(Some(e.message().to_owned()));
            }
            return Err(e);
        }
    }
    Ok(None)
}

/// The break when `role`'s own parts are not read one after another, worded.
fn own_parts_apart(role: Profile, parts: &[(Part, Read)]) -> Option<String> {
    let own: Vec<usize> = parts
        .iter()
        .enumerate()
        .filter(|(_, (p, _))| p.own_of(role))
        .map(|(i, _)| i)
        .collect();
    own.windows(2)
        .any(|w| w.first().map(|a| a + 1) != w.get(1).copied())
        .then(|| {
            format!("the {role} stack must read its own parts together: its brief is one text")
        })
}

/// Each rule id → every part of the stack that gives it.
fn rule_holders(parts: &[(Part, Read)]) -> BTreeMap<&str, BTreeSet<String>> {
    let mut holders: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for (p, read) in parts {
        if let Read::Ruled(doc) = read {
            for r in &doc.rules {
                holders
                    .entry(r.id.as_str())
                    .or_default()
                    .insert(p.id.clone());
            }
        }
    }
    holders
}

/// The first break in how `role`'s stack reads part `p`, worded: another role's own part, a switched-off rule that
/// carries the session's identity or that the part does not read.
fn part_shape_break(
    db: &Db,
    key: &str,
    role: Profile,
    p: &Part,
    inc: &Include,
) -> Result<Option<String>, Error> {
    if let Scope::Local(other) = p.scope
        && other != role
    {
        return Ok(Some(format!(
            "part `{}` is the {other}'s own: the {role} stack cannot read it",
            p.id
        )));
    }
    let part_ids: BTreeSet<String> = match p.kind {
        Kind::Ruled => effective_doc(db, key, p)?
            .rules
            .into_iter()
            .map(|r| r.id)
            .collect(),
        Kind::Prose => BTreeSet::new(),
    };
    for off in &inc.disabled_rules {
        if p.id == COMMON && off == IDENTITY_RULE {
            return Ok(Some(format!(
                "rule `{IDENTITY_RULE}` of the common prompt carries the session's identity: no role switches it off"
            )));
        }
        if !part_ids.contains(off) {
            return Ok(Some(format!(
                "the {role} stack switches off `{off}`, which part `{}` does not read",
                p.id
            )));
        }
    }
    Ok(None)
}

/// Pushes onto `out` a collision for each rule of part `p` whose id an earlier part gave; records the others in `ids`.
fn id_collisions(
    role: Profile,
    p: &Part,
    doc: &PromptDoc,
    holders: &BTreeMap<&str, BTreeSet<String>>,
    ids: &mut BTreeMap<String, String>,
    out: &mut Vec<Problem>,
) {
    for r in &doc.rules {
        if let Some(first) = ids.get(&r.id) {
            out.push(Problem {
                role,
                subject: ProblemSubject::IdCollision {
                    rule: r.id.clone(),
                    parts: holders.get(r.id.as_str()).cloned().unwrap_or_default(),
                },
                detail: format!(
                    "rule `{}` is in part `{first}` and in part `{}`, both in the {role} stack: a rule id names one \
                     rule of a session's prompt, so give one of them another id",
                    r.id, p.id
                ),
            });
        } else {
            ids.insert(r.id.clone(), p.id.clone());
        }
    }
}

/// Every text of a ruled part that renders: its header, its footer, then each rule's body and examples.
fn doc_texts(doc: &PromptDoc) -> Vec<String> {
    [doc.header.clone(), doc.footer.clone()]
        .into_iter()
        .chain(doc.rules.iter().flat_map(|r| {
            std::iter::once(r.body.clone()).chain(r.examples.iter().map(|e| e.text.clone()))
        }))
        .collect()
}

/// The problem of one text of part `p`, if any: a placeholder the stack does not fill, else a template that does not
/// render.
fn template_problem(
    role: Profile,
    p: &Part,
    text: &str,
    names: &BTreeSet<String>,
    values: &Values,
) -> Option<Problem> {
    let unknown = unknown_placeholders(text, names);
    if let Some(name) = unknown.first() {
        return Some(Problem {
            role,
            subject: ProblemSubject::PlaceholderMissing {
                part: p.id.clone(),
                name: name.clone(),
            },
            detail: format!(
                "part `{}` reads {{{{ {name} }}}}, which the {role} stack does not fill",
                p.id
            ),
        });
    }
    let error = render(text, values, &format!("part `{}`", p.id))
        .err()?
        .message()
        .to_owned();
    Some(Problem {
        role,
        subject: ProblemSubject::Template {
            part: p.id.clone(),
            error: error.clone(),
        },
        detail: error,
    })
}

/// The roles workspace `key`'s stacks read part `id` in.
pub fn readers_of(db: &Db, key: &str, id: &str) -> Result<Vec<Profile>, Error> {
    let mut out = Vec::new();
    for role in Profile::ALL {
        if role_stack(db, key, role)?.iter().any(|i| i.part == id) {
            out.push(role);
        }
    }
    Ok(out)
}

/// What a change of one part is checked as: its doc, or its prose text, as it would read once saved.
#[derive(Debug, Clone, Copy)]
pub enum PartChange<'a> {
    Ruled(&'a PromptDoc),
    Prose(&'a str),
}

/// Refuse a change of part `id` that would break the stack of a role of workspace `key` that reads it.
pub fn check_part_change(
    db: &Db,
    key: &str,
    id: &str,
    change: PartChange<'_>,
) -> Result<(), Error> {
    let read = match change {
        PartChange::Ruled(doc) => Read::Ruled(doc.clone()),
        PartChange::Prose(text) => Read::Prose(text.to_owned()),
    };
    for role in readers_of(db, key, id)? {
        check_with(
            db,
            key,
            role,
            &role_stack(db, key, role)?,
            Some((id, &read)),
        )?;
    }
    Ok(())
}

/// One part of a stack as a session reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedPart {
    pub id: String,
    pub title: String,
    /// The role's own part: its brief holds it.
    pub own: bool,
    pub prose: bool,
    /// Its text, filled; `None` for an own part [`render_stack`] was not asked for.
    pub text: Option<String>,
}

/// Every part of `role`'s stack in workspace `key`, filled with `f`'s values. `with_own` false leaves the role's own
/// parts unrendered, for a prompt file that reads them from the brief file.
pub fn render_stack(
    db: &Db,
    key: &str,
    role: Profile,
    f: &PromptFields<'_>,
    with_own: bool,
) -> Result<Vec<RenderedPart>, Error> {
    let values = prompt_values(f);
    let mut out = Vec::new();
    for inc in role_stack(db, key, role)? {
        let p = part(db, key, &inc.part)?;
        let own = p.own_of(role);
        let what = format!("the {} prompt", p.title);
        let text = if own && !with_own {
            None
        } else {
            Some(match p.kind {
                Kind::Ruled => {
                    let mut doc = effective_doc(db, key, &p)?;
                    doc.rules.retain(|r| !inc.disabled_rules.contains(&r.id));
                    render(&doc.template(&values)?, &values, &what)?
                }
                Kind::Prose => render(&effective_prose(db, key, &p)?, &values, &what)?,
            })
        };
        out.push(RenderedPart {
            id: p.id,
            title: p.title,
            own,
            prose: p.kind == Kind::Prose,
            text,
        });
    }
    Ok(out)
}

/// `pieces` joined one line apart; a prose piece one blank line after the piece before it, whatever the two end and
/// start with.
fn join(pieces: &[(&str, bool)]) -> String {
    let mut out = String::new();
    for (i, (text, prose)) in pieces.iter().enumerate() {
        if i == 0 {
            out.push_str(text);
        } else if *prose {
            out.truncate(out.trim_end().len());
            out.push_str("\n\n");
            out.push_str(text.trim_start());
        } else {
            out.push('\n');
            out.push_str(text);
        }
    }
    out
}

/// The role's brief: its own parts, rendered, joined. `None` when the stack has none rendered.
pub fn brief_text(parts: &[RenderedPart]) -> Option<String> {
    let pieces: Vec<(&str, bool)> = parts
        .iter()
        .filter(|p| p.own)
        .filter_map(|p| p.text.as_deref().map(|t| (t, p.prose)))
        .collect();
    (!pieces.is_empty()).then(|| join(&pieces))
}

/// A session's prompt file: the fixed section, then each part of the stack, the brief in place of the role's own parts
/// (none read without a brief).
pub fn session_text(fixed: &str, parts: &[RenderedPart], brief: Option<&str>) -> String {
    let mut pieces: Vec<(&str, bool)> = vec![(fixed, false)];
    let mut brief_read = false;
    for p in parts {
        if p.own {
            if let (false, Some(b)) = (brief_read, brief) {
                pieces.push((b, false));
            }
            brief_read = true;
        } else if let Some(t) = p.text.as_deref() {
            pieces.push((t, p.prose));
        }
    }
    join(&pieces)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use overlord_db::{Db, testdb};

    use super::{
        Include, PartChange, RenderedPart, brief_text, check_part_change, check_stack, readers_of,
        role_stack, session_text, shipped_stack, stack_problems,
    };
    use crate::profile::Profile;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use crate::swarm::parts::repo_part;

    const KEY: &str = "/w";

    fn world() -> Db {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", 0.0, &WorkspaceFields::default()).unwrap();
        db
    }

    fn ids(stack: &[Include]) -> Vec<&str> {
        stack.iter().map(|i| i.part.as_str()).collect()
    }

    fn refusal(db: &Db, role: Profile, stack: &[Include]) -> String {
        let e = check_stack(db, KEY, role, stack).unwrap_err();
        assert!(e.is_refusal(), "{e:?}");
        e.message().to_owned()
    }

    fn inc(part: &str, off: &[&str]) -> Include {
        Include {
            part: part.to_owned(),
            disabled_rules: off.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    #[test]
    fn every_shipped_stack_holds_the_invariants() {
        let db = world();
        for role in Profile::ALL {
            let stack = role_stack(&db, KEY, role).unwrap();
            assert_eq!(stack, shipped_stack(role));
            check_stack(&db, KEY, role, &stack).unwrap();
        }
        assert_eq!(
            ids(&shipped_stack(Profile::Lead)),
            [
                "common",
                "delegate-to-omp",
                "lead-system",
                "lead-personality"
            ]
        );
        assert_eq!(
            ids(&shipped_stack(Profile::Worker)),
            [
                "common",
                "merge",
                "peers",
                "delivery-basics",
                "delegate-to-omp",
                "worker"
            ]
        );
        assert_eq!(
            ids(&shipped_stack(Profile::Documentalist)),
            ["common", "peers", "documentalist"]
        );
        assert_eq!(
            ids(&shipped_stack(Profile::Reviewer)),
            ["common", "merge", "peers", "delivery-basics", "reviewer"]
        );
        assert_eq!(
            ids(&shipped_stack(Profile::Sweeper)),
            ["common", "merge", "peers", "sweeper"]
        );
        assert_eq!(
            readers_of(&db, KEY, "merge").unwrap(),
            [
                Profile::Worker,
                Profile::Reviewer,
                Profile::Orchestrator,
                Profile::Sweeper
            ]
        );
    }

    /// A rule a shipped part cites by id is one its reader's stack reads: the shared parts carry the worker's rules the
    /// merge procedure, the orchestrator and the Lead System cite, and no part cites a rule only another role reads.
    #[test]
    fn every_shipped_stack_reads_the_rules_its_parts_cite() {
        let db = world();
        for role in Profile::ALL {
            let problems: Vec<String> = stack_problems(&db, KEY, role, &shipped_stack(role))
                .unwrap()
                .into_iter()
                .map(|p| p.detail)
                .collect();
            assert_eq!(problems, Vec::<String>::new(), "{role}");
        }
    }

    #[test]
    fn a_stack_breaking_an_invariant_is_refused_naming_it() {
        let db = world();
        let w = Profile::Worker;
        assert!(
            refusal(
                &db,
                w,
                &[inc("merge", &[]), inc("common", &[]), inc("worker", &[])]
            )
            .contains("open with the common prompt")
        );
        assert!(
            refusal(
                &db,
                w,
                &[inc("common", &[]), inc("merge", &[]), inc("merge", &[])]
            )
            .contains("twice")
        );
        assert!(
            refusal(&db, w, &[inc("common", &[]), inc("reviewer", &[])])
                .contains("the reviewer's own")
        );
        assert!(
            refusal(&db, w, &[inc("common", &["session"]), inc("worker", &[])])
                .contains("identity")
        );
        assert!(
            refusal(&db, w, &[inc("common", &[]), inc("worker", &["nope"])]).contains("`nope`")
        );
        assert!(
            refusal(
                &db,
                Profile::Lead,
                &[
                    inc("common", &[]),
                    inc("lead-system", &[]),
                    inc("merge", &[]),
                    inc("lead-personality", &[])
                ]
            )
            .contains("own parts together")
        );
        check_stack(
            &db,
            KEY,
            w,
            &[inc("common", &["voice"]), inc("worker", &["memory"])],
        )
        .unwrap();
    }

    /// A rule id names one rule of a session's prompt: a change that gives two parts of one stack the same id is refused
    /// for every role reading it, and a template reading a value nothing fills is refused.
    #[test]
    fn a_part_change_colliding_with_a_rule_of_another_part_or_reading_an_unknown_value_is_refused()
    {
        let db = world();
        let mut merge = repo_part("merge").unwrap().shipped_doc().unwrap();
        merge.rules[0].id = "ask".into();
        let e = check_part_change(&db, KEY, "merge", PartChange::Ruled(&merge)).unwrap_err();
        assert!(
            e.message()
                .contains("rule `ask` is in part `merge` and in part `worker`"),
            "{e:?}"
        );
        let mut worker = repo_part("worker").unwrap().shipped_doc().unwrap();
        worker.rules[0].body = "Ask {{ NOBODY }}.".into();
        let e = check_part_change(&db, KEY, "worker", PartChange::Ruled(&worker)).unwrap_err();
        assert!(e.message().contains("{{ NOBODY }}"), "{e:?}");
        check_part_change(
            &db,
            KEY,
            "lead-personality",
            PartChange::Prose("Calm, {{ MAIN }}."),
        )
        .unwrap();
    }

    fn rendered(id: &str, own: bool, prose: bool, text: &str) -> RenderedPart {
        RenderedPart {
            id: id.into(),
            title: id.into(),
            own,
            prose,
            text: Some(text.into()),
        }
    }

    /// Parts read one line apart, a prose part one blank line after the one before it; the brief stands in for the
    /// role's own parts, and none are read without one.
    #[test]
    fn a_prompt_file_is_the_fixed_section_then_each_part_the_brief_in_place_of_the_roles_own() {
        let parts = [
            rendered("common", false, false, "C\n"),
            rendered("lead-system", true, false, "S\n\n"),
            rendered("lead-personality", true, true, "\n  P\n"),
        ];
        let brief = brief_text(&parts).unwrap();
        assert_eq!(brief, "S\n\nP\n");
        assert_eq!(
            session_text("F\n", &parts, Some(&brief)),
            "F\n\nC\n\nS\n\nP\n"
        );
        assert_eq!(session_text("F\n", &parts, None), "F\n\nC\n");
        assert_eq!(brief_text(&parts[..1]), None);
    }
}
