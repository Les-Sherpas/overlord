//! The parts a session's stack is built from (`swarm::stack`): the parts the binary ships (the prompts of
//! `templates/`, Settings → Prompts' session prompts), the parts a workspace makes (`parts`), and each workspace's
//! layer over a part (`part_blocks`, `part_rules`; `overlord_core::prompt_layer`), with one `part_revisions` row per
//! save. Edits are the workspace's (Q1 of the Prompts & Roles study): a layer is read by the sessions of its workspace
//! alone.
//!
//! - A repo part's text is the binary's; a workspace stores only its layer, so a release's change to a rule it never
//!   touched reaches it as is, and one under its edit shows as `base_moved` (the hash the row was written against).
//! - A workspace part has no shipped text: its layer over an empty part is all it is.
//! - Every save writes the layer and appends one revision holding it, in one transaction.
//! - Overlord's peers text (`{{ PEERS_START }}`) is generated and read-only: a save that changes the rule placing it, or
//!   places it anywhere else, is refused ([`peers_touches`]), whichever path writes the layer.

use std::collections::BTreeSet;

use overlord_core::Error;
use overlord_core::json::js_trim;
use overlord_core::prompt_doc::{Example, PromptDoc, Rule};
use overlord_core::prompt_layer::{
    BlockLayer, Layer, Origin, Place, RuleLayer, RuleWhen, apply, apply_prose, delta, delta_prose,
};
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};

use crate::profile::{LEAD_PERSONALITY_PROMPT_ID, Profile};
use crate::prompts::{DEFS, PromptDef, Reach};
use crate::swarm::rules::{digest, rule_hash};

/// The placeholder whose value is overlord's peers text (`swarm::peers`).
pub const PEERS_PLACEHOLDER: &str = "PEERS_START";

/// Whether `template` places overlord's peers text: a mention quoted in `{% raw %}` or the bare word does not.
pub fn places_peers(template: &str) -> bool {
    !overlord_core::template::known_placeholders(
        template,
        &BTreeSet::from([PEERS_PLACEHOLDER.to_owned()]),
    )
    .is_empty()
}

/// Whether `rule` places overlord's peers text, in its body or an example: such a rule is generated, read-only.
pub fn rule_places_peers(rule: &Rule) -> bool {
    places_peers(&rule.body) || rule.examples.iter().any(|e| places_peers(&e.text))
}

/// One touch of overlord's peers text by a workspace layer: what the layer holds there (so a changed touch is a new
/// one), and the refusal naming it.
pub type PeersTouch = (String, String);

/// What `layer`, the workspace's over `part`, does to overlord's peers text, one touch per field: each edit a row
/// makes to the shipped rule placing it (its text, its examples, its flag, switching it off; moving it is none), and
/// each workspace text placing it (a rule's text or examples, a block). Per field, so an edit put back (a `rule clear`
/// dropping the text of an edit that also set examples) only removes a touch.
pub fn peers_touches(part: &str, layer: &Layer) -> Result<BTreeSet<PeersTouch>, Error> {
    let shipped = match repo_part(part) {
        Some(p) if p.kind == Kind::Ruled => p.shipped_doc()?.rules,
        _ => Vec::new(),
    };
    let mut out = BTreeSet::new();
    for r in &layer.rules {
        let id = &r.id;
        if shipped.iter().any(|s| s.id == *id && rule_places_peers(s)) {
            let held = format!(
                "rule `{id}` of part `{part}` holds overlord's generated peers text: it is read-only (delete drops a \
                 workspace edit of it)"
            );
            let edits = [
                r.text.as_ref().map(|t| format!("rule {id} text {t:?}")),
                r.examples
                    .as_ref()
                    .map(|e| format!("rule {id} examples {e:?}")),
                (!r.active).then(|| format!("rule {id} off")),
                r.when.map(|w| format!("rule {id} when {w:?}")),
            ];
            out.extend(edits.into_iter().flatten().map(|k| (k, held.clone())));
            continue;
        }
        let placed = format!(
            "rule `{id}` of part `{part}` would place {{{{ PEERS_START }}}}, overlord's generated peers text: only its \
             shipped rule carries it"
        );
        if let Some(t) = r.text.as_ref().filter(|t| places_peers(t)) {
            out.insert((format!("rule {id} text {t:?}"), placed.clone()));
        }
        if let Some(e) = r
            .examples
            .as_ref()
            .filter(|e| e.iter().any(|e| places_peers(&e.text)))
        {
            out.insert((format!("rule {id} examples {e:?}"), placed));
        }
    }
    for (name, block) in [
        ("header", &layer.header),
        ("footer", &layer.footer),
        ("text", &layer.body),
    ] {
        if let Some(b) = block.as_ref().filter(|b| places_peers(&b.text)) {
            out.insert((
                format!("{name} {:?}", b.text),
                format!(
                    "the {name} of part `{part}` would place {{{{ PEERS_START }}}}, overlord's generated peers text: \
                     only its shipped rule carries it"
                ),
            ));
        }
    }
    Ok(out)
}

/// The common prompt: in every stack, first.
pub const COMMON: &str = "common";
/// The merge procedure.
pub const MERGE: &str = "merge";
/// The peers rule: how a session reaches its verbs and the other sessions. Every stack but the main session's.
pub const PEERS: &str = "peers";
/// What every pull request is held to: the worker's, reviewer's and orchestrator's stacks.
pub const DELIVERY_BASICS: &str = "delivery-basics";
/// What Overlord leaves to omp: the main session's and the worker's stacks.
pub const DELEGATE_TO_OMP: &str = "delegate-to-omp";
/// The rule of the common prompt that carries the session's identity: no role switches it off.
pub const IDENTITY_RULE: &str = "session";

/// What a part's text is: a header, rules and a footer; or one prose text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Ruled,
    Prose,
}

impl Kind {
    pub const fn name(self) -> &'static str {
        match self {
            Kind::Ruled => "ruled",
            Kind::Prose => "prose",
        }
    }
}

/// Who reads a part: every role that includes it, or one role alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Shared,
    Local(Profile),
}

/// One part, the binary's or the workspace's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub scope: Scope,
    /// The binary's text; `None` for a part the workspace made.
    pub shipped: Option<&'static str>,
}

impl Part {
    /// Whether `role` reads this part as its own (a part local to it).
    pub fn own_of(&self, role: Profile) -> bool {
        self.scope == Scope::Local(role)
    }

    /// The shipped part as a doc: empty for a part the workspace made.
    pub fn shipped_doc(&self) -> Result<PromptDoc, Error> {
        match self.shipped {
            None => Ok(PromptDoc {
                header: String::new(),
                rules: Vec::new(),
                footer: String::new(),
            }),
            Some(text) => PromptDoc::parse(text)
                .map_err(|e| Error::internal(format!("the shipped {} prompt: {e}", self.id))),
        }
    }
}

/// The scope of a part the binary ships: the common prompt, the merge procedure, peers, delivery basics and delegate to
/// omp are shared, every other is its role's own.
fn repo_scope(id: &str) -> Option<Scope> {
    match id {
        COMMON | MERGE | PEERS | DELIVERY_BASICS | DELEGATE_TO_OMP => Some(Scope::Shared),
        LEAD_PERSONALITY_PROMPT_ID => Some(Scope::Local(Profile::Lead)),
        _ => Profile::ALL
            .into_iter()
            .find(|p| p.prompt_id() == id)
            .map(Scope::Local),
    }
}

fn repo_part_of(d: &PromptDef) -> Option<Part> {
    if d.reach != Reach::Briefs {
        return None;
    }
    Some(Part {
        id: d.id.to_owned(),
        title: d.title.to_owned(),
        kind: if d.ruled { Kind::Ruled } else { Kind::Prose },
        scope: repo_scope(d.id)?,
        shipped: Some(d.default),
    })
}

/// The part the binary ships under `id`, if any.
pub fn repo_part(id: &str) -> Option<Part> {
    DEFS.iter().find(|d| d.id == id).and_then(repo_part_of)
}

/// Every part the binary ships, in Settings' order.
pub fn repo_parts() -> Vec<Part> {
    DEFS.iter().filter_map(repo_part_of).collect()
}

/// Part `id` of workspace `key`: the binary's, else one the workspace made and has not deleted.
pub fn part(db: &Db, key: &str, id: &str) -> Result<Part, Error> {
    if let Some(p) = repo_part(id) {
        return Ok(p);
    }
    let row = db
        .conn()
        .query_row(
            "SELECT title, scope, role, kind FROM parts WHERE workspace=? AND id=? AND deleted_ts IS NULL",
            [key, id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    let Some((title, scope, role, kind)) = row else {
        return Err(Error::refused(format!(
            "no part `{id}` in {key}: the parts are the shipped prompts and the ones the workspace made"
        )));
    };
    let scope = match (scope.as_str(), role.as_deref().map(Profile::parse)) {
        ("shared", None) => Scope::Shared,
        ("local", Some(Some(role))) => Scope::Local(role),
        _ => {
            return Err(Error::internal(format!(
                "part `{id}` of {key}: scope {scope} with role {role:?}"
            )));
        }
    };
    let kind = match kind.as_str() {
        "ruled" => Kind::Ruled,
        "prose" => Kind::Prose,
        other => {
            return Err(Error::internal(format!(
                "part `{id}` of {key}: kind {other}"
            )));
        }
    };
    Ok(Part {
        id: id.to_owned(),
        title,
        kind,
        scope,
        shipped: None,
    })
}

/// Every part workspace `key` made and has not deleted, oldest first.
pub fn workspace_parts(db: &Db, key: &str) -> Result<Vec<Part>, Error> {
    let ids: Vec<String> = db
        .conn()
        .prepare(
            "SELECT id FROM parts WHERE workspace=? AND deleted_ts IS NULL ORDER BY created_ts, id",
        )?
        .query_map([key], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    ids.iter().map(|id| part(db, key, id)).collect()
}

/// The part a workspace part was forked from, and that part's revision then; none for any other part.
pub fn forked_from(db: &Db, key: &str, id: &str) -> Result<Option<(String, i64)>, Error> {
    let row: Option<(Option<String>, Option<i64>)> = db
        .conn()
        .query_row(
            "SELECT forked_from, forked_rev FROM parts WHERE workspace=? AND id=?",
            [key, id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    Ok(match row {
        Some((Some(from), rev)) => Some((from, rev.unwrap_or(0))),
        _ => None,
    })
}

/// Whether `id` names a part, shipped or made by workspace `key` and not deleted: an id a new part cannot take. A
/// deleted part frees its id ([`insert_part`]).
pub fn part_id_taken(db: &Db, key: &str, id: &str) -> Result<bool, Error> {
    if DEFS.iter().any(|d| d.id == id) {
        return Ok(true);
    }
    Ok(db
        .conn()
        .query_row(
            "SELECT 1 FROM parts WHERE workspace=? AND id=? AND deleted_ts IS NULL",
            [key, id],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// A part workspace `key` makes: its row, with no layer yet.
#[derive(Debug)]
pub struct NewPartRow<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub kind: Kind,
    pub scope: Scope,
    pub forked_from: Option<(&'a str, i64)>,
    pub now: f64,
}

/// Record a part of workspace `key`'s own, in place of a deleted part of the same id: that part's revisions go with
/// it, so the new part's history starts at its own first save. Unchecked: the caller refused a taken id.
pub fn insert_part(db: &Db, key: &str, p: &NewPartRow<'_>) -> Result<(), Error> {
    let (scope, role) = match p.scope {
        Scope::Shared => ("shared", None),
        Scope::Local(role) => ("local", Some(role.name())),
    };
    db.atomically(|| -> Result<(), Error> {
        let c = db.conn();
        let replaced = c.execute(
            "DELETE FROM parts WHERE workspace=? AND id=? AND deleted_ts IS NOT NULL",
            [key, p.id],
        )?;
        if replaced > 0 {
            c.execute(
                "DELETE FROM part_revisions WHERE workspace=? AND part=?",
                [key, p.id],
            )?;
            c.execute(
                "UPDATE parts SET forked_from=NULL, forked_rev=NULL WHERE workspace=? AND forked_from=?",
                [key, p.id],
            )?;
        }
        c.execute(
            "INSERT INTO parts (workspace, id, title, scope, role, kind, forked_from, forked_rev, created_ts)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![
                key,
                p.id,
                p.title,
                scope,
                role,
                p.kind.name(),
                p.forked_from.map(|(from, _)| from),
                p.forked_from.map(|(_, rev)| rev),
                p.now
            ],
        )?;
        Ok(())
    })
}

/// Delete workspace `key`'s part `id`: its row marked deleted, its layer dropped, its revisions kept until a new part
/// takes its id.
pub fn delete_part(db: &Db, key: &str, id: &str, now: f64) -> Result<(), Error> {
    db.atomically(|| -> Result<(), Error> {
        let c = db.conn();
        c.execute(
            "UPDATE parts SET deleted_ts=? WHERE workspace=? AND id=?",
            params![now, key, id],
        )?;
        c.execute(
            "DELETE FROM part_blocks WHERE workspace=? AND part=?",
            [key, id],
        )?;
        c.execute(
            "DELETE FROM part_rules WHERE workspace=? AND part=?",
            [key, id],
        )?;
        Ok(())
    })
}

fn bad_row(what: &str) -> Error {
    Error::internal(format!("part store: {what}"))
}

/// Workspace `key`'s layer over part `part`: empty when it changed nothing.
pub fn load_layer(db: &Db, key: &str, part: &str) -> Result<Layer, Error> {
    let mut layer = Layer::default();
    let mut stmt = db.conn().prepare(
        "SELECT block, text, base_hash, set_ts FROM part_blocks WHERE workspace=? AND part=?",
    )?;
    let blocks = stmt
        .query_map([key, part], |r| {
            Ok((
                r.get::<_, String>(0)?,
                BlockLayer {
                    text: r.get(1)?,
                    base_hash: r.get(2)?,
                    set_ts: r.get(3)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (name, block) in blocks {
        match name.as_str() {
            "header" => layer.header = Some(block),
            "footer" => layer.footer = Some(block),
            "body" => layer.body = Some(block),
            other => return Err(bad_row(&format!("{key} {part}: block {other}"))),
        }
    }
    let mut stmt = db.conn().prepare(
        "SELECT id, origin, text, active, examples, when_flag, after, base_after, base_hash, told_hash, set_ts
           FROM part_rules WHERE workspace=? AND part=? ORDER BY id",
    )?;
    let rows = stmt
        .query_map([key, part], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, f64>(10)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (
        id,
        origin,
        text,
        active,
        examples,
        when,
        after,
        base_after,
        base_hash,
        told_hash,
        set_ts,
    ) in rows
    {
        let origin = Origin::parse(&origin)
            .ok_or_else(|| bad_row(&format!("{key} {part} {id}: origin {origin}")))?;
        let examples = examples
            .map(|e| serde_json::from_str::<Vec<Example>>(&e))
            .transpose()
            .map_err(|e| bad_row(&format!("{key} {part} {id}: examples: {e}")))?;
        let when = when
            .map(|w| {
                RuleWhen::parse(&w).ok_or_else(|| bad_row(&format!("{key} {part} {id}: when {w}")))
            })
            .transpose()?;
        layer.rules.push(RuleLayer {
            origin,
            text,
            active: active == 1,
            examples,
            when,
            place: Place::from_column(after),
            base_after: base_after.map(|b| Place::from_column(Some(b))),
            base_hash,
            told_hash,
            set_ts,
            id,
        });
    }
    Ok(layer)
}

/// Who saved a layer, as its revision records it.
pub const BY_MIGRATION: &str = "migration";

/// Replace workspace `key`'s layer over `part` with `layer` and append the revision holding it, in one transaction.
/// The revision's number. Refused when `layer` touches overlord's peers text in a way the saved one does not
/// ([`peers_touches`]): a touch saved before stays as it is until removed.
pub fn save_layer(
    db: &Db,
    key: &str,
    part: &str,
    layer: &Layer,
    by: &str,
    note: Option<&str>,
    now: f64,
) -> Result<i64, Error> {
    let before = peers_touches(part, &load_layer(db, key, part)?)?;
    if let Some(touch) = peers_touches(part, layer)?.difference(&before).next() {
        return Err(Error::refused(touch.1.clone()));
    }
    let snapshot = serde_json::to_string(layer).map_err(Error::internal)?;
    db.atomically(|| -> Result<i64, Error> {
        let c = db.conn();
        c.execute("DELETE FROM part_blocks WHERE workspace=? AND part=?", [key, part])?;
        c.execute("DELETE FROM part_rules WHERE workspace=? AND part=?", [key, part])?;
        for (name, block) in [("header", &layer.header), ("footer", &layer.footer), ("body", &layer.body)] {
            if let Some(b) = block {
                c.execute(
                    "INSERT INTO part_blocks (workspace, part, block, text, base_hash, set_ts) VALUES (?, ?, ?, ?, ?, ?)",
                    params![key, part, name, b.text, b.base_hash, b.set_ts],
                )?;
            }
        }
        for r in &layer.rules {
            let examples = r
                .examples
                .as_ref()
                .map(serde_json::to_string)
                .transpose()
                .map_err(Error::internal)?;
            c.execute(
                "INSERT INTO part_rules (workspace, part, id, origin, text, active, examples, when_flag, after,
                                         base_after, base_hash, told_hash, set_ts)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![
                    key,
                    part,
                    r.id,
                    r.origin.name(),
                    r.text,
                    i64::from(r.active),
                    examples,
                    r.when.map(RuleWhen::name),
                    r.place.to_column(),
                    r.base_after.as_ref().and_then(Place::to_column),
                    r.base_hash,
                    r.told_hash,
                    r.set_ts,
                ],
            )?;
        }
        let rev: i64 = c.query_row(
            "SELECT coalesce(max(rev), 0) + 1 FROM part_revisions WHERE workspace=? AND part=?",
            [key, part],
            |r| r.get(0),
        )?;
        c.execute(
            "INSERT INTO part_revisions (workspace, part, rev, snapshot, by, note, ts) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![key, part, rev, snapshot, by, note, now],
        )?;
        Ok(rev)
    })
}

/// One revision of a part's layer.
#[derive(Debug, Clone, PartialEq)]
pub struct Revision {
    pub rev: i64,
    pub layer: Layer,
    pub by: String,
    pub note: Option<String>,
    pub ts: f64,
}

/// Every revision of workspace `key`'s layer over `part`, oldest first.
pub fn revisions(db: &Db, key: &str, part: &str) -> Result<Vec<Revision>, Error> {
    let mut stmt = db.conn().prepare(
        "SELECT rev, snapshot, by, note, ts FROM part_revisions WHERE workspace=? AND part=? ORDER BY rev",
    )?;
    let rows = stmt
        .query_map([key, part], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, f64>(4)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    rows.into_iter()
        .map(|(rev, snapshot, by, note, ts)| {
            Ok(Revision {
                rev,
                layer: serde_json::from_str(&snapshot)
                    .map_err(|e| bad_row(&format!("{key} {part} revision {rev}: {e}")))?,
                by,
                note,
                ts,
            })
        })
        .collect()
}

/// The ruled part workspace `key` reads for `part`: the shipped part under its layer.
pub fn effective_doc(db: &Db, key: &str, part: &Part) -> Result<PromptDoc, Error> {
    Ok(apply(&part.shipped_doc()?, &load_layer(db, key, &part.id)?))
}

/// The prose part workspace `key` reads for `part`.
pub fn effective_prose(db: &Db, key: &str, part: &Part) -> Result<String, Error> {
    Ok(apply_prose(
        part.shipped.unwrap_or_default(),
        &load_layer(db, key, &part.id)?,
    ))
}

/// Workspace `key`'s revision of part `id`: its newest save, 0 before any.
pub fn part_revision(db: &Db, key: &str, id: &str) -> Result<i64, Error> {
    Ok(db.conn().query_row(
        "SELECT coalesce(max(rev), 0) FROM part_revisions WHERE workspace=? AND part=?",
        [key, id],
        |r| r.get(0),
    )?)
}

/// One rule of a ruled part as its editor lists it: a switched-off one too, where a session would read it if it were
/// on.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleView {
    /// The rule as the workspace has it: its text, examples and flag.
    pub rule: Rule,
    /// A rule of the shipped part, else one of the workspace's own (a stranded repo row's text included).
    pub origin: Origin,
    pub active: bool,
    /// The shipped rule; none for one of the workspace's own.
    pub shipped: Option<Rule>,
    /// The workspace's row over it; none for a repo rule as shipped.
    pub row: Option<RuleLayer>,
}

/// Every rule of ruled `part` under `layer`, in the order a session would read them were each on.
pub fn rule_views(part: &Part, layer: &Layer) -> Result<Vec<RuleView>, Error> {
    let shipped = part.shipped_doc()?;
    let mut all_on = layer.clone();
    for r in &mut all_on.rules {
        r.active = true;
    }
    Ok(apply(&shipped, &all_on)
        .rules
        .into_iter()
        .map(|rule| {
            let shipped_rule = shipped.rules.iter().find(|s| s.id == rule.id).cloned();
            let row = layer.rule(&rule.id).cloned();
            RuleView {
                origin: if shipped_rule.is_some() {
                    Origin::Repo
                } else {
                    Origin::Workspace
                },
                active: row.as_ref().is_none_or(|r| r.active),
                shipped: shipped_rule,
                row,
                rule,
            }
        })
        .collect())
}

/// The hash a block's row remembers: sha256 of the shipped block's trimmed text.
pub fn block_hash(text: &str) -> String {
    digest(js_trim(text))
}

/// Whether the shipped part moved under `layer`: a block or a rule's text the workspace wrote against another text
/// than this release ships.
pub fn base_moved(part: &Part, layer: &Layer) -> Result<bool, Error> {
    let block_moved = |block: &Option<BlockLayer>, now: &str| {
        block
            .as_ref()
            .and_then(|b| b.base_hash.as_ref())
            .is_some_and(|h| *h != block_hash(now))
    };
    if part.kind == Kind::Prose {
        return Ok(block_moved(&layer.body, part.shipped.unwrap_or_default()));
    }
    let shipped = part.shipped_doc()?;
    Ok(block_moved(&layer.header, &shipped.header)
        || block_moved(&layer.footer, &shipped.footer)
        || layer.rules.iter().any(|r| {
            let Some(base) = &r.base_hash else {
                return false;
            };
            shipped
                .rules
                .iter()
                .find(|s| s.id == r.id)
                .is_some_and(|s| *base != rule_hash(&s.body))
        }))
}

/// The layer that turns `part` into `target` for workspace `key`, written as `old` was where nothing changed: a row
/// or block read as before keeps its hashes and time; a new or changed one is stamped `now` against the shipped text.
pub fn layer_for(part: &Part, old: &Layer, target: &PromptDoc, now: f64) -> Result<Layer, Error> {
    let shipped = part.shipped_doc()?;
    let mut next = delta(&shipped, target);
    let stamp = |block: &mut Option<BlockLayer>, before: &Option<BlockLayer>, repo: &str| {
        if let Some(b) = block.as_mut() {
            match before {
                Some(o) if o.text == b.text => b.clone_from(o),
                _ => {
                    b.base_hash = Some(block_hash(repo));
                    b.set_ts = now;
                }
            }
        }
    };
    stamp(&mut next.header, &old.header, &shipped.header);
    stamp(&mut next.footer, &old.footer, &shipped.footer);
    for r in &mut next.rules {
        let same = old.rule(&r.id).filter(|o| {
            o.origin == r.origin
                && o.text == r.text
                && o.active == r.active
                && o.examples == r.examples
                && o.when == r.when
                && o.place == r.place
        });
        if let Some(o) = same {
            r.base_hash.clone_from(&o.base_hash);
            r.told_hash.clone_from(&o.told_hash);
            r.set_ts = o.set_ts;
        } else {
            r.base_hash = shipped
                .rules
                .iter()
                .find(|s| s.id == r.id)
                .map(|s| rule_hash(&s.body));
            r.set_ts = now;
        }
    }
    Ok(next)
}

/// The prose layer that turns `part` into `target`, keeping `old`'s stamp when the text is the same.
pub fn prose_layer_for(part: &Part, old: &Layer, target: &str, now: f64) -> Layer {
    let shipped = part.shipped.unwrap_or_default();
    let mut next = delta_prose(shipped, target);
    if let Some(b) = next.body.as_mut() {
        match &old.body {
            Some(o) if o.text == b.text => b.clone_from(o),
            _ => {
                b.base_hash = Some(block_hash(shipped));
                b.set_ts = now;
            }
        }
    }
    next
}

/// The newest time a row or block of `layer` was set; none for an empty layer.
pub fn last_set(layer: &Layer) -> Option<f64> {
    layer
        .rules
        .iter()
        .map(|r| r.set_ts)
        .chain(
            [&layer.header, &layer.footer, &layer.body]
                .into_iter()
                .flatten()
                .map(|b| b.set_ts),
        )
        .reduce(f64::max)
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod tests {
    use overlord_core::prompt_layer::{Layer, Origin, Place};
    use overlord_db::{Db, testdb};

    use super::{
        Kind, Scope, base_moved, effective_doc, layer_for, load_layer, part, peers_touches,
        places_peers, prose_layer_for, repo_part, repo_parts, revisions, save_layer,
    };
    use crate::profile::Profile;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    const KEY: &str = "/w";
    const T0: f64 = 1_800_000_000.0;

    fn world() -> Db {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
        init_workspace(&db, "/other", "Other", T0, &WorkspaceFields::default()).unwrap();
        db
    }

    /// A row over the shipped peers rule touches its text once per field it edits: moving it is no touch, and putting
    /// one field back (`rule clear` dropping the text of an edit that also set examples) only removes a touch.
    #[test]
    fn moving_the_peers_rule_does_not_touch_its_text_and_putting_a_field_back_removes_a_touch() {
        let row = |active: bool, text: Option<&str>, examples: bool| {
            overlord_core::prompt_layer::RuleLayer {
                id: "peers".to_owned(),
                origin: Origin::Repo,
                text: text.map(str::to_owned),
                active,
                examples: examples.then(Vec::new),
                when: None,
                place: Place::After("ticket".to_owned()),
                base_after: None,
                base_hash: None,
                told_hash: None,
                set_ts: T0,
            }
        };
        let touches = |r| {
            peers_touches(
                "peers",
                &Layer {
                    rules: vec![r],
                    ..Layer::default()
                },
            )
            .unwrap()
        };
        assert!(touches(row(true, None, false)).is_empty());
        assert_eq!(touches(row(false, None, false)).len(), 1);
        let edited = touches(row(true, Some("{{ PEERS_START }} Edited."), true));
        assert_eq!(edited.len(), 2);
        assert!(touches(row(true, None, true)).is_subset(&edited));
    }

    /// The peers text is overlord's wherever a template places it, and only there: a mention quoted on purpose or the
    /// bare word is not.
    #[test]
    fn a_template_places_the_peers_text_only_through_its_placeholder() {
        for (template, places) in [
            ("{{ PEERS_START }}", true),
            ("1. {{PEERS_START}}\n2. Call slots.", true),
            ("{% raw %}{{ PEERS_START }}{% endraw %}", false),
            ("PEERS_START names the rule", false),
            ("{{ MAIN }} decides.", false),
        ] {
            assert_eq!(places_peers(template), places, "{template}");
        }
    }

    #[test]
    fn the_shipped_parts_are_the_session_prompts_shared_or_their_roles_own() {
        let parts: Vec<(String, Scope, Kind)> = repo_parts()
            .into_iter()
            .map(|p| (p.id, p.scope, p.kind))
            .collect();
        assert_eq!(
            parts,
            [
                ("common".into(), Scope::Shared, Kind::Ruled),
                ("merge".into(), Scope::Shared, Kind::Ruled),
                ("peers".into(), Scope::Shared, Kind::Ruled),
                ("delivery-basics".into(), Scope::Shared, Kind::Ruled),
                ("delegate-to-omp".into(), Scope::Shared, Kind::Ruled),
                (
                    "lead-system".into(),
                    Scope::Local(Profile::Lead),
                    Kind::Ruled
                ),
                (
                    "lead-personality".into(),
                    Scope::Local(Profile::Lead),
                    Kind::Prose
                ),
                ("worker".into(), Scope::Local(Profile::Worker), Kind::Ruled),
                (
                    "documentalist".into(),
                    Scope::Local(Profile::Documentalist),
                    Kind::Ruled
                ),
                (
                    "reviewer".into(),
                    Scope::Local(Profile::Reviewer),
                    Kind::Ruled
                ),
                (
                    "orchestrator".into(),
                    Scope::Local(Profile::Orchestrator),
                    Kind::Ruled
                ),
                (
                    "sweeper".into(),
                    Scope::Local(Profile::Sweeper),
                    Kind::Ruled
                ),
            ]
        );
        assert!(repo_part("voice").is_none());
    }

    /// A save writes the workspace's layer alone, reads back as saved, and appends one revision each time.
    #[test]
    fn a_saved_layer_reads_back_in_its_workspace_alone_with_one_revision_per_save() {
        let db = world();
        let worker = repo_part("worker").unwrap();
        let mut target = worker.shipped_doc().unwrap();
        target.rules.retain(|r| r.id != "memory");
        target.rules[0].body = "Edited ask.".into();
        target.header = "A header of mine.".into();
        let layer = layer_for(
            &worker,
            &load_layer(&db, KEY, "worker").unwrap(),
            &target,
            T0,
        )
        .unwrap();
        assert_eq!(
            save_layer(&db, KEY, "worker", &layer, "user", None, T0).unwrap(),
            1
        );
        assert_eq!(load_layer(&db, KEY, "worker").unwrap(), layer);
        assert_eq!(effective_doc(&db, KEY, &worker).unwrap(), target);
        assert!(load_layer(&db, "/other", "worker").unwrap().is_empty());
        assert_eq!(
            effective_doc(&db, "/other", &worker).unwrap(),
            worker.shipped_doc().unwrap()
        );
        assert_eq!(
            save_layer(
                &db,
                KEY,
                "worker",
                &Layer::default(),
                "user",
                Some("reset"),
                T0 + 1.0
            )
            .unwrap(),
            2
        );
        let revs = revisions(&db, KEY, "worker").unwrap();
        assert_eq!(revs.iter().map(|r| r.rev).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(revs[0].layer, layer);
        assert!(revs[1].layer.is_empty() && revs[1].note.as_deref() == Some("reset"));
    }

    /// A row read as before keeps when it was set and against what; a changed one is stamped anew.
    #[test]
    fn saving_the_same_text_again_keeps_each_unchanged_rows_stamp() {
        let db = world();
        let worker = repo_part("worker").unwrap();
        let mut target = worker.shipped_doc().unwrap();
        target.rules[0].body = "Edited ask.".into();
        let first = layer_for(&worker, &Layer::default(), &target, T0).unwrap();
        save_layer(&db, KEY, "worker", &first, "user", None, T0).unwrap();
        target.rules[1].body = "Edited ticket.".into();
        let second = layer_for(
            &worker,
            &load_layer(&db, KEY, "worker").unwrap(),
            &target,
            T0 + 5.0,
        )
        .unwrap();
        assert_eq!(second.rule("ask").unwrap().set_ts, T0);
        assert_eq!(second.rule("ticket").unwrap().set_ts, T0 + 5.0);
        assert_eq!(second.rule("ticket").unwrap().origin, Origin::Repo);
        assert_eq!(second.rule("ticket").unwrap().place, Place::Shipped);
        assert!(!base_moved(&worker, &second).unwrap());
        let mut stale = second;
        stale.rules[0].base_hash = Some("an older text".into());
        assert!(base_moved(&worker, &stale).unwrap());
    }

    /// A prose part's text is no ruled doc: whether its shipped text moved under the workspace's reads its body alone.
    #[test]
    fn a_prose_parts_base_moved_reads_its_body_alone() {
        let personality = repo_part("lead-personality").unwrap();
        let mine = prose_layer_for(&personality, &Layer::default(), "Calm.", T0);
        assert!(!base_moved(&personality, &mine).unwrap());
        let mut stale = mine;
        if let Some(b) = stale.body.as_mut() {
            b.base_hash = Some("an older text".into());
        }
        assert!(base_moved(&personality, &stale).unwrap());
    }

    #[test]
    fn a_part_the_workspace_never_made_is_refused_naming_it() {
        let db = world();
        let e = part(&db, KEY, "nope").unwrap_err();
        assert!(e.is_refusal() && e.message().contains("`nope`"), "{e:?}");
        db.conn()
            .execute(
                "INSERT INTO parts (workspace, id, title, scope, role, kind, created_ts) VALUES (?, 'mine', 'Mine', 'local', 'reviewer', 'ruled', 0)",
                [KEY],
            )
            .unwrap();
        let mine = part(&db, KEY, "mine").unwrap();
        assert_eq!(mine.scope, Scope::Local(Profile::Reviewer));
        assert!(mine.shipped.is_none() && mine.shipped_doc().unwrap().rules.is_empty());
        assert!(part(&db, "/other", "mine").is_err());
    }
}
