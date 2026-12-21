//! Every write the Prompts API makes to a workspace's parts and role stacks, and its preview. One write path: a write
//! runs in one transaction that refuses it when it brings a problem (`stack::ProblemKind`, a dangling reference only
//! warned of) to any role's stack that it did not have, and a preview runs the same write in a transaction it rolls
//! back, reading what it would change: each role's prompt before and after, who reads it, and the problems it brings.
//!
//! A write restates what its preview showed ([`Confirm`]): the part's revision and the roles reading it, or the role's
//! stack revision. Either moved since: [`EditError::Moved`], and the preview is to be read again.

use std::collections::{BTreeMap, BTreeSet};

use overlord_core::Error;
use overlord_core::json::js_trim;
use overlord_core::prompt_doc::{Example, PromptDoc, Rule, has_tag_line, is_rule_id};
use overlord_core::prompt_layer::{
    BlockLayer, Layer, Origin, Place, RuleLayer, RuleWhen, delta, delta_prose, shipped_place,
};
use overlord_db::Db;
use similar::TextDiff;

use crate::profile::Profile;
use crate::store::sessions::{
    ListOptions, ListScope, list_sessions, main_session, sessions, standing_sessions,
};
use crate::swarm::assembly::role_text;
use crate::swarm::parts::{
    COMMON, IDENTITY_RULE, Kind, NewPartRow, Part, RuleView, Scope, block_hash, delete_part,
    effective_doc, effective_prose, insert_part, load_layer, part, part_id_taken, part_revision,
    prose_layer_for, revisions, rule_views, save_layer,
};
use crate::swarm::rules::{FRAME, RuleDiff, diff_rules, rule_hash, rule_map};
use crate::swarm::stack::{
    Include, Problem, role_of, role_stack, save_stack, stack_problems, stack_revision,
};

/// Why a write did not land: what its preview showed moved, or anything else (a refusal in words, a missing part).
#[derive(Debug, Clone, PartialEq)]
pub enum EditError {
    Moved(String),
    Core(Error),
}

impl From<Error> for EditError {
    fn from(e: Error) -> EditError {
        EditError::Core(e)
    }
}

impl From<rusqlite::Error> for EditError {
    fn from(e: rusqlite::Error) -> EditError {
        EditError::Core(e.into())
    }
}

/// What a write restates of its preview: the revision it edits over and the roles its change reaches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirm {
    pub revision: i64,
    pub roles: Vec<Profile>,
}

/// The confirm a write to part `id` of workspace `key` takes now: its revision and the roles reading it.
pub fn part_confirm(db: &Db, key: &str, id: &str) -> Result<Confirm, Error> {
    Ok(Confirm {
        revision: part_revision(db, key, id)?,
        roles: crate::swarm::stack::readers_of(db, key, id)?,
    })
}

/// The confirm a write to `role`'s stack takes now: the stack's revision and the role.
pub fn stack_confirm(db: &Db, key: &str, role: Profile) -> Result<Confirm, Error> {
    Ok(Confirm {
        revision: stack_revision(db, key, role)?,
        roles: vec![role],
    })
}

fn names(roles: &[Profile]) -> String {
    let names: Vec<&str> = roles.iter().map(|r| r.name()).collect();
    format!("[{}]", names.join(", "))
}

/// Refuse a write whose confirm is not `now`'s, naming both.
fn hold_to(what: &str, now: &Confirm, sent: &Confirm) -> Result<(), EditError> {
    let same_roles = now.roles.iter().collect::<BTreeSet<_>>() == sent.roles.iter().collect();
    if now.revision == sent.revision && same_roles {
        return Ok(());
    }
    Err(EditError::Moved(format!(
        "{what} moved since its preview: revision {} read by {} (the preview showed revision {} read by {}); preview it again",
        now.revision,
        names(&now.roles),
        sent.revision,
        names(&sent.roles)
    )))
}

/// The part `id` of workspace `key`; 404 when it has none.
pub fn find_part(db: &Db, key: &str, id: &str) -> Result<Part, Error> {
    part(db, key, id).map_err(|e| {
        if e.is_refusal() {
            Error::NotFound(e.message().to_owned())
        } else {
            e
        }
    })
}

/// A block of a ruled part.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuledBlock {
    Header,
    Footer,
}

impl RuledBlock {
    pub const fn name(self) -> &'static str {
        match self {
            RuledBlock::Header => "header",
            RuledBlock::Footer => "footer",
        }
    }

    /// This block's text in `doc`.
    fn text_of(self, doc: &PromptDoc) -> &String {
        match self {
            RuledBlock::Header => &doc.header,
            RuledBlock::Footer => &doc.footer,
        }
    }

    /// This block's row in a workspace layer: `None` reads the repository's text.
    fn row_of(self, layer: &mut Layer) -> &mut Option<BlockLayer> {
        match self {
            RuledBlock::Header => &mut layer.header,
            RuledBlock::Footer => &mut layer.footer,
        }
    }
}

/// A rule a workspace adds to a ruled part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRule {
    pub id: String,
    pub text: String,
    pub examples: Vec<Example>,
    pub when: RuleWhen,
    pub place: Place,
}

/// What an edit of one rule changes; a `None` keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RulePatch {
    pub text: Option<String>,
    pub examples: Option<Vec<Example>>,
    pub active: Option<bool>,
    pub when: Option<RuleWhen>,
    pub place: Option<Place>,
}

/// Rules or a block of a part moved into a new shared part, read by `roles` at their 1-based positions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Promote {
    pub id: String,
    pub title: String,
    pub rules: Vec<String>,
    pub block: Option<RuledBlock>,
    pub roles: Vec<(Profile, usize)>,
}

/// One write to an existing part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PartOp {
    /// A ruled part's header or footer: the workspace's text.
    SetBlock {
        block: RuledBlock,
        text: String,
    },
    /// A ruled part's header or footer: the shipped one again.
    ResetBlock {
        block: RuledBlock,
    },
    /// A prose part's text.
    SetBody {
        text: String,
    },
    /// A prose part's shipped text again.
    ResetBody,
    AddRule(NewRule),
    EditRule {
        rule: String,
        patch: RulePatch,
    },
    /// A workspace rule deleted; a repo rule's edit dropped.
    DeleteRule {
        rule: String,
    },
    /// The layer of revision `rev`, saved as a new revision.
    Restore {
        rev: i64,
    },
    /// Rule `rule` as revision `rev` had it, the rest of the part as it is now: the workspace's row over it then, or
    /// none (a repo rule as shipped, a rule of the workspace's own not yet written), saved as a new revision.
    RestoreRule {
        rule: String,
        rev: i64,
    },
    /// A shipped part as shipped: its layer emptied, as a new revision.
    Reset,
    /// A copy of a shared part, local to `role`, which reads it right before its own parts: in the part's place when the
    /// part was read there.
    Fork {
        role: Profile,
    },
    Promote(Promote),
    /// A part the workspace made, deleted: every stack reading it no longer does; its history is kept until a new part
    /// takes its id.
    Delete,
}

/// A part a workspace makes: empty, shared, read by `roles` at their 1-based positions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPart {
    pub id: String,
    pub title: String,
    pub kind: Kind,
    pub roles: Vec<(Profile, usize)>,
}

/// What a write left: the part it is about (a fork's or a promotion's new one) and that part's revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub part: String,
    pub revision: i64,
}

/// Who saves and why, as the revision records it.
#[derive(Debug, Clone, Copy)]
pub struct By<'a> {
    pub by: &'a str,
    pub note: Option<&'a str>,
    pub now: f64,
}

fn refused(message: String) -> EditError {
    EditError::Core(Error::refused(message))
}

fn check_text(what: &str, text: &str, may_be_empty: bool) -> Result<(), EditError> {
    if !may_be_empty && js_trim(text).is_empty() {
        return Err(refused(format!("{what} needs text")));
    }
    if has_tag_line(text) {
        return Err(refused(format!(
            "{what} carries no <rule> or <example> tag lines: the renderer adds them"
        )));
    }
    Ok(())
}

fn check_examples(rule: &str, examples: &[Example]) -> Result<(), EditError> {
    for e in examples {
        check_text(&format!("an example of rule `{rule}`"), &e.text, false)?;
    }
    Ok(())
}

fn check_part_id(db: &Db, key: &str, id: &str) -> Result<(), EditError> {
    if !is_rule_id(id) || id.contains('.') {
        return Err(refused(format!(
            "`{id}` is no part id: lowercase words joined by hyphens"
        )));
    }
    if part_id_taken(db, key, id)? {
        return Err(refused(format!(
            "`{id}` is taken: a shipped prompt's id, or a part this workspace made and has not deleted"
        )));
    }
    Ok(())
}

fn ruled(p: &Part) -> Result<(), EditError> {
    if p.kind == Kind::Prose {
        return Err(refused(format!(
            "part `{}` is prose: it has no header, footer or rules, only its text",
            p.id
        )));
    }
    Ok(())
}

fn sort_rows(layer: &mut Layer) {
    layer.rules.sort_by(|a, b| a.id.cmp(&b.id));
}

/// A rule's place, checked against the rules of its part.
fn check_place(views: &[RuleView], rule: &str, place: &Place) -> Result<(), EditError> {
    if let Place::After(after) = place
        && (after == rule || !views.iter().any(|v| v.rule.id == *after))
    {
        return Err(refused(format!(
            "rule `{rule}` cannot read after `{after}`: no other rule of the part has that id"
        )));
    }
    Ok(())
}

/// Insert `part` into `role`'s stack at its 1-based `position`, after the common prompt.
fn include_at(
    db: &Db,
    key: &str,
    role: Profile,
    part: &str,
    position: usize,
    by: &By<'_>,
) -> Result<(), EditError> {
    let mut stack = role_stack(db, key, role)?;
    if position < 2 || position > stack.len() + 1 {
        return Err(refused(format!(
            "the {role} stack has {} parts, the common prompt first: a new part reads at position 2 to {}",
            stack.len(),
            stack.len() + 1
        )));
    }
    stack.insert(
        position - 1,
        Include {
            part: part.to_owned(),
            disabled_rules: Vec::new(),
        },
    );
    save_stack(db, key, role, Some(&stack), by.by, by.now)?;
    Ok(())
}

/// A layer built from a whole doc over an empty shipped part (a workspace part's), each row stamped `now`.
fn fresh_layer(doc: &PromptDoc, now: f64) -> Layer {
    let empty = PromptDoc {
        header: String::new(),
        rules: Vec::new(),
        footer: String::new(),
    };
    let mut layer = delta(&empty, doc);
    for b in [&mut layer.header, &mut layer.footer].into_iter().flatten() {
        b.set_ts = now;
    }
    for r in &mut layer.rules {
        r.set_ts = now;
    }
    layer
}

/// A patch's `text` on `row` over the `shipped` rule: none when it is the shipped body.
fn patch_text(row: &mut RuleLayer, shipped: Option<&Rule>, text: &str) {
    match shipped {
        Some(s) if s.body == text => {
            row.text = None;
            row.base_hash = None;
        }
        _ => {
            row.text = Some(text.to_owned());
            row.base_hash = shipped.map(|s| rule_hash(&s.body));
        }
    }
    row.told_hash = None;
}

/// A patch's `examples` on `row` over the `shipped` rule: none when they are the shipped ones, or none at all for a
/// rule of the workspace's own.
fn patch_examples(row: &mut RuleLayer, shipped: Option<&Rule>, examples: &[Example]) {
    row.examples = match shipped {
        Some(s) if s.examples == examples => None,
        None if examples.is_empty() => None,
        _ => Some(examples.to_vec()),
    };
}

/// A patch's `when` on `row` over the `shipped` rule: none when it is the shipped flag, or always for a rule of the
/// workspace's own.
fn patch_when(row: &mut RuleLayer, shipped: Option<&Rule>, when: RuleWhen) {
    row.when = match shipped {
        Some(s) if RuleWhen::of(s.when) == when => None,
        None if when == RuleWhen::Always => None,
        _ => Some(when),
    };
}

/// The rows of `old` and `p`'s shipped part a [`PartOp::EditRule`] patch leaves; the row removed when it no longer
/// changes the shipped rule.
fn patch_rule(
    p: &Part,
    layer: &mut Layer,
    views: &[RuleView],
    rule: &str,
    patch: &RulePatch,
    now: f64,
) -> Result<(), EditError> {
    let view = views
        .iter()
        .find(|v| v.rule.id == rule)
        .ok_or_else(|| Error::NotFound(format!("part `{}` has no rule `{rule}`", p.id)))?;
    let shipped = view.shipped.as_ref();
    let mut row = view.row.clone().unwrap_or_else(|| RuleLayer {
        id: rule.to_owned(),
        origin: Origin::Repo,
        text: None,
        active: true,
        examples: None,
        when: None,
        place: Place::Shipped,
        base_after: None,
        base_hash: None,
        told_hash: None,
        set_ts: now,
    });
    if let Some(text) = &patch.text {
        check_text(&format!("rule `{rule}`"), text, false)?;
        patch_text(&mut row, shipped, text);
    }
    if let Some(examples) = &patch.examples {
        check_examples(rule, examples)?;
        patch_examples(&mut row, shipped, examples);
    }
    if let Some(active) = patch.active {
        if !active && p.id == COMMON && rule == IDENTITY_RULE {
            return Err(refused(format!(
                "rule `{IDENTITY_RULE}` of the common prompt carries the session's identity: it is never switched off"
            )));
        }
        row.active = active;
    }
    if let Some(when) = patch.when {
        patch_when(&mut row, shipped, when);
    }
    if let Some(place) = &patch.place {
        check_place(views, rule, place)?;
        row.place = place.clone();
    }
    if let Some(s) = shipped
        && row.base_after.is_none()
    {
        row.base_after = shipped_place(&p.shipped_doc()?, &s.id);
    }
    row.set_ts = now;
    layer.rules.retain(|r| r.id != rule);
    let as_shipped = row.origin == Origin::Repo
        && row.text.is_none()
        && row.examples.is_none()
        && row.when.is_none()
        && row.active
        && row.place == Place::Shipped;
    if !as_shipped {
        layer.rules.push(row);
    }
    sort_rows(layer);
    Ok(())
}

/// The layer `p` held at revision `rev`.
fn layer_at(db: &Db, key: &str, p: &Part, rev: i64) -> Result<Layer, Error> {
    Ok(revisions(db, key, &p.id)?
        .into_iter()
        .find(|r| r.rev == rev)
        .ok_or_else(|| Error::NotFound(format!("part `{}` has no revision {rev}", p.id)))?
        .layer)
}

/// [`PartOp::SetBlock`]: the ruled part's `block` reads `text`; no row when that is the shipped text.
fn set_block(
    p: &Part,
    layer: &mut Layer,
    block: RuledBlock,
    text: &str,
    now: f64,
) -> Result<(), EditError> {
    ruled(p)?;
    check_text(&format!("the {}", block.name()), text, true)?;
    let shipped = p.shipped_doc()?;
    let repo = block.text_of(&shipped);
    *block.row_of(layer) = (text != repo).then(|| BlockLayer {
        text: text.to_owned(),
        base_hash: p.shipped.map(|_| block_hash(repo)),
        set_ts: now,
    });
    Ok(())
}

/// [`PartOp::AddRule`]: a rule of the workspace's own, refused when its id, text, examples or place are not valid or
/// the part already has that rule.
fn add_rule(p: &Part, layer: &mut Layer, r: &NewRule, now: f64) -> Result<(), EditError> {
    ruled(p)?;
    if !is_rule_id(&r.id) {
        return Err(refused(format!(
            "`{}` is no rule id: lowercase words, a dot for a role's rules",
            r.id
        )));
    }
    check_text(&format!("rule `{}`", r.id), &r.text, false)?;
    check_examples(&r.id, &r.examples)?;
    let views = rule_views(p, layer)?;
    if views.iter().any(|v| v.rule.id == r.id) || layer.rule(&r.id).is_some() {
        return Err(refused(format!(
            "part `{}` already has a rule `{}`: edit it instead",
            p.id, r.id
        )));
    }
    check_place(&views, &r.id, &r.place)?;
    layer.rules.push(RuleLayer {
        id: r.id.clone(),
        origin: Origin::Workspace,
        text: Some(r.text.clone()),
        active: true,
        examples: (!r.examples.is_empty()).then(|| r.examples.clone()),
        when: (r.when != RuleWhen::Always).then_some(r.when),
        place: r.place.clone(),
        base_after: None,
        base_hash: None,
        told_hash: None,
        set_ts: now,
    });
    sort_rows(layer);
    Ok(())
}

/// [`PartOp::DeleteRule`]: the rule's row goes; refused when the part has no such rule.
fn delete_rule(p: &Part, layer: &mut Layer, rule: &str) -> Result<(), EditError> {
    ruled(p)?;
    if !rule_views(p, layer)?.iter().any(|v| v.rule.id == rule) && layer.rule(rule).is_none() {
        return Err(Error::NotFound(format!("part `{}` has no rule `{rule}`", p.id)).into());
    }
    layer.rules.retain(|r| r.id != rule);
    Ok(())
}

/// [`PartOp::RestoreRule`]: the rule's row as revision `rev` held it, stamped `now`; no row when it had none. Refused
/// when the rule is neither in the part now nor in that revision.
fn restore_rule(
    db: &Db,
    key: &str,
    p: &Part,
    layer: &mut Layer,
    rule: &str,
    rev: i64,
    now: f64,
) -> Result<(), EditError> {
    ruled(p)?;
    let then = layer_at(db, key, p, rev)?;
    let known = |l: &Layer| -> Result<bool, Error> {
        Ok(rule_views(p, l)?.iter().any(|v| v.rule.id == rule))
    };
    if !known(&then)? && !known(layer)? {
        return Err(Error::NotFound(format!(
            "part `{}` has no rule `{rule}`, now or in revision {rev}",
            p.id
        ))
        .into());
    }
    layer.rules.retain(|r| r.id != rule);
    if let Some(row) = then.rule(rule) {
        layer.rules.push(RuleLayer {
            set_ts: now,
            ..row.clone()
        });
    }
    sort_rows(layer);
    Ok(())
}

/// The new layer of `p` for a layer-only op; `None` for an op that is not one.
fn next_layer(
    db: &Db,
    key: &str,
    p: &Part,
    op: &PartOp,
    now: f64,
) -> Result<Option<Layer>, EditError> {
    let mut layer = load_layer(db, key, &p.id)?;
    match op {
        PartOp::SetBlock { block, text } => set_block(p, &mut layer, *block, text, now)?,
        PartOp::ResetBlock { block } => {
            ruled(p)?;
            *block.row_of(&mut layer) = None;
        }
        PartOp::SetBody { text } => {
            if p.kind != Kind::Prose {
                return Err(refused(format!(
                    "part `{}` is ruled: edit its header, footer and rules",
                    p.id
                )));
            }
            layer = prose_layer_for(p, &layer, text, now);
        }
        PartOp::ResetBody => layer.body = None,
        PartOp::AddRule(r) => add_rule(p, &mut layer, r, now)?,
        PartOp::EditRule { rule, patch } => {
            ruled(p)?;
            let views = rule_views(p, &layer)?;
            patch_rule(p, &mut layer, &views, rule, patch, now)?;
        }
        PartOp::DeleteRule { rule } => delete_rule(p, &mut layer, rule)?,
        PartOp::Restore { rev } => layer = layer_at(db, key, p, *rev)?,
        PartOp::RestoreRule { rule, rev } => restore_rule(db, key, p, &mut layer, rule, *rev, now)?,
        PartOp::Reset => {
            if p.shipped.is_none() {
                return Err(refused(format!(
                    "part `{}` is this workspace's own: it has no shipped text to reset to",
                    p.id
                )));
            }
            layer = Layer::default();
        }
        PartOp::Fork { .. } | PartOp::Promote(_) | PartOp::Delete => return Ok(None),
    }
    Ok(Some(layer))
}

fn default_note(op: &PartOp) -> Option<String> {
    match op {
        PartOp::Restore { rev } => Some(format!("restore of revision {rev}")),
        PartOp::RestoreRule { rule, rev } => {
            Some(format!("restore of rule {rule} from revision {rev}"))
        }
        PartOp::Reset => Some("reset to shipped".to_owned()),
        _ => None,
    }
}

/// `op` on part `p`, unchecked: what [`run_part_op`] and [`preview_part_op`] both run.
fn write_op(db: &Db, key: &str, p: &Part, op: &PartOp, by: &By<'_>) -> Result<Done, EditError> {
    if let Some(layer) = next_layer(db, key, p, op, by.now)? {
        let note = by.note.map(str::to_owned).or_else(|| default_note(op));
        let revision = save_layer(db, key, &p.id, &layer, by.by, note.as_deref(), by.now)?;
        return Ok(Done {
            part: p.id.clone(),
            revision,
        });
    }
    match op {
        PartOp::Fork { role } => fork(db, key, p, *role, by),
        PartOp::Promote(promote) => promote_rules(db, key, p, promote, by),
        PartOp::Delete => {
            if p.shipped.is_some() {
                return Err(refused(format!(
                    "part `{}` is shipped: it is never deleted; reset it, or take it out of a role's stack",
                    p.id
                )));
            }
            for role in crate::swarm::stack::readers_of(db, key, &p.id)? {
                let mut stack = role_stack(db, key, role)?;
                stack.retain(|i| i.part != p.id);
                save_stack(db, key, role, Some(&stack), by.by, by.now)?;
            }
            delete_part(db, key, &p.id, by.now)?;
            Ok(Done {
                part: p.id.clone(),
                revision: part_revision(db, key, &p.id)?,
            })
        }
        _ => Err(Error::internal("a layer op without a layer").into()),
    }
}

fn fork(db: &Db, key: &str, p: &Part, role: Profile, by: &By<'_>) -> Result<Done, EditError> {
    if p.id == COMMON {
        return Err(refused(
            "the common prompt carries the session's identity and the fixed section: it is never forked; switch its \
             rules off for the role instead"
                .to_owned(),
        ));
    }
    if let Scope::Local(owner) = p.scope {
        return Err(refused(format!(
            "part `{}` is already the {owner}'s own: edit it",
            p.id
        )));
    }
    let mut stack = role_stack(db, key, role)?;
    let Some(at) = stack.iter().position(|i| i.part == p.id) else {
        return Err(refused(format!(
            "the {role} stack does not read part `{}`: there is nothing to fork for it",
            p.id
        )));
    };
    let id = format!("{}-{}", p.id, role.name());
    check_part_id(db, key, &id)?;
    let from_rev = part_revision(db, key, &p.id)?;
    insert_part(
        db,
        key,
        &NewPartRow {
            id: &id,
            title: &format!("{} for {role}", p.title),
            kind: p.kind,
            scope: Scope::Local(role),
            forked_from: Some((&p.id, from_rev)),
            now: by.now,
        },
    )?;
    let off = stack
        .get(at)
        .map_or_else(Vec::new, |i| i.disabled_rules.clone());
    let layer = match p.kind {
        Kind::Prose => {
            let mut layer = delta_prose("", &effective_prose(db, key, p)?);
            if let Some(b) = layer.body.as_mut() {
                b.set_ts = by.now;
            }
            layer
        }
        Kind::Ruled => {
            let source = load_layer(db, key, &p.id)?;
            let views = rule_views(p, &source)?;
            let effective = effective_doc(db, key, p)?;
            let doc = PromptDoc {
                header: effective.header,
                rules: views.iter().map(|v| v.rule.clone()).collect(),
                footer: effective.footer,
            };
            let mut layer = fresh_layer(&doc, by.now);
            for r in &mut layer.rules {
                r.active =
                    views.iter().any(|v| v.rule.id == r.id && v.active) && !off.contains(&r.id);
            }
            layer
        }
    };
    let note = by.note.map_or_else(
        || format!("fork of {} at revision {from_rev}", p.id),
        str::to_owned,
    );
    let revision = save_layer(db, key, &id, &layer, by.by, Some(&note), by.now)?;
    stack.remove(at);
    let own = stack
        .iter()
        .map(|i| part(db, key, &i.part).map(|q| q.own_of(role)))
        .collect::<Result<Vec<bool>, Error>>()?;
    // The copy is the role's own: it joins the role's own parts, so the brief stays one text. A shared part read right
    // before them is copied in place.
    let to = own.iter().position(|o| *o).unwrap_or(at);
    stack.insert(
        to,
        Include {
            part: id.clone(),
            disabled_rules: Vec::new(),
        },
    );
    save_stack(db, key, role, Some(&stack), by.by, by.now)?;
    Ok(Done { part: id, revision })
}

fn promote_rules(
    db: &Db,
    key: &str,
    p: &Part,
    promote: &Promote,
    by: &By<'_>,
) -> Result<Done, EditError> {
    ruled(p)?;
    if promote.rules.is_empty() && promote.block.is_none() {
        return Err(refused(
            "a promotion moves rules, the header or the footer: name at least one".to_owned(),
        ));
    }
    check_part_id(db, key, &promote.id)?;
    if js_trim(&promote.title).is_empty() {
        return Err(refused("a part needs a title".to_owned()));
    }
    let mut source = load_layer(db, key, &p.id)?;
    let views = rule_views(p, &source)?;
    for id in &promote.rules {
        if !views.iter().any(|v| v.rule.id == *id) {
            return Err(Error::NotFound(format!("part `{}` has no rule `{id}`", p.id)).into());
        }
    }
    let doc = promotion_doc(db, key, p, promote, &views)?;
    insert_part(
        db,
        key,
        &NewPartRow {
            id: &promote.id,
            title: js_trim(&promote.title),
            kind: Kind::Ruled,
            scope: Scope::Shared,
            forked_from: None,
            now: by.now,
        },
    )?;
    let note = by
        .note
        .map_or_else(|| format!("promoted from {}", p.id), str::to_owned);
    let revision = save_layer(
        db,
        key,
        &promote.id,
        &fresh_layer(&doc, by.now),
        by.by,
        Some(&note),
        by.now,
    )?;
    retire_promoted_from_source(p, promote, &views, &mut source, by.now)?;
    let note = by
        .note
        .map_or_else(|| format!("promoted to {}", promote.id), str::to_owned);
    save_layer(db, key, &p.id, &source, by.by, Some(&note), by.now)?;
    for (role, position) in &promote.roles {
        include_at(db, key, *role, &promote.id, *position, by)?;
    }
    Ok(Done {
        part: promote.id.clone(),
        revision,
    })
}

/// The promoted part's document: the promoted rules as `p` reads them, and the promoted block's effective text.
fn promotion_doc(
    db: &Db,
    key: &str,
    p: &Part,
    promote: &Promote,
    views: &[RuleView],
) -> Result<PromptDoc, Error> {
    let effective = effective_doc(db, key, p)?;
    let promoted_block = |b: RuledBlock| {
        if promote.block == Some(b) {
            b.text_of(&effective).clone()
        } else {
            String::new()
        }
    };
    Ok(PromptDoc {
        header: promoted_block(RuledBlock::Header),
        rules: views
            .iter()
            .filter(|v| promote.rules.contains(&v.rule.id))
            .map(|v| v.rule.clone())
            .collect(),
        footer: promoted_block(RuledBlock::Footer),
    })
}

/// Takes what was promoted out of `p`'s workspace layer `source`: a workspace rule is dropped, a repository rule is
/// turned off, and the promoted block reads empty (no row when the repository's text is already empty).
fn retire_promoted_from_source(
    p: &Part,
    promote: &Promote,
    views: &[RuleView],
    source: &mut Layer,
    now: f64,
) -> Result<(), EditError> {
    for v in views.iter().filter(|v| promote.rules.contains(&v.rule.id)) {
        match v.origin {
            Origin::Workspace => source.rules.retain(|r| r.id != v.rule.id),
            Origin::Repo => patch_rule(
                p,
                source,
                views,
                &v.rule.id,
                &RulePatch {
                    active: Some(false),
                    ..RulePatch::default()
                },
                now,
            )?,
        }
    }
    if let Some(block) = promote.block {
        let shipped = p.shipped_doc()?;
        let repo = block.text_of(&shipped);
        *block.row_of(source) = (!repo.is_empty()).then(|| BlockLayer {
            text: String::new(),
            base_hash: p.shipped.map(|_| block_hash(repo)),
            set_ts: now,
        });
    }
    Ok(())
}

/// Every problem of every role's stack in workspace `key`, role by role, each stack's in the order its checks meet them.
fn all_problems(db: &Db, key: &str) -> Result<Vec<Problem>, Error> {
    let mut out = Vec::new();
    for role in Profile::ALL {
        out.extend(stack_problems(db, key, role, &role_stack(db, key, role)?)?);
    }
    Ok(out)
}

/// The problems of `after` that none of `before` covers ([`Problem::within`]), once each, in `after`'s order: what a
/// write brought, however it moved or shrank the problems the stacks already had.
fn brought(before: &[Problem], after: Vec<Problem>) -> Vec<Problem> {
    let mut out: Vec<Problem> = Vec::new();
    for p in after {
        if !before.iter().any(|b| p.within(b)) && !out.iter().any(|o| o.identity() == p.identity())
        {
            out.push(p);
        }
    }
    out
}

/// `write` in one transaction, refused (and rolled back) when it brings a refusing problem to a role's stack. The
/// refusal names the problems brought in the order the checks meet them, as [`crate::swarm::stack::check_part_change`]
/// would name the first.
fn guarded<T>(
    db: &Db,
    key: &str,
    write: impl FnOnce() -> Result<T, EditError>,
) -> Result<T, EditError> {
    db.tx(|_| {
        let before = all_problems(db, key)?;
        let out = write()?;
        let refusing: Vec<String> = brought(&before, all_problems(db, key)?)
            .into_iter()
            .filter(Problem::blocks)
            .map(|p| p.detail)
            .collect();
        if !refusing.is_empty() {
            return Err(refused(refusing.join("; ")));
        }
        Ok(out)
    })
}

/// `op` on part `id` of workspace `key`, saved: `confirm` must restate the part's revision and readers.
pub fn run_part_op(
    db: &Db,
    key: &str,
    id: &str,
    op: &PartOp,
    confirm: &Confirm,
    by: &By<'_>,
) -> Result<Done, EditError> {
    guarded(db, key, || {
        let p = find_part(db, key, id)?;
        hold_to(
            &format!("part `{id}`"),
            &part_confirm(db, key, id)?,
            confirm,
        )?;
        write_op(db, key, &p, op, by)
    })
}

/// `role`'s stack set to `stack` (`None`: the shipped one), saved: `confirm` must restate the stack's revision.
pub fn run_stack_op(
    db: &Db,
    key: &str,
    role: Profile,
    stack: Option<&[Include]>,
    confirm: &Confirm,
    by: &By<'_>,
) -> Result<i64, EditError> {
    guarded(db, key, || {
        hold_to(
            &format!("the {role} stack"),
            &stack_confirm(db, key, role)?,
            confirm,
        )?;
        Ok(save_stack(db, key, role, stack, by.by, by.now)?)
    })
}

/// A new, empty shared part of workspace `key`, read by the roles it names.
pub fn create_part(db: &Db, key: &str, new: &NewPart, by: &By<'_>) -> Result<Done, EditError> {
    guarded(db, key, || {
        check_part_id(db, key, &new.id)?;
        if js_trim(&new.title).is_empty() {
            return Err(refused("a part needs a title".to_owned()));
        }
        insert_part(
            db,
            key,
            &NewPartRow {
                id: &new.id,
                title: js_trim(&new.title),
                kind: new.kind,
                scope: Scope::Shared,
                forked_from: None,
                now: by.now,
            },
        )?;
        for (role, position) in &new.roles {
            include_at(db, key, *role, &new.id, *position, by)?;
        }
        Ok(Done {
            part: new.id.clone(),
            revision: 0,
        })
    })
}

/// How one role's prompt changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleReach {
    pub role: Profile,
    pub rule_diff: RuleDiff,
    /// A unified diff of the role's prompt, before then after.
    pub text_diff: String,
}

/// Who a change reaches, as the database says now (no pane is asked).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionsReach {
    /// Told to re-read at once: a session holding a ticket, a standing session, the main session.
    pub told_now: Vec<String>,
    /// Owed a re-read their next dispatch or nudge carries: an idle ticket session.
    pub next_dispatch: Vec<String>,
    /// Every session of a reached role: its system prompt takes the change at its next start.
    pub next_start: Vec<String>,
    /// Sessions with no pane recorded.
    pub pane_gone: Vec<String>,
}

/// What a write would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlastRadius {
    /// What the write must restate.
    pub confirm: Confirm,
    /// The roles whose prompt changes.
    pub roles: Vec<RoleReach>,
    pub sessions: SessionsReach,
    /// The problems the write brings; a refusing one makes the write refused.
    pub problems: Vec<Problem>,
}

/// Each role's prompt text now; `None` for one that does not render.
fn texts(db: &Db, key: &str) -> BTreeMap<Profile, Option<String>> {
    Profile::ALL
        .into_iter()
        .map(|role| (role, role_text(db, key, role).ok()))
        .collect()
}

/// The sessions of workspace `key` reading a role of `reached`, each with whether that role's rules changed.
fn sessions_reached(
    db: &Db,
    key: &str,
    reached: &BTreeMap<Profile, bool>,
    now: f64,
) -> Result<SessionsReach, Error> {
    let mut out = SessionsReach::default();
    let mut sort = |name: String, role: Profile, pane: Option<&str>, told: Option<bool>| {
        let Some(&noticed) = reached.get(&role) else {
            return;
        };
        if pane.is_none_or(str::is_empty) {
            out.pane_gone.push(name.clone());
        } else if noticed {
            match told {
                Some(true) => out.told_now.push(name.clone()),
                Some(false) => out.next_dispatch.push(name.clone()),
                None => {}
            }
        }
        out.next_start.push(name);
    };
    for w in list_sessions(db, key, now, ListOptions::default())? {
        let role = role_of(false, w.session.profile);
        sort(
            w.session.name,
            role,
            w.session.pane.as_deref(),
            Some(!w.idle),
        );
    }
    for s in standing_sessions(db, key)? {
        let role = role_of(false, s.profile);
        sort(s.name, role, s.pane.as_deref(), Some(true));
    }
    if let Ok(m) = main_session(db, key) {
        sort(m.name, Profile::Lead, m.pane.as_deref(), Some(true));
    }
    let bare = ListOptions {
        scope: ListScope::Every,
        ..ListOptions::default()
    };
    for s in sessions(db, key, bare)?
        .into_iter()
        .filter(|s| s.profile.is_none())
    {
        sort(s.name, Profile::Worker, s.pane.as_deref(), None);
    }
    Ok(out)
}

fn reach_of(role: Profile, before: Option<&String>, after: Option<&String>) -> Option<RoleReach> {
    let (before, after) = (
        before.map_or("", String::as_str),
        after.map_or("", String::as_str),
    );
    if before == after {
        return None;
    }
    let map = |text: &str| rule_map(text, FRAME).unwrap_or_default();
    Some(RoleReach {
        role,
        rule_diff: diff_rules(&map(before), &map(after)),
        text_diff: TextDiff::from_lines(before, after)
            .unified_diff()
            .context_radius(3)
            .header("before", "after")
            .to_string(),
    })
}

/// `write` run and rolled back: what it would change. `confirm` is what the write itself is to restate.
fn previewed(
    db: &Db,
    key: &str,
    confirm: Confirm,
    now: f64,
    write: impl FnOnce() -> Result<(), EditError>,
) -> Result<BlastRadius, EditError> {
    db.rolled_back(|| {
        let before = texts(db, key);
        let problems_before = all_problems(db, key)?;
        write()?;
        let after = texts(db, key);
        let problems = brought(&problems_before, all_problems(db, key)?);
        let roles: Vec<RoleReach> = Profile::ALL
            .into_iter()
            .filter_map(|role| {
                reach_of(
                    role,
                    before.get(&role).and_then(Option::as_ref),
                    after.get(&role).and_then(Option::as_ref),
                )
            })
            .collect();
        let reached: BTreeMap<Profile, bool> = roles
            .iter()
            .map(|r| (r.role, !r.rule_diff.is_empty()))
            .collect();
        Ok(BlastRadius {
            confirm,
            sessions: sessions_reached(db, key, &reached, now)?,
            roles,
            problems,
        })
    })
}

/// What `op` on part `id` would do, nothing saved.
pub fn preview_part_op(
    db: &Db,
    key: &str,
    id: &str,
    op: &PartOp,
    by: &By<'_>,
) -> Result<BlastRadius, EditError> {
    let p = find_part(db, key, id)?;
    let confirm = part_confirm(db, key, id)?;
    previewed(db, key, confirm, by.now, || {
        write_op(db, key, &p, op, by).map(|_| ())
    })
}

/// What setting `role`'s stack to `stack` (`None`: the shipped one) would do, nothing saved.
pub fn preview_stack(
    db: &Db,
    key: &str,
    role: Profile,
    stack: Option<&[Include]>,
    by: &By<'_>,
) -> Result<BlastRadius, EditError> {
    let confirm = stack_confirm(db, key, role)?;
    previewed(db, key, confirm, by.now, || {
        save_stack(db, key, role, stack, by.by, by.now)?;
        Ok(())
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
    use overlord_core::prompt_doc::{Example, ExampleKind};
    use overlord_core::prompt_layer::{Place, RuleWhen};
    use overlord_db::{Db, testdb};

    use super::{
        By, Confirm, Done, EditError, NewPart, NewRule, PartOp, RulePatch, RuledBlock, create_part,
        part_confirm, preview_part_op, preview_stack, run_part_op, run_stack_op, stack_confirm,
    };
    use crate::profile::Profile;
    use crate::store::sessions::{NewSession, add_session};
    use crate::store::workspaces::{WorkspaceFields, init_workspace};
    use crate::swarm::parts::{Kind, forked_from, load_layer, repo_part, revisions, rule_views};
    use crate::swarm::rule_store::{SetRule, set_rule};
    use crate::swarm::stack::{Include, ProblemKind, role_stack, save_stack};

    const KEY: &str = "/w";
    const T0: f64 = 1_800_000_000.0;
    const BY: By<'static> = By {
        by: "user",
        note: None,
        now: T0,
    };

    fn world() -> Db {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", T0, &WorkspaceFields::default()).unwrap();
        db
    }

    fn run(db: &Db, id: &str, op: &PartOp) -> Result<i64, EditError> {
        let confirm = part_confirm(db, KEY, id).unwrap();
        run_part_op(db, KEY, id, op, &confirm, &BY).map(|d| d.revision)
    }

    fn refusal(r: Result<i64, EditError>) -> String {
        match r {
            Err(EditError::Core(e)) if e.is_refusal() => e.message().to_owned(),
            other => panic!("not a refusal: {other:?}"),
        }
    }

    fn edit(rule: &str, patch: RulePatch) -> PartOp {
        PartOp::EditRule {
            rule: rule.to_owned(),
            patch,
        }
    }

    /// A repo rule's edit keeps a row while it differs from what ships, and drops it once patched back.
    #[test]
    fn a_repo_rule_patched_back_to_what_ships_leaves_no_row() {
        let db = world();
        let pair = vec![
            Example {
                kind: ExampleKind::Pass,
                text: "Asks once.".into(),
            },
            Example {
                kind: ExampleKind::Fail,
                text: "Asks twice.".into(),
            },
        ];
        run(
            &db,
            "worker",
            &edit(
                "ticket",
                RulePatch {
                    examples: Some(pair.clone()),
                    when: Some(RuleWhen::UserUnnamed),
                    place: Some(Place::First),
                    active: Some(false),
                    ..RulePatch::default()
                },
            ),
        )
        .unwrap();
        let row = load_layer(&db, KEY, "worker")
            .unwrap()
            .rule("ticket")
            .cloned()
            .unwrap();
        assert_eq!(row.examples, Some(pair));
        assert_eq!(row.when, Some(RuleWhen::UserUnnamed));
        assert_eq!(row.place, Place::First);
        assert!(!row.active);
        let shipped = repo_part("worker").unwrap().shipped_doc().unwrap();
        let ticket = shipped.rules.iter().find(|r| r.id == "ticket").unwrap();
        run(
            &db,
            "worker",
            &edit(
                "ticket",
                RulePatch {
                    examples: Some(ticket.examples.clone()),
                    when: Some(RuleWhen::Always),
                    place: Some(Place::Shipped),
                    active: Some(true),
                    text: Some(ticket.body.clone()),
                },
            ),
        )
        .unwrap();
        assert!(load_layer(&db, KEY, "worker").unwrap().is_empty());
    }

    #[test]
    fn a_write_the_part_cannot_take_is_refused_in_words_and_saves_nothing() {
        let db = world();
        for (id, op, said) in [
            (
                "common",
                edit(
                    "session",
                    RulePatch {
                        active: Some(false),
                        ..RulePatch::default()
                    },
                ),
                "identity",
            ),
            (
                "worker",
                edit(
                    "ticket",
                    RulePatch {
                        place: Some(Place::After("nope".into())),
                        ..RulePatch::default()
                    },
                ),
                "after `nope`",
            ),
            (
                "worker",
                PartOp::AddRule(NewRule {
                    id: "ticket".into(),
                    text: "Again.".into(),
                    examples: Vec::new(),
                    when: RuleWhen::Always,
                    place: Place::Shipped,
                }),
                "already has",
            ),
            ("worker", PartOp::SetBody { text: "x".into() }, "is ruled"),
            (
                "lead-personality",
                PartOp::SetBlock {
                    block: RuledBlock::Header,
                    text: "x".into(),
                },
                "is prose",
            ),
            ("worker", PartOp::Delete, "never deleted"),
            (
                "worker",
                PartOp::Fork {
                    role: Profile::Worker,
                },
                "already the worker's own",
            ),
            (
                "merge",
                PartOp::Fork {
                    role: Profile::Lead,
                },
                "does not read",
            ),
        ] {
            assert!(refusal(run(&db, id, &op)).contains(said), "{said}");
        }
        assert!(matches!(
            run(
                &db,
                "worker",
                &PartOp::DeleteRule {
                    rule: "nope".into()
                }
            ),
            Err(EditError::Core(overlord_core::Error::NotFound(_)))
        ));
        assert_eq!(part_confirm(&db, KEY, "worker").unwrap().revision, 0);
    }

    /// A prose part's text is set and reset as one body.
    #[test]
    fn a_prose_parts_body_is_set_then_reset_to_what_ships() {
        let db = world();
        run(
            &db,
            "lead-personality",
            &PartOp::SetBody {
                text: "Calm, {{ MAIN }}.".into(),
            },
        )
        .unwrap();
        assert_eq!(
            load_layer(&db, KEY, "lead-personality")
                .unwrap()
                .body
                .unwrap()
                .text,
            "Calm, {{ MAIN }}."
        );
        assert_eq!(run(&db, "lead-personality", &PartOp::ResetBody).unwrap(), 2);
        assert!(load_layer(&db, KEY, "lead-personality").unwrap().is_empty());
    }

    /// Switching a rule off for a role that another part of its stack cites is a warning, never a refusal.
    #[test]
    fn a_rule_switched_off_that_another_part_cites_warns_of_a_dangling_reference() {
        let db = world();
        run(
            &db,
            "orchestrator",
            &PartOp::AddRule(NewRule {
                id: "house".into(),
                text: "Keep rule `scratch` in mind.".into(),
                examples: Vec::new(),
                when: RuleWhen::Always,
                place: Place::First,
            }),
        )
        .unwrap();
        let mut stack = role_stack(&db, KEY, Profile::Orchestrator).unwrap();
        let at = stack.iter().position(|i| i.part == "common").unwrap();
        stack[at].disabled_rules = vec!["scratch".into()];
        let blast = preview_stack(&db, KEY, Profile::Orchestrator, Some(&stack), &BY).unwrap();
        let dangling: Vec<_> = blast
            .problems
            .iter()
            .filter(|p| p.kind() == ProblemKind::DanglingRef)
            .collect();
        assert!(
            dangling.iter().any(|p| p.detail
                == "part `orchestrator` cites rule `scratch`, which the orchestrator stack does not read"),
            "{dangling:?}"
        );
        let confirm = stack_confirm(&db, KEY, Profile::Orchestrator).unwrap();
        assert_eq!(
            run_stack_op(&db, KEY, Profile::Orchestrator, Some(&stack), &confirm, &BY).unwrap(),
            1
        );
        let moved = run_stack_op(&db, KEY, Profile::Orchestrator, None, &confirm, &BY).unwrap_err();
        assert!(matches!(moved, EditError::Moved(_)), "{moved:?}");
    }

    /// The preview sorts the sessions a change reaches from the database: a standing session is told now, a session with
    /// no pane is gone, a bare session reads it at its next start alone.
    #[test]
    fn a_preview_sorts_standing_bare_and_paneless_sessions() {
        let db = world();
        for (name, profile, pane) in [
            ("Sam", Some(Profile::Orchestrator), Some("p9")),
            ("Bea", None, Some("p8")),
            ("Cy", None, None),
        ] {
            add_session(
                &db,
                KEY,
                NewSession {
                    name,
                    profile,
                    pane,
                    ..NewSession::default()
                },
                T0,
            )
            .unwrap();
        }
        let op = PartOp::SetBlock {
            block: RuledBlock::Footer,
            text: "<rule id=\"x\">".into(),
        };
        assert!(preview_part_op(&db, KEY, "merge", &op, &BY).is_err());
        let op = PartOp::AddRule(NewRule {
            id: "house".into(),
            text: "Write short.".into(),
            examples: Vec::new(),
            when: RuleWhen::Always,
            place: Place::First,
        });
        let blast = preview_part_op(&db, KEY, "peers", &op, &BY).unwrap();
        assert_eq!(blast.sessions.told_now, ["Sam"]);
        assert_eq!(blast.sessions.pane_gone, ["Cy"]);
        assert_eq!(blast.sessions.next_start, ["Sam", "Bea", "Cy"]);
        assert_eq!(blast.sessions.next_dispatch, Vec::<String>::new());
        assert_eq!(
            blast.confirm,
            Confirm {
                revision: 0,
                roles: vec![
                    Profile::Worker,
                    Profile::Documentalist,
                    Profile::Orchestrator
                ]
            }
        );
        let peers = repo_part("peers").unwrap();
        assert!(
            !rule_views(&peers, &load_layer(&db, KEY, "peers").unwrap())
                .unwrap()
                .iter()
                .any(|v| v.rule.id == "house")
        );
    }

    fn house_rule() -> PartOp {
        PartOp::AddRule(NewRule {
            id: "house".into(),
            text: "Write short.".into(),
            examples: Vec::new(),
            when: RuleWhen::Always,
            place: Place::First,
        })
    }

    /// A deleted fork frees its id: the part forks again for the role, with a history of its own.
    #[test]
    fn a_part_forks_again_for_a_role_once_its_fork_is_deleted() {
        let db = world();
        let fork = PartOp::Fork {
            role: Profile::Worker,
        };
        let confirm = part_confirm(&db, KEY, "merge").unwrap();
        let first = run_part_op(&db, KEY, "merge", &fork, &confirm, &BY).unwrap();
        assert_eq!(first.part, "merge-worker");
        run(&db, "merge-worker", &house_rule()).unwrap();
        run(&db, "merge-worker", &PartOp::Delete).unwrap();
        let confirm = stack_confirm(&db, KEY, Profile::Worker).unwrap();
        run_stack_op(&db, KEY, Profile::Worker, None, &confirm, &BY).unwrap();
        let confirm = part_confirm(&db, KEY, "merge").unwrap();
        let again = run_part_op(&db, KEY, "merge", &fork, &confirm, &BY).unwrap();
        assert_eq!(
            again,
            Done {
                part: "merge-worker".into(),
                revision: 1
            }
        );
        assert_eq!(revisions(&db, KEY, "merge-worker").unwrap().len(), 1);
        assert!(
            role_stack(&db, KEY, Profile::Worker)
                .unwrap()
                .iter()
                .any(|i| i.part == "merge-worker")
        );
    }

    /// `overlord rule set` and Settings name the same first problem: each part's problems in stack order, so a rule
    /// that collides in the worker's part is named before a part after it that was already broken.
    #[test]
    fn rule_set_and_settings_name_the_same_first_problem() {
        let db = world();
        create_part(
            &db,
            KEY,
            &NewPart {
                id: "after".into(),
                title: "After".into(),
                kind: Kind::Ruled,
                roles: vec![(Profile::Worker, 7)],
            },
            &BY,
        )
        .unwrap();
        let mut stack = role_stack(&db, KEY, Profile::Worker).unwrap();
        assert_eq!(stack[6].part, "after");
        stack[6].disabled_rules = vec!["nope".into()];
        save_stack(&db, KEY, Profile::Worker, Some(&stack), "test", T0).unwrap();
        let said = "rule `slot-roles` is in part `merge` and in part `worker`, both in the worker stack: a rule id \
                    names one rule of a session's prompt, so give one of them another id";
        let by_cli = set_rule(
            &db,
            KEY,
            &SetRule {
                id: "slot-roles",
                text: "Mine.",
                added: true,
                now: T0,
                by: "test",
            },
        )
        .unwrap_err();
        assert_eq!(by_cli.message(), said);
        let by_settings = refusal(run(
            &db,
            "worker",
            &PartOp::AddRule(NewRule {
                id: "slot-roles".into(),
                text: "Mine.".into(),
                examples: Vec::new(),
                when: RuleWhen::Always,
                place: Place::Shipped,
            }),
        ));
        assert_eq!(by_settings, said);
    }

    /// Parts whose rules already collide may swap places: the collision is the same problem in other words. A third
    /// part giving the id is a new one; one of three holders giving the id up is not.
    #[test]
    fn parts_that_already_collide_reorder_and_shrink_but_a_new_holder_is_refused() {
        let db = world();
        for id in ["alpha", "beta", "gamma"] {
            let new = NewPart {
                id: id.into(),
                title: id.into(),
                kind: Kind::Ruled,
                roles: Vec::new(),
            };
            create_part(&db, KEY, &new, &BY).unwrap();
            run(&db, id, &house_rule()).unwrap();
        }
        let shipped = role_stack(&db, KEY, Profile::Worker).unwrap();
        let with = |order: &[&str]| {
            let mut s = shipped.clone();
            for (i, id) in order.iter().enumerate() {
                s.insert(
                    2 + i,
                    Include {
                        part: (*id).into(),
                        disabled_rules: Vec::new(),
                    },
                );
            }
            s
        };
        save_stack(
            &db,
            KEY,
            Profile::Worker,
            Some(&with(&["alpha", "beta"])),
            "test",
            T0,
        )
        .unwrap();
        let confirm = stack_confirm(&db, KEY, Profile::Worker).unwrap();
        run_stack_op(
            &db,
            KEY,
            Profile::Worker,
            Some(&with(&["beta", "alpha"])),
            &confirm,
            &BY,
        )
        .unwrap();
        let third = refusal(run(&db, "merge", &house_rule()));
        assert!(
            third.starts_with("rule `house` is in part `merge` and in part `beta`"),
            "{third}"
        );
        save_stack(
            &db,
            KEY,
            Profile::Worker,
            Some(&with(&["alpha", "beta", "gamma"])),
            "test",
            T0,
        )
        .unwrap();
        run(
            &db,
            "gamma",
            &PartOp::DeleteRule {
                rule: "house".into(),
            },
        )
        .unwrap();
        let confirm = stack_confirm(&db, KEY, Profile::Worker).unwrap();
        run_stack_op(
            &db,
            KEY,
            Profile::Worker,
            Some(&with(&["alpha", "gamma"])),
            &confirm,
            &BY,
        )
        .unwrap();
    }

    /// A part made with a deleted part's id is a new part: the forks of the deleted one are forks of nothing.
    #[test]
    fn a_part_made_with_a_deleted_parts_id_is_no_source_of_its_forks() {
        let db = world();
        let new = NewPart {
            id: "house".into(),
            title: "House".into(),
            kind: Kind::Ruled,
            roles: vec![(Profile::Worker, 3)],
        };
        create_part(&db, KEY, &new, &BY).unwrap();
        run(&db, "house", &house_rule()).unwrap();
        let fork = PartOp::Fork {
            role: Profile::Worker,
        };
        let confirm = part_confirm(&db, KEY, "house").unwrap();
        run_part_op(&db, KEY, "house", &fork, &confirm, &BY).unwrap();
        assert_eq!(
            forked_from(&db, KEY, "house-worker").unwrap(),
            Some(("house".to_owned(), 1))
        );
        run(&db, "house", &PartOp::Delete).unwrap();
        create_part(
            &db,
            KEY,
            &NewPart {
                roles: Vec::new(),
                ..new
            },
            &BY,
        )
        .unwrap();
        assert_eq!(forked_from(&db, KEY, "house-worker").unwrap(), None);
    }
}
