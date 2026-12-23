//! The bounded graph is built exclusively from authorized facts. Neither provenance nor diagnostic annotations
//! participate in grouping, FIFO, or path discovery.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use aws_lc_rs::hmac;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use overlord_core::Error;
use overlord_db::Db;
use rusqlite::{Row, types::ValueRef};

use super::model::{
    AtlasAnnotation, AtlasAnnotationEvidence, AtlasBinding, AtlasBindingKind, AtlasBlockage,
    AtlasBlockagePhase, AtlasCoverage, AtlasCycle, AtlasLane, AtlasMixedEvidence, AtlasOutcome,
    AtlasPhase, AtlasReadRef, AtlasRelationship, AtlasResponse, AtlasTask, AtlasVocabulary,
};
use crate::vocab::{Term, TermId};

const MAX_TASKS: usize = 1_000;
const MAX_AUXILIARY: usize = 4_000;
const MAX_TITLE_BYTES: usize = 3_072;
const MAX_KEY_BYTES: usize = 1_024;

#[derive(Debug)]
pub(super) enum BuildError {
    UnknownWorkspace,
    OverLimit,
    Unavailable,
}

// Storage/parse errors may contain private values. Do not retain them in a public problem or log entry.
impl From<rusqlite::Error> for BuildError {
    fn from(_: rusqlite::Error) -> Self {
        Self::Unavailable
    }
}

impl From<Error> for BuildError {
    fn from(_: Error) -> Self {
        Self::Unavailable
    }
}

#[derive(Clone, Copy)]
pub(super) enum RecordKind {
    Blocker,
    Question,
}

/// The owner has access to records in the exact requested workspace. Readers enforce that scope in SQL; the
/// projection separately checks task, record and lane visibility before reading evidence or charging any budget.
pub(super) struct Visibility<'a> {
    pub task: &'a dyn Fn(&str) -> bool,
    pub record: &'a dyn Fn(RecordKind, i64) -> bool,
    pub lane: &'a dyn Fn(&str) -> bool,
}

impl Visibility<'static> {
    pub(super) const OWNER: Self = Self {
        task: &|_| true,
        record: &|_, _| true,
        lane: &|_| true,
    };
}

#[derive(Debug)]
pub(super) struct TaskFact {
    pub task_key: String,
    pub incarnation: i64,
    pub epoch: i64,
}

#[derive(Clone, Copy)]
pub(super) enum BlockageIdentity<'a> {
    /// A declaration whose evaluator equality was not established.
    Record,
    /// Only the exact built-in read of `/pulls` in this workspace; evidence proves this before using the variant.
    CatalogPrMerge { url: &'a str },
}

#[derive(Default)]
struct LaneSlugs {
    pending: Vec<(f64, String)>,
    nonpending: Vec<(f64, String)>,
}

type Pair = (String, String);
type Bindings = BTreeMap<Pair, Vec<AtlasBinding>>;

pub(super) struct Projection<'a> {
    workspace: &'a str,
    keys: hmac::Key,
    visibility: Visibility<'a>,
    facts: HashMap<String, TaskFact>,
    tasks: Vec<AtlasTask>,
    blockages: BTreeMap<String, (AtlasBlockage, Option<AtlasOutcome>)>,
    bindings: Bindings,
    lanes: Vec<AtlasLane>,
    annotations: Vec<AtlasAnnotation>,
    auxiliary: usize,
}

impl<'a> Projection<'a> {
    pub(super) fn new(workspace: &'a str, secret: &[u8], visibility: Visibility<'a>) -> Self {
        // Domain separation from the bearer itself, and from every other workspace.
        let master = hmac::Key::new(hmac::HMAC_SHA256, secret);
        let mut scope = hmac::Context::with_key(&master);
        scope.update(b"overlord/tasks/atlas/v1\0");
        field(&mut scope, workspace);
        Self {
            workspace,
            keys: hmac::Key::new(hmac::HMAC_SHA256, scope.sign().as_ref()),
            visibility,
            facts: HashMap::new(),
            tasks: Vec::new(),
            blockages: BTreeMap::new(),
            bindings: BTreeMap::new(),
            lanes: Vec::new(),
            annotations: Vec::new(),
            auxiliary: 0,
        }
    }

    pub(super) fn workspace(&self) -> &str {
        self.workspace
    }

    pub(super) fn task(&self, slug: &str) -> Option<&TaskFact> {
        self.facts.get(slug)
    }

    pub(super) fn owner_visible(&self, slug: &str) -> bool {
        (self.visibility.task)(slug)
    }

    pub(super) fn record_visible(&self, kind: RecordKind, id: i64) -> bool {
        (self.visibility.record)(kind, id)
    }

    pub(super) fn blocker_ref(&self, id: i64) -> AtlasReadRef {
        AtlasReadRef::Blocker {
            workspace: self.workspace.to_owned(),
            id: format!("B{id}"),
        }
    }

    pub(super) fn question_ref(&self, id: i64) -> Option<AtlasReadRef> {
        super::model::readable_number(id).then(|| AtlasReadRef::Question {
            workspace: self.workspace.to_owned(),
            id,
        })
    }

    pub(super) fn task_ref(&self, slug: &str, display_id: &str) -> AtlasReadRef {
        AtlasReadRef::Task {
            workspace: self.workspace.to_owned(),
            id: slug.to_owned(),
            display_id: display_id.to_owned(),
        }
    }

    pub(super) fn key(&self, domain: &str, parts: &[&str]) -> String {
        let mut context = self.key_context(domain);
        for part in parts {
            field(&mut context, part);
        }
        URL_SAFE_NO_PAD.encode(context.sign().as_ref())
    }

    fn key_context(&self, domain: &str) -> hmac::Context {
        let mut context = hmac::Context::with_key(&self.keys);
        field(&mut context, domain);
        context
    }

    fn charge(&mut self, entries: usize) -> Result<(), BuildError> {
        if entries > MAX_AUXILIARY - self.auxiliary {
            return Err(BuildError::OverLimit);
        }
        self.auxiliary += entries;
        Ok(())
    }

    /// Stream in indexed workspace/slug order so the task cap does not require sorting the whole workspace.
    /// Only admitted FIFO members need creation order. Project is membership, never a filter or edge.
    pub(super) fn read_tasks(&mut self, db: &Db) -> Result<(), BuildError> {
        let mut stmt = db.conn().prepare(
            "SELECT s.slug,s.id,s.title,s.project,s.session,s.pending_brief IS NOT NULL,
                    a.incarnation,a.epoch,s.created_ts
               FROM subjects s INDEXED BY subjects_open_by_slug
               LEFT JOIN ticket_assignments a ON a.workspace=s.workspace AND a.slug=s.slug
              WHERE s.workspace=?1 AND s.closed_ts IS NULL ORDER BY s.slug",
        )?;
        let mut rows = stmt.query([self.workspace])?;
        let mut queues: BTreeMap<String, LaneSlugs> = BTreeMap::new();
        while let Some(row) = rows.next()? {
            let slug = text(row, 0)?.ok_or(BuildError::Unavailable)?;
            if !self.owner_visible(slug) {
                continue;
            }
            if self.tasks.len() == MAX_TASKS {
                return Err(BuildError::OverLimit);
            }
            let slug = exact_key(slug)?;
            let incarnation: i64 = row.get(6)?;
            let task_key = self.key("task", &[&incarnation.to_string()]);
            let title = text(row, 2)?.ok_or(BuildError::Unavailable)?;
            let project = text(row, 3)?;
            let display_id = text(row, 1)?;
            self.tasks.push(AtlasTask {
                task_key: task_key.clone(),
                slug: slug.clone(),
                display_id: display_id.map(exact_key).transpose()?,
                safe_title: title
                    .get(..title.floor_char_boundary(MAX_TITLE_BYTES))
                    .unwrap_or(title)
                    .to_owned(),
                project_key: project.map(exact_key).transpose()?,
            });
            if let Some(session) = text(row, 4)?
                && (self.visibility.lane)(session)
            {
                let queue = queues.entry(session.to_owned()).or_default();
                let member = (row.get(8)?, slug.clone());
                if row.get(5)? {
                    queue.pending.push(member);
                } else {
                    queue.nonpending.push(member);
                }
            }
            self.facts.insert(
                slug,
                TaskFact {
                    task_key,
                    incarnation,
                    epoch: row.get(7)?,
                },
            );
        }
        for queue in queues.into_values() {
            self.add_lane(queue)?;
        }
        Ok(())
    }

    fn add_lane(&mut self, mut lane: LaneSlugs) -> Result<(), BuildError> {
        if lane.pending.is_empty() {
            return Ok(());
        }
        let by_creation = |(a, a_slug): &(f64, String), (b, b_slug): &(f64, String)| {
            a.partial_cmp(b)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a_slug.cmp(b_slug))
        };
        lane.pending.sort_unstable_by(by_creation);
        lane.nonpending.sort_unstable_by(by_creation);
        let Some((_, first)) = lane.pending.first() else {
            return Ok(());
        };
        // Same predicate as store::task_deps::prevents_start_sql: previous visible pending sibling, and every
        // visible nonpending sibling before the first. These are literal gates even if other siblings are hidden.
        self.charge(lane.pending.len() + lane.nonpending.len())?;
        for (_, blocker) in &lane.nonpending {
            self.add_gate(blocker, first)?;
        }
        for ((_, prerequisite), (_, waiter)) in lane.pending.iter().zip(lane.pending.iter().skip(1))
        {
            self.add_gate(prerequisite, waiter)?;
        }
        let keys = |slugs: &[(f64, String)]| {
            slugs
                .iter()
                .filter_map(|(_, slug)| self.task(slug).map(|task| task.task_key.clone()))
                .collect()
        };
        self.lanes.push(AtlasLane {
            pending: keys(&lane.pending),
            nonpending: keys(&lane.nonpending),
        });
        Ok(())
    }

    fn add_gate(&mut self, prerequisite: &str, waiter: &str) -> Result<(), BuildError> {
        let (Some(a), Some(b)) = (self.task(prerequisite), self.task(waiter)) else {
            return Ok(());
        };
        let (pair, binding) = self.pending_gate(a, b);
        self.add_binding(pair, binding)
    }

    fn pending_gate(&self, a: &TaskFact, b: &TaskFact) -> (Pair, AtlasBinding) {
        let binding_key = self.key(
            "pending-start",
            &[
                &a.task_key,
                &a.epoch.to_string(),
                &b.task_key,
                &b.epoch.to_string(),
            ],
        );
        (
            (a.task_key.clone(), b.task_key.clone()),
            AtlasBinding {
                binding_key,
                kind: AtlasBindingKind::PendingStart,
                condition: None,
                read_ref: None,
                phase: AtlasPhase::Waiting,
                outcome: None,
                raised_at: None,
                provenance: None,
                ci_refs: Vec::new(),
            },
        )
    }

    fn task_by_key(&self, task_key: &str) -> Option<&TaskFact> {
        let index = self
            .tasks
            .binary_search_by(|task| task.task_key.as_str().cmp(task_key))
            .ok()?;
        self.task(&self.tasks.get(index)?.slug)
    }

    fn restore_fifo_gates(
        &mut self,
        lanes: &[AtlasLane],
        in_cycle: &HashSet<&str>,
    ) -> Result<(), BuildError> {
        if in_cycle.is_empty() {
            return Ok(());
        }
        let mut add_gate = |a, b| {
            let a = self.task_by_key(a).ok_or(BuildError::Unavailable)?;
            let b = self.task_by_key(b).ok_or(BuildError::Unavailable)?;
            let (pair, binding) = self.pending_gate(a, b);
            self.add_binding(pair, binding)
        };
        // Keep the original incident gates as evidence. Each restored literal gate already had a
        // path in the full compaction, so it cannot change cycle membership.
        for lane in lanes {
            let mut pending = lane
                .pending
                .iter()
                .map(String::as_str)
                .enumerate()
                .filter(|(_, key)| !in_cycle.contains(key));
            let Some((mut prior_at, mut prior)) = pending.next() else {
                continue;
            };
            if prior_at != 0 {
                for gate in lane.nonpending.iter().map(String::as_str) {
                    if !in_cycle.contains(gate) {
                        add_gate(gate, prior)?;
                    }
                }
            }
            for (at, waiter) in pending {
                if at != prior_at + 1 {
                    add_gate(prior, waiter)?;
                }
                (prior_at, prior) = (at, waiter);
            }
        }
        Ok(())
    }

    pub(super) fn add_task_wait(
        &mut self,
        prerequisite: &str,
        waiter: &str,
        binding: AtlasBinding,
    ) -> Result<(), BuildError> {
        if let (Some(a), Some(b)) = (self.task(prerequisite), self.task(waiter)) {
            let pair = (a.task_key.clone(), b.task_key.clone());
            self.add_binding(pair, binding)?;
        }
        Ok(())
    }

    fn add_binding(&mut self, pair: Pair, binding: AtlasBinding) -> Result<(), BuildError> {
        self.charge(1)?;
        self.bindings.entry(pair).or_default().push(binding);
        Ok(())
    }

    pub(super) fn add_blockage(
        &mut self,
        waiter: &str,
        identity: BlockageIdentity<'_>,
        binding: AtlasBinding,
    ) -> Result<(), BuildError> {
        let Some(task) = self.task(waiter) else {
            return Ok(());
        };
        let Some(condition) = binding.condition.as_ref() else {
            return Err(BuildError::Unavailable);
        };
        let task_key = task.task_key.clone();
        let blockage_key = match identity {
            BlockageIdentity::Record => self.key("blockage-record", &[&binding.binding_key]),
            BlockageIdentity::CatalogPrMerge { url } => {
                self.key("catalog-pr-merged/pulls/v1", &[url])
            }
        };
        self.charge(1 + usize::from(!self.blockages.contains_key(&blockage_key)))?;
        let (node, outcome) = self
            .blockages
            .entry(blockage_key.clone())
            .or_insert_with(|| {
                (
                    AtlasBlockage {
                        blockage_key: blockage_key.clone(),
                        case: condition.case,
                        label: condition.label.clone(),
                        phase: AtlasBlockagePhase::Recorded(binding.phase),
                    },
                    binding.outcome,
                )
            });
        if matches!(node.phase, AtlasBlockagePhase::Recorded(phase) if phase != binding.phase || *outcome != binding.outcome)
        {
            node.phase = AtlasBlockagePhase::Mixed(AtlasMixedEvidence::MixedEvidence);
        }
        self.bindings
            .entry((blockage_key, task_key))
            .or_default()
            .push(binding);
        Ok(())
    }

    pub(super) fn annotate(
        &mut self,
        slug: &str,
        evidence: AtlasAnnotationEvidence,
    ) -> Result<(), BuildError> {
        if let Some(task) = self.task(slug) {
            let task_key = task.task_key.clone();
            self.charge(1)?;
            self.annotations
                .push(AtlasAnnotation { task_key, evidence });
        }
        Ok(())
    }

    pub(super) fn bindings_mut(&mut self) -> impl Iterator<Item = &mut AtlasBinding> {
        self.bindings.values_mut().flatten()
    }

    pub(super) fn finish(
        mut self,
        as_of: String,
        vocab: AtlasVocabulary,
    ) -> Result<AtlasResponse, BuildError> {
        self.tasks
            .sort_unstable_by(|a, b| a.task_key.cmp(&b.task_key));
        let cycles = cycle_groups(&self.bindings);
        let in_cycle: HashSet<_> = cycles
            .iter()
            .flat_map(|cycle| cycle.task_keys.iter().map(String::as_str))
            .collect();
        let mut lanes = std::mem::take(&mut self.lanes);
        self.restore_fifo_gates(&lanes, &in_cycle)?;
        lanes.sort_unstable_by(|a, b| a.pending.cmp(&b.pending));
        let mut revision = self.key_context("topology");
        for task in &self.tasks {
            field(&mut revision, "task");
            field(&mut revision, &task.task_key);
            field(&mut revision, task.project_key.as_deref().unwrap_or(""));
        }
        for key in self.blockages.keys() {
            field(&mut revision, "blockage");
            field(&mut revision, key);
        }
        for (prerequisite, waiter) in self.bindings.keys() {
            field(&mut revision, "relationship");
            field(&mut revision, prerequisite);
            field(&mut revision, waiter);
        }
        let topology_revision = URL_SAFE_NO_PAD.encode(revision.sign().as_ref());
        let relationships = self
            .bindings
            .into_iter()
            .map(|((prerequisite, waiter), mut bindings)| {
                bindings.sort_unstable_by(|a, b| a.binding_key.cmp(&b.binding_key));
                let quarantined =
                    in_cycle.contains(prerequisite.as_str()) || in_cycle.contains(waiter.as_str());
                AtlasRelationship {
                    prerequisite,
                    waiter,
                    bindings,
                    quarantined,
                }
            })
            .collect();
        let coverage = if cycles.is_empty()
            && self
                .annotations
                .iter()
                .all(|note| note.evidence.direction == super::model::AtlasDirection::None)
        {
            AtlasCoverage::Complete
        } else {
            AtlasCoverage::Partial
        };
        Ok(AtlasResponse::Snapshot {
            workspace: self.workspace.to_owned(),
            as_of,
            topology_revision,
            tasks: self.tasks,
            blockages: self.blockages.into_values().map(|(node, _)| node).collect(),
            relationships,
            lanes,
            annotations: self.annotations,
            cycles,
            coverage,
            vocab,
        })
    }
}

fn field(context: &mut hmac::Context, value: &str) {
    context.update(&u64::try_from(value.len()).unwrap_or(u64::MAX).to_be_bytes());
    context.update(value.as_bytes());
}

fn text<'a>(row: &'a Row<'_>, index: usize) -> Result<Option<&'a str>, BuildError> {
    match row.get_ref(index)? {
        ValueRef::Null => Ok(None),
        data => data.as_str().map(Some).map_err(|_| BuildError::Unavailable),
    }
}

fn exact_key(text: &str) -> Result<String, BuildError> {
    if text.len() > MAX_KEY_BYTES {
        return Err(BuildError::OverLimit);
    }
    Ok(text.to_owned())
}

pub(super) fn vocab(db: &Db, workspace: &str) -> Result<AtlasVocabulary, BuildError> {
    let mut stmt = db.conn().prepare_cached(
        "SELECT COALESCE((SELECT CASE WHEN length(CAST(value AS BLOB)) <= 512 THEN value END
                                  FROM settings WHERE workspace=?1 AND id=?2), ?3)",
    )?;
    let mut term = |id: TermId| {
        stmt.query_row(
            (
                workspace,
                format!("{}{}", crate::vocab::VOCAB_PREFIX, id.id()),
                id.default_text(),
            ),
            |row| Ok(Term::parse(&row.get::<_, String>(0)?)),
        )
    };
    Ok(AtlasVocabulary {
        workspace: term(TermId::Workspace)?,
        task: term(TermId::Ticket)?,
        project: term(TermId::TicketProject)?,
    })
}

/// Kosaraju over authorized pairs only. Terminals cannot enter an SCC because they can never be waiters.
fn cycle_groups(bindings: &Bindings) -> Vec<AtlasCycle> {
    let mut out: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut rev: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut self_loops = BTreeSet::new();
    for (from, to) in bindings.keys() {
        out.entry(from).or_default().push(to);
        rev.entry(to).or_default().push(from);
        if from == to {
            self_loops.insert(from.as_str());
        }
    }
    let mut finish = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = Vec::new();
    for root in out.keys().copied() {
        stack.push((root, false));
        while let Some((at, exit)) = stack.pop() {
            if exit {
                finish.push(at);
            } else if seen.insert(at) {
                stack.push((at, true));
                stack.extend(out.get(at).into_iter().flatten().map(|&next| (next, false)));
            }
        }
    }
    let mut visited = HashSet::new();
    let mut pending = Vec::new();
    let mut cycles = Vec::new();
    for root in finish.into_iter().rev() {
        pending.push(root);
        let mut group = Vec::new();
        while let Some(at) = pending.pop() {
            if visited.insert(at) {
                group.push(at);
                pending.extend(rev.get(at).into_iter().flatten().copied());
            }
        }
        if group.len() > 1 || (group.len() == 1 && self_loops.contains(root)) {
            group.sort_unstable();
            cycles.push(AtlasCycle {
                task_keys: group.into_iter().map(str::to_owned).collect(),
            });
        }
    }
    cycles.sort_unstable_by(|a, b| a.task_keys.cmp(&b.task_keys));
    cycles
}
