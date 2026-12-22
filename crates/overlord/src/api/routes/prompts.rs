//! The roles, the stacks of parts their sessions read, and every write to a part or a stack (Settings → Roles; the
//! Prompts & Roles study §9). A read renders as a stand-in session reads it; a write goes through `swarm::part_edit`
//! (one transaction, refused when it brings a problem to a role's stack, holding its confirm to what its preview
//! showed) and is followed by one rebrief under the workspace's lock: every brief rewritten, the sessions holding a
//! ticket told. The write stands when the rebrief fails, which the answer's `briefs.error` names. A write is the user's
//! signed-in panel's alone (`Call::user_only`): the bearer and the client tokens sit in files every session reads, and
//! a role's prompt is what every session runs with. Reads and previews stay open to them.
//!
//! Status words: 404 a part, rule or revision the workspace does not have; 409 a confirm whose revision or roles moved
//! since its preview (preview again), or a write not from the user's signed-in panel; 422 a change refused as stated (a
//! bad id, a tagged text, a problem it brings).

use axum::http::StatusCode;

use overlord_core::Error;
use overlord_core::prompt_doc::{Example, ExampleKind};
use overlord_core::prompt_layer::{Origin, Place, RuleWhen, apply, apply_prose};
use overlord_core::template::{Values, render};
use overlord_db::Db;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{Json, Path, Query};
use crate::api::gate::{audited, read};
use crate::api::http::{Params, param};
use crate::api::schema::{self, Project};
use crate::api::{ApiError, Call, Reply, Shared, Target, ok};
use crate::cli::tools::{Tool, for_role, tools};
use crate::model::thinking::ThinkingLevel;
use crate::omp::OVERLORD_SERVER;
use crate::profile::Profile;
use crate::role_models::{RoleModel, launch_choice, read_role_model, write_role_model};
use crate::session_files::session::SessionModel;
use crate::store::sessions::{ListOptions, ListScope, sessions};
use crate::store::workspaces::assert_workspace;
use crate::swarm::assembly::{
    Assembly, Block, Generated, Source, assembly, role_values, tool_role,
};
use crate::swarm::brief_notice::brief_version;
use crate::swarm::part_edit::{
    BlastRadius, By, Confirm, EditError, NewPart, NewRule, PartOp, Promote, RulePatch, RuledBlock,
    create_part, find_part, preview_part_op, preview_stack, run_part_op, run_stack_op,
};
use crate::swarm::parts::{
    Kind, Part, Revision, RuleView, Scope, base_moved, block_hash, effective_doc, effective_prose,
    forked_from, load_layer, part, part_revision, repo_parts, revisions, rule_places_peers,
    rule_views, workspace_parts,
};
use crate::swarm::rebrief::{RebriefOut, rebrief_after_write};
use crate::swarm::rules::rule_hash;
use crate::swarm::stack::{
    Include, ProblemKind, readers_of, role_of, role_stack, stack_revision, stack_state,
};
use crate::vocab::{Say, vocabulary, word};

/// Who the API's writes are by, as a part's revision records it.
const BY: &str = "user";

/// The refusal of a stack or part write not from the user's signed-in panel.
const PROMPT_WRITE: &str =
    "only the user's signed-in panel changes a role's prompt: Settings → Roles";

/// The refusal of a role's model write not from the user's signed-in panel.
const MODEL_WRITE: &str =
    "only the user's signed-in panel changes a role's model: Settings → Roles";

#[derive(Debug, serde::Deserialize)]
struct RolePath {
    role: Profile,
}

#[derive(Debug, serde::Deserialize)]
struct PartPath {
    id: String,
}

#[derive(Debug, serde::Deserialize)]
struct BlockPath {
    id: String,
    block: schema::BlockNameV1,
}

#[derive(Debug, serde::Deserialize)]
struct RulePath {
    id: String,
    rule: String,
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(roles_read)))
        .routes(read().on(routes!(role_assembly)))
        .routes(read().on(routes!(stack_preview)))
        .routes(audited("role.stack.set", Target::Param("role")).on(routes!(stack_set)))
        .routes(audited("role.stack.reset", Target::Param("role")).on(routes!(stack_reset)))
        .routes(audited("role.model.set", Target::Param("role")).on(routes!(role_model_set)))
        .routes(read().on(routes!(parts_read)))
        .routes(audited("part.create", Target::Fixed("parts")).on(routes!(part_create)))
        .routes(read().on(routes!(part_read)))
        .routes(audited("part.delete", Target::Param("id")).on(routes!(part_delete)))
        .routes(read().on(routes!(part_preview)))
        .routes(audited("part.block.set", Target::Params(block_target)).on(routes!(block_set)))
        .routes(audited("part.block.reset", Target::Params(block_target)).on(routes!(block_reset)))
        .routes(read().on(routes!(rules_read)))
        .routes(audited("part.rule.add", Target::Param("id")).on(routes!(rule_add)))
        .routes(read().on(routes!(rule_read)))
        .routes(audited("part.rule.edit", Target::Params(rule_target)).on(routes!(rule_edit)))
        .routes(audited("part.rule.delete", Target::Params(rule_target)).on(routes!(rule_delete)))
        .routes(audited("part.fork", Target::Param("id")).on(routes!(part_fork)))
        .routes(read().on(routes!(revisions_read)))
        .routes(audited("part.restore", Target::Param("id")).on(routes!(part_restore)))
        .routes(audited("part.reset", Target::Param("id")).on(routes!(part_reset)))
        .routes(audited("part.rule.restore", Target::Params(rule_target)).on(routes!(rule_restore)))
}

fn block_target(params: Params<'_>) -> String {
    format!("{}/{}", param(params, "id"), param(params, "block"))
}

fn rule_target(params: Params<'_>) -> String {
    format!("{}/{}", param(params, "id"), param(params, "rule"))
}

/// A write's error in the API's words: 409 a confirm that moved, 422 a refusal, a core error as it maps.
fn edit_error(e: EditError) -> ApiError {
    match e {
        EditError::Moved(m) => ApiError::http(StatusCode::CONFLICT, m),
        EditError::Core(e @ Error::Refused { .. }) => {
            ApiError::http(StatusCode::UNPROCESSABLE_ENTITY, e.message())
        }
        EditError::Core(e) => e.into(),
    }
}

fn confirm(c: schema::ConfirmV1) -> Confirm {
    Confirm {
        revision: c.revision,
        roles: c.roles,
    }
}

fn confirm_v1(c: Confirm) -> schema::ConfirmV1 {
    schema::ConfirmV1 {
        revision: c.revision,
        roles: c.roles,
    }
}

fn by<'a>(call: &Call, note: Option<&'a str>) -> By<'a> {
    By {
        by: BY,
        note,
        now: call.now(),
    }
}

/// Every session of workspace `key` that is not retired, the main session too.
fn live(db: &Db, key: &str) -> Result<Vec<crate::store::sessions::Session>, Error> {
    sessions(
        db,
        key,
        ListOptions {
            scope: ListScope::Every,
            include_main: true,
            ..ListOptions::default()
        },
    )
}

/// What a rebrief after a write did, or, when it failed, every session owing the change.
fn rebriefed(
    db: &Db,
    key: &str,
    out: Result<RebriefOut, Error>,
) -> Result<schema::Rebriefed, Error> {
    Ok(match out {
        Ok(out) => schema::Rebriefed {
            changed: out.changed,
            rebriefed: out.rebriefed,
            pending: out.pending,
            pane_gone: out.pane_gone.into_iter().map(|p| p.name).collect(),
            version: out.version,
            error: None,
        },
        Err(e) => schema::Rebriefed {
            changed: true,
            rebriefed: Vec::new(),
            pending: live(db, key)?.into_iter().map(|s| s.name).collect(),
            pane_gone: Vec::new(),
            version: brief_version(db, key)?,
            error: Some(e.message().to_owned()),
        },
    })
}

/// `write` on the db, then the rebrief it owes; its answer and the rebrief's.
async fn written<T>(
    call: &Call,
    key: &str,
    write: impl FnOnce(&Db) -> Result<T, EditError>,
) -> Result<(T, schema::Rebriefed), ApiError> {
    let (t, out) = rebrief_after_write(&call.deps.swarm, key, write)
        .await
        .map_err(edit_error)?;
    let briefs = rebriefed(&call.deps.db(), key, out)?;
    Ok((t, briefs))
}

fn part_written(
    done: crate::swarm::part_edit::Done,
    briefs: schema::Rebriefed,
) -> schema::PartWrittenV1 {
    schema::PartWrittenV1 {
        part: done.part,
        revision: done.revision,
        briefs,
    }
}

// ── the views ───────────────────────────────────────────────────────────────────────────────────────────────────

fn scope_v1(scope: Scope) -> (schema::PartScopeV1, Option<Profile>) {
    match scope {
        Scope::Shared => (schema::PartScopeV1::Shared, None),
        Scope::Local(role) => (schema::PartScopeV1::Local, Some(role)),
    }
}

const fn kind_v1(kind: Kind) -> schema::PartKindV1 {
    match kind {
        Kind::Ruled => schema::PartKindV1::Ruled,
        Kind::Prose => schema::PartKindV1::Prose,
    }
}

const fn origin_v1(origin: Origin) -> schema::RuleOriginV1 {
    match origin {
        Origin::Repo => schema::RuleOriginV1::Repo,
        Origin::Workspace => schema::RuleOriginV1::Workspace,
    }
}

const fn when_v1(when: RuleWhen) -> schema::WhenV1 {
    match when {
        RuleWhen::Always => schema::WhenV1::Always,
        RuleWhen::UserUnnamed => schema::WhenV1::UserUnnamed,
    }
}

const fn rule_when(when: schema::WhenV1) -> RuleWhen {
    match when {
        schema::WhenV1::Always => RuleWhen::Always,
        schema::WhenV1::UserUnnamed => RuleWhen::UserUnnamed,
    }
}

fn place_v1(place: &Place) -> schema::RulePlaceV1 {
    match place {
        Place::Shipped => schema::RulePlaceV1::Shipped,
        Place::First => schema::RulePlaceV1::First,
        Place::After(rule) => schema::RulePlaceV1::After { rule: rule.clone() },
    }
}

fn place(place: schema::RulePlaceV1) -> Place {
    match place {
        schema::RulePlaceV1::Shipped => Place::Shipped,
        schema::RulePlaceV1::First => Place::First,
        schema::RulePlaceV1::After { rule } => Place::After(rule),
    }
}

fn example_v1(e: &Example) -> schema::ExampleV1 {
    schema::ExampleV1 {
        kind: match e.kind {
            ExampleKind::Pass => schema::ExampleKindV1::Pass,
            ExampleKind::Fail => schema::ExampleKindV1::Fail,
        },
        text: e.text.clone(),
    }
}

fn example(e: schema::ExampleV1) -> Example {
    Example {
        kind: match e.kind {
            schema::ExampleKindV1::Pass => ExampleKind::Pass,
            schema::ExampleKindV1::Fail => ExampleKind::Fail,
        },
        text: e.text,
    }
}

const fn ruled_block(block: schema::RuledBlockV1) -> RuledBlock {
    match block {
        schema::RuledBlockV1::Header => RuledBlock::Header,
        schema::RuledBlockV1::Footer => RuledBlock::Footer,
    }
}

/// The roles reading part `id`, each with the part's place and the rules it switches off.
fn used_by(db: &Db, key: &str, id: &str) -> Result<Vec<schema::UsedByV1>, Error> {
    let mut out = Vec::new();
    for role in Profile::ALL {
        if let Some((at, inc)) = role_stack(db, key, role)?
            .into_iter()
            .enumerate()
            .find(|(_, i)| i.part == id)
        {
            out.push(schema::UsedByV1 {
                role,
                position: at + 1,
                disabled_rules: inc.disabled_rules,
            });
        }
    }
    Ok(out)
}

fn has_pair(examples: &[Example]) -> bool {
    [ExampleKind::Pass, ExampleKind::Fail]
        .iter()
        .all(|k| examples.iter().any(|e| e.kind == *k))
}

fn summary(db: &Db, key: &str, p: &Part) -> Result<schema::PartSummaryV1, Error> {
    let layer = load_layer(db, key, &p.id)?;
    let (scope, role) = scope_v1(p.scope);
    let (counts, lines) = match p.kind {
        Kind::Ruled => {
            let views = rule_views(p, &layer)?;
            let doc = effective_doc(db, key, p)?;
            let lines = [doc.header.as_str(), doc.footer.as_str()]
                .into_iter()
                .chain(views.iter().map(|v| v.rule.body.as_str()))
                .map(|t| t.lines().count())
                .sum();
            (
                schema::RuleCountsV1 {
                    total: views.len(),
                    active: views.iter().filter(|v| v.active).count(),
                    workspace: views
                        .iter()
                        .filter(|v| v.origin == Origin::Workspace)
                        .count(),
                    off: views.iter().filter(|v| !v.active).count(),
                    with_example_pair: views.iter().filter(|v| has_pair(&v.rule.examples)).count(),
                    generated: views.iter().filter(|v| rule_places_peers(&v.rule)).count(),
                },
                lines,
            )
        }
        Kind::Prose => (
            schema::RuleCountsV1 {
                total: 0,
                active: 0,
                workspace: 0,
                off: 0,
                with_example_pair: 0,
                generated: 0,
            },
            effective_prose(db, key, p)?.trim().lines().count(),
        ),
    };
    let forked = match forked_from(db, key, &p.id)? {
        Some((from, revision)) => Some(schema::ForkedFromV1 {
            source_moved: part_revision(db, key, &from)? > revision,
            part: from,
            revision,
        }),
        None => None,
    };
    Ok(schema::PartSummaryV1 {
        id: p.id.clone(),
        title: p.title.clone(),
        owner: if p.shipped.is_some() {
            schema::PartOwnerV1::Repo
        } else {
            schema::PartOwnerV1::Workspace
        },
        scope,
        role,
        kind: kind_v1(p.kind),
        used_by: used_by(db, key, &p.id)?,
        counts,
        lines,
        revision: part_revision(db, key, &p.id)?,
        edited: !layer.is_empty(),
        base_moved: base_moved(p, &layer)?,
        forked_from: forked,
    })
}

/// The values part `p` renders with in its view: those of the first role reading it, else its own role's, else a
/// worker's.
fn part_values(db: &Db, key: &str, p: &Part) -> Result<Values, Error> {
    let role = readers_of(db, key, &p.id)?
        .first()
        .copied()
        .unwrap_or(match p.scope {
            Scope::Local(role) => role,
            Scope::Shared => Profile::Worker,
        });
    role_values(db, key, role)
}

fn rendered(template: &str, values: &Values) -> Option<String> {
    render(template, values, "a part").ok()
}

fn rule_v1(p: &Part, v: &RuleView, values: &Values) -> schema::RuleV1 {
    schema::RuleV1 {
        id: v.rule.id.clone(),
        part: p.id.clone(),
        origin: origin_v1(v.origin),
        template: v.rule.body.clone(),
        text: rendered(&v.rule.body, values),
        repo_template: v.shipped.as_ref().map(|s| s.body.clone()),
        edited: v.row.is_some(),
        base_moved: match (
            v.row.as_ref().and_then(|r| r.base_hash.as_ref()),
            &v.shipped,
        ) {
            (Some(base), Some(s)) => *base != rule_hash(&s.body),
            _ => false,
        },
        active: v.active,
        when: when_v1(RuleWhen::of(v.rule.when)),
        examples: v.rule.examples.iter().map(example_v1).collect(),
        place: v
            .row
            .as_ref()
            .map_or(schema::RulePlaceV1::Shipped, |r| place_v1(&r.place)),
        generated: rule_places_peers(&v.rule).then_some(schema::GeneratedV1::Peers),
    }
}

/// The rules of ruled part `p` as its editor lists them.
fn rules_of(db: &Db, key: &str, p: &Part) -> Result<Vec<schema::RuleV1>, Error> {
    if p.kind == Kind::Prose {
        return Ok(Vec::new());
    }
    let values = part_values(db, key, p)?;
    Ok(rule_views(p, &load_layer(db, key, &p.id)?)?
        .iter()
        .map(|v| rule_v1(p, v, &values))
        .collect())
}

fn block_v1(
    template: String,
    repo: Option<&str>,
    mine: Option<&overlord_core::prompt_layer::BlockLayer>,
    values: &Values,
) -> schema::BlockV1 {
    schema::BlockV1 {
        text: rendered(&template, values),
        template,
        repo_template: repo.map(str::to_owned),
        edited: mine.is_some(),
        base_moved: mine
            .and_then(|b| b.base_hash.as_ref())
            .zip(repo)
            .is_some_and(|(base, repo)| *base != block_hash(repo)),
    }
}

fn part_v1(db: &Db, key: &str, p: &Part) -> Result<schema::PartV1, Error> {
    let layer = load_layer(db, key, &p.id)?;
    let values = part_values(db, key, p)?;
    let (header, footer, body) = match p.kind {
        Kind::Ruled => {
            let repo = p.shipped.map(|_| p.shipped_doc()).transpose()?;
            let doc = effective_doc(db, key, p)?;
            (
                Some(block_v1(
                    doc.header,
                    repo.as_ref().map(|d| d.header.as_str()),
                    layer.header.as_ref(),
                    &values,
                )),
                Some(block_v1(
                    doc.footer,
                    repo.as_ref().map(|d| d.footer.as_str()),
                    layer.footer.as_ref(),
                    &values,
                )),
                None,
            )
        }
        Kind::Prose => (
            None,
            None,
            Some(block_v1(
                effective_prose(db, key, p)?,
                p.shipped,
                layer.body.as_ref(),
                &values,
            )),
        ),
    };
    Ok(schema::PartV1 {
        part: summary(db, key, p)?,
        header,
        footer,
        body,
        rules: rules_of(db, key, p)?,
    })
}

const fn generated_v1(g: Generated) -> schema::GeneratedV1 {
    match g {
        Generated::Fixed => schema::GeneratedV1::Fixed,
        Generated::Peers => schema::GeneratedV1::Peers,
    }
}

/// What overlord's MCP server gives `role`'s sessions: its instructions, and the tools they see (the to-do, scout and
/// notify ones only while Vigie is on, `vigie`).
struct ServerTexts<'a> {
    instructions: &'static str,
    tools: Vec<&'a Tool>,
}

impl<'a> ServerTexts<'a> {
    fn of(catalogue: &'a [Tool], role: Profile, vigie: bool) -> ServerTexts<'a> {
        let r = tool_role(role);
        ServerTexts {
            instructions: r.instructions(),
            tools: for_role(catalogue, r, vigie).collect(),
        }
    }
}

/// The texts overlord writes for a role, in its reading order: the server's ahead of the prompt file, then those the
/// prompt file's assembly marks (none when it does not render).
fn generated_layers(
    server: &ServerTexts<'_>,
    a: Option<&Assembly>,
) -> Vec<schema::GeneratedLayerV1> {
    let mut out = vec![
        schema::GeneratedLayerV1 {
            what: schema::GeneratedV1::McpInstructions,
            at: schema::GeneratedAtV1::BeforeStack,
            size: server.instructions.lines().count(),
        },
        schema::GeneratedLayerV1 {
            what: schema::GeneratedV1::Tools,
            at: schema::GeneratedAtV1::BeforeStack,
            size: server.tools.len(),
        },
    ];
    for piece in a.iter().flat_map(|a| &a.pieces) {
        let (what, at) = match (piece.generated, &piece.source) {
            (Some(Generated::Fixed), _) => {
                (schema::GeneratedV1::Fixed, schema::GeneratedAtV1::First)
            }
            (Some(Generated::Peers), Source::Rule { part, id, .. }) => (
                schema::GeneratedV1::Peers,
                schema::GeneratedAtV1::Rule {
                    part: part.clone(),
                    rule: id.clone(),
                },
            ),
            _ => continue,
        };
        out.push(schema::GeneratedLayerV1 {
            what,
            at,
            size: piece.text.lines().count(),
        });
    }
    out
}

fn role_v1(
    db: &Db,
    key: &str,
    role: Profile,
    server: &ServerTexts<'_>,
) -> Result<schema::RoleV1, Error> {
    let vocab = vocabulary(db, key)?;
    let mut stack = Vec::new();
    for (at, inc) in role_stack(db, key, role)?.into_iter().enumerate() {
        let p = match part(db, key, &inc.part) {
            Ok(p) => p,
            Err(e) if e.is_refusal() => {
                stack.push(schema::IncludeV1::Missing {
                    part: inc.part,
                    position: at + 1,
                    disabled_rules: inc.disabled_rules,
                });
                continue;
            }
            Err(e) => return Err(e),
        };
        stack.push(schema::IncludeV1::Present {
            used_by: readers_of(db, key, &p.id)?.len(),
            title: p.title,
            position: at + 1,
            scope: scope_v1(p.scope).0,
            kind: kind_v1(p.kind),
            disabled_rules: inc.disabled_rules,
            part: p.id,
        });
    }
    let (stack_edited, shipped_stack_moved) = stack_state(db, key, role)?;
    // A prompt that does not render (any refusal: a template, a part gone) is the role's to say; an internal failure is
    // the request's.
    let (a, prompt_error) = match assembly(db, key, role) {
        Ok(a) => (Some(a), None),
        Err(e) if e.is_refusal() => (None, Some(e.message().to_owned())),
        Err(e) => return Err(e),
    };
    Ok(schema::RoleV1 {
        role,
        word: word(&vocab, role.term(), Say::ONE),
        icon: role.icon().to_owned(),
        stack,
        stack_edited,
        shipped_stack_moved,
        revision: stack_revision(db, key, role)?,
        live_sessions: live(db, key)?
            .into_iter()
            .filter(|s| role_of(s.main, s.profile) == role)
            .map(|s| s.name)
            .collect(),
        generated: generated_layers(server, a.as_ref()),
        prompt_error,
        model: role_model_v1(db, key, role, &read_role_model(db, key, role)?)?,
    })
}

fn effort_v1(level: ThinkingLevel) -> Result<Option<schema::EffortV1>, Error> {
    Ok(Some(match level {
        ThinkingLevel::Off => schema::EffortV1::Off,
        ThinkingLevel::Minimal => schema::EffortV1::Minimal,
        ThinkingLevel::Low => schema::EffortV1::Low,
        ThinkingLevel::Medium => schema::EffortV1::Medium,
        ThinkingLevel::High => schema::EffortV1::High,
        ThinkingLevel::Xhigh => schema::EffortV1::Xhigh,
        ThinkingLevel::Max => schema::EffortV1::Max,
        ThinkingLevel::Persistent => return Ok(None),
        ThinkingLevel::Auto => schema::EffortV1::Auto,
        ThinkingLevel::Inherit => {
            return Err(Error::internal(
                "a stored effort is inherit, which is no level",
            ));
        }
    }))
}

const fn effort_level(effort: schema::EffortV1) -> ThinkingLevel {
    match effort {
        schema::EffortV1::Off => ThinkingLevel::Off,
        schema::EffortV1::Minimal => ThinkingLevel::Minimal,
        schema::EffortV1::Low => ThinkingLevel::Low,
        schema::EffortV1::Medium => ThinkingLevel::Medium,
        schema::EffortV1::High => ThinkingLevel::High,
        schema::EffortV1::Xhigh => ThinkingLevel::Xhigh,
        schema::EffortV1::Max => ThinkingLevel::Max,
        schema::EffortV1::Auto => ThinkingLevel::Auto,
    }
}

fn role_model_v1(
    db: &Db,
    key: &str,
    role: Profile,
    setting: &RoleModel,
) -> Result<schema::RoleModelV1, Error> {
    let choice = launch_choice(db, key, role)?;
    let starts_on = choice.as_ref().map(SessionModel::label);
    let (starts_on_model, starts_on_effort) =
        choice.map_or((None, None), |choice| (Some(choice.model), choice.thinking));
    Ok(schema::RoleModelV1 {
        model: setting.model.clone(),
        effort: setting.effort.map(effort_v1).transpose()?.flatten(),
        configured_effort: setting
            .effort
            .filter(|level| *level == ThinkingLevel::Persistent)
            .map(|level| level.name().to_owned()),
        starts_on,
        starts_on_effort,
        starts_on_model,
    })
}

fn blast_v1(b: BlastRadius) -> schema::BlastRadiusV1 {
    schema::BlastRadiusV1 {
        confirm: confirm_v1(b.confirm),
        roles: b
            .roles
            .into_iter()
            .map(|r| schema::RoleReachV1 {
                role: r.role,
                rule_diff: schema::RuleDiffV1 {
                    added: r.rule_diff.added,
                    changed: r.rule_diff.changed,
                    removed: r.rule_diff.removed,
                },
                text_diff: r.text_diff,
            })
            .collect(),
        sessions: schema::SessionsReachV1 {
            told_now: b.sessions.told_now,
            next_dispatch: b.sessions.next_dispatch,
            next_start: b.sessions.next_start,
            pane_gone: b.sessions.pane_gone,
        },
        problems: b
            .problems
            .into_iter()
            .map(|p| schema::ProblemV1 {
                kind: match p.kind() {
                    ProblemKind::PlaceholderMissing => schema::ProblemKindV1::PlaceholderMissing,
                    ProblemKind::IdCollision => schema::ProblemKindV1::IdCollision,
                    ProblemKind::DanglingRef => schema::ProblemKindV1::DanglingRef,
                    ProblemKind::Stack => schema::ProblemKindV1::Stack,
                    ProblemKind::Template => schema::ProblemKindV1::Template,
                },
                role: p.role,
                detail: p.detail,
            })
            .collect(),
    }
}

fn includes(body: Vec<schema::StackIncludeBodyV1>) -> Vec<Include> {
    body.into_iter()
        .map(|i| Include {
            part: i.part,
            disabled_rules: i.disabled_rules,
        })
        .collect()
}

/// The op a change names.
fn part_op(change: schema::PartChangeV1) -> PartOp {
    use schema::PartChangeV1 as C;
    match change {
        C::SetBlock { block, text } => block_op(block, Some(text)),
        C::ResetBlock { block } => block_op(block, None),
        C::AddRule {
            id,
            text,
            examples,
            when,
            place: at,
        } => PartOp::AddRule(NewRule {
            id,
            text,
            examples: examples.into_iter().map(example).collect(),
            when: rule_when(when),
            place: at.map_or(Place::Shipped, place),
        }),
        C::EditRule {
            rule,
            text,
            examples,
            active,
            when,
            place: at,
        } => PartOp::EditRule {
            rule,
            patch: RulePatch {
                text,
                examples: examples.map(|e| e.into_iter().map(example).collect()),
                active,
                when: when.map(rule_when),
                place: at.map(place),
            },
        },
        C::DeleteRule { rule } => PartOp::DeleteRule { rule },
        C::Restore { rev } => PartOp::Restore { rev },
        C::RestoreRule { rule, rev } => PartOp::RestoreRule { rule, rev },
        C::Reset => PartOp::Reset,
        C::Fork { role } => PartOp::Fork { role },
        C::Promote {
            id,
            title,
            rules,
            block,
            roles,
        } => PartOp::Promote(Promote {
            id,
            title,
            rules,
            block: block.map(ruled_block),
            roles: roles.into_iter().map(|p| (p.role, p.position)).collect(),
        }),
        C::Delete => PartOp::Delete,
    }
}

/// The op setting (`Some`) or resetting (`None`) a block.
fn block_op(block: schema::BlockNameV1, text: Option<String>) -> PartOp {
    match (block, text) {
        (schema::BlockNameV1::Header, Some(text)) => PartOp::SetBlock {
            block: RuledBlock::Header,
            text,
        },
        (schema::BlockNameV1::Footer, Some(text)) => PartOp::SetBlock {
            block: RuledBlock::Footer,
            text,
        },
        (schema::BlockNameV1::Body, Some(text)) => PartOp::SetBody { text },
        (schema::BlockNameV1::Header, None) => PartOp::ResetBlock {
            block: RuledBlock::Header,
        },
        (schema::BlockNameV1::Footer, None) => PartOp::ResetBlock {
            block: RuledBlock::Footer,
        },
        (schema::BlockNameV1::Body, None) => PartOp::ResetBody,
    }
}

/// `op` on part `id`, saved under `confirm`, then the rebrief.
async fn part_write(
    call: &Call,
    key: &str,
    id: &str,
    op: PartOp,
    sent: schema::ConfirmV1,
    note: Option<String>,
) -> Result<Reply, ApiError> {
    assert_workspace(&call.deps.db(), key)?;
    let by = by(call, note.as_deref());
    let (done, briefs) = written(call, key, |db| {
        run_part_op(db, key, id, &op, &confirm(sent), &by)
    })
    .await?;
    ok(part_written(done, briefs))
}

// ── roles ───────────────────────────────────────────────────────────────────────────────────────────────────────

#[utoipa::path(
    get,
    path = "/roles",
    tag = "settings",
    params(Project),
    responses(
        (status = 200, description = "Every role, its stack of parts in reading order, the texts overlord writes for it, and its sessions", body = schema::RolesV1),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error)
    )
)]
async fn roles_read(
    call: Call,
    Query(Project { project }): Query<Project>,
) -> Result<Reply, ApiError> {
    let db = call.deps.db();
    assert_workspace(&db, &project)?;
    let catalogue = tools(&call.deps.env)?;
    let vigie = crate::vigie::config::enabled(&call.deps.env)?;
    let roles = Profile::ALL
        .into_iter()
        .map(|role| {
            role_v1(
                &db,
                &project,
                role,
                &ServerTexts::of(catalogue, role, vigie),
            )
        })
        .collect::<Result<_, _>>()?;
    ok(schema::RolesV1 { roles })
}

#[utoipa::path(
    get,
    path = "/roles/{role}/assembly",
    tag = "settings",
    params(("role" = Profile, Path), Project),
    responses(
        (status = 200, description = "What a session of the role reads of overlord's texts, rendered for a stand-in session: the whole prompt file, and in reading order overlord's MCP server instructions and tools for the role then the prompt file's pieces, each with where it comes from, what a write edits to change it, and whether overlord generated it", body = schema::AssemblyV1),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "No such workspace, or the role's prompt does not render", body = schema::Error)
    )
)]
async fn role_assembly(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(RolePath { role }): Path<RolePath>,
) -> Result<Reply, ApiError> {
    let db = call.deps.db();
    assert_workspace(&db, &project)?;
    let catalogue = tools(&call.deps.env)?;
    let server = ServerTexts::of(
        catalogue,
        role,
        crate::vigie::config::enabled(&call.deps.env)?,
    );
    let a = assembly(&db, &project, role)?;
    let mut parts = vec![schema::PartTextV1 {
        source: schema::SourceV1::OverlordMcpInstructions {
            server: OVERLORD_SERVER.to_owned(),
        },
        text: server.instructions.to_owned(),
        editable: None,
        generated: Some(schema::GeneratedV1::McpInstructions),
    }];
    parts.extend(server.tools.iter().map(|t| schema::PartTextV1 {
        source: schema::SourceV1::OverlordTool {
            server: OVERLORD_SERVER.to_owned(),
            name: t.name.clone(),
        },
        text: t.description.clone(),
        editable: None,
        generated: Some(schema::GeneratedV1::Tools),
    }));
    parts.extend(a.pieces.into_iter().map(|piece| {
        let (source, editable) = match piece.source {
            Source::Fixed => (schema::SourceV1::OverlordFixed, None),
            Source::Block { part, block } => {
                let block = match block {
                    Block::Header => schema::BlockNameV1::Header,
                    Block::Footer => schema::BlockNameV1::Footer,
                    Block::Body => schema::BlockNameV1::Body,
                };
                (
                    schema::SourceV1::OverlordBlock {
                        part: part.clone(),
                        block,
                    },
                    Some(schema::EditRefV1 {
                        part,
                        block: Some(block),
                        rule: None,
                    }),
                )
            }
            Source::Rule { part, id, origin } => (
                schema::SourceV1::OverlordRule {
                    part: part.clone(),
                    id: id.clone(),
                    origin: origin_v1(origin),
                },
                Some(schema::EditRefV1 {
                    part,
                    block: None,
                    rule: Some(id),
                }),
            ),
        };
        schema::PartTextV1 {
            source,
            text: piece.text,
            editable: editable.filter(|_| piece.generated.is_none()),
            generated: piece.generated.map(generated_v1),
        }
    }));
    ok(schema::AssemblyV1 {
        exact: schema::AssemblyExactV1::OverlordOnly,
        role,
        text: a.text,
        parts,
    })
}

#[utoipa::path(
    post,
    path = "/roles/{role}/stack/preview",
    tag = "settings",
    params(("role" = Profile, Path), Project),
    request_body(content = schema::StackPreviewBodyV1),
    responses(
        (status = 200, description = "What setting the role's stack would do, nothing saved: the confirm its write restates, the role's prompt before and after, its sessions, the problems it brings", body = schema::BlastRadiusV1),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn stack_preview(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(RolePath { role }): Path<RolePath>,
    Json(body): Json<schema::StackPreviewBodyV1>,
) -> Result<Reply, ApiError> {
    let db = call.deps.db();
    assert_workspace(&db, &project)?;
    let stack = body.includes.map(includes);
    let blast = preview_stack(&db, &project, role, stack.as_deref(), &by(&call, None))
        .map_err(edit_error)?;
    ok(blast_v1(blast))
}

#[utoipa::path(
    put,
    path = "/roles/{role}/stack",
    tag = "settings",
    params(("role" = Profile, Path), Project),
    request_body(content = schema::StackBodyV1),
    responses(
        (status = 200, description = "The role's stack is saved, a new revision; every brief is rewritten and re-sent to the sessions holding a ticket", body = schema::StackWrittenV1),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), no such workspace, or the stack's revision moved since the preview", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 422, description = "Refused: the stack breaks an invariant (Common first, a part twice, another role's part, the role's own parts apart, an identity rule switched off) or brings a problem to a part it reads", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn stack_set(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(RolePath { role }): Path<RolePath>,
    Json(body): Json<schema::StackBodyV1>,
) -> Result<Reply, ApiError> {
    call.user_only(PROMPT_WRITE)?;
    assert_workspace(&call.deps.db(), &project)?;
    let stack = includes(body.includes);
    let by = by(&call, None);
    let (revision, briefs) = written(&call, &project, |db| {
        run_stack_op(
            db,
            &project,
            role,
            Some(&stack),
            &confirm(body.confirm),
            &by,
        )
    })
    .await?;
    ok(schema::StackWrittenV1 {
        role,
        revision,
        briefs,
    })
}

#[utoipa::path(
    delete,
    path = "/roles/{role}/stack",
    tag = "settings",
    params(("role" = Profile, Path), Project),
    request_body(content = schema::ConfirmBodyV1),
    responses(
        (status = 200, description = "The role reads the shipped stack again, a new revision; every brief is rewritten and re-sent to the sessions holding a ticket", body = schema::StackWrittenV1),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), no such workspace, or the stack's revision moved since the preview", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 422, description = "Refused: the shipped stack brings a problem to a part the workspace changed", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn stack_reset(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(RolePath { role }): Path<RolePath>,
    Json(body): Json<schema::ConfirmBodyV1>,
) -> Result<Reply, ApiError> {
    call.user_only(PROMPT_WRITE)?;
    assert_workspace(&call.deps.db(), &project)?;
    let by = by(&call, None);
    let (revision, briefs) = written(&call, &project, |db| {
        run_stack_op(db, &project, role, None, &confirm(body.confirm), &by)
    })
    .await?;
    ok(schema::StackWrittenV1 {
        role,
        revision,
        briefs,
    })
}

#[utoipa::path(
    put,
    path = "/roles/{role}/model",
    tag = "settings",
    params(("role" = Profile, Path), Project),
    request_body(content = schema::RoleModelBodyV1),
    responses(
        (status = 200, description = "The role's model and effort are saved: new sessions of the role start on them, live ones keep theirs", body = schema::RoleModelV1),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), no such workspace, or refused: the model is no `provider/id`, or carries an `:effort` suffix", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn role_model_set(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(RolePath { role }): Path<RolePath>,
    Json(body): Json<schema::RoleModelBodyV1>,
) -> Result<Reply, ApiError> {
    call.user_only(MODEL_WRITE)?;
    let effort = match (body.effort, body.configured_effort.as_deref()) {
        (legacy, None) => legacy.map(effort_level),
        (None, Some("persistent")) => Some(ThinkingLevel::Persistent),
        _ => {
            return Err(
                Error::refused("set effort or a supported configuredEffort, not both").into(),
            );
        }
    };
    let db = call.deps.db();
    assert_workspace(&db, &project)?;
    let setting = write_role_model(
        &db,
        &project,
        role,
        &RoleModel {
            model: body.model,
            effort,
        },
        call.now(),
    )?;
    ok(role_model_v1(&db, &project, role, &setting)?)
}

// ── parts ───────────────────────────────────────────────────────────────────────────────────────────────────────

#[utoipa::path(
    get,
    path = "/parts",
    tag = "settings",
    params(Project),
    responses(
        (status = 200, description = "Every part, the shipped ones in Settings' order then the workspace's own, each with who reads it, its rule counts and revision", body = schema::PartsV1),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error)
    )
)]
async fn parts_read(
    call: Call,
    Query(Project { project }): Query<Project>,
) -> Result<Reply, ApiError> {
    let db = call.deps.db();
    assert_workspace(&db, &project)?;
    let mut all = repo_parts();
    all.extend(workspace_parts(&db, &project)?);
    let parts = all
        .iter()
        .map(|p| summary(&db, &project, p))
        .collect::<Result<_, _>>()?;
    ok(schema::PartsV1 { parts })
}

#[utoipa::path(
    post,
    path = "/parts",
    tag = "settings",
    params(Project),
    request_body(content = schema::NewPartBodyV1),
    responses(
        (status = 200, description = "The new shared part, included by the roles named; promoted rules or block moved into it from `from`, a repo rule switched off there", body = schema::PartWrittenV1),
        (status = 400, description = "The body or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "`from` names a part or rule the workspace does not have", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), no such workspace, or `from`'s part moved since the preview", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 422, description = "Refused: a bad or taken id, no title, a position outside a stack, `from` without `confirm`, or a problem it brings to a role's stack", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn part_create(
    call: Call,
    Query(Project { project }): Query<Project>,
    Json(body): Json<schema::NewPartBodyV1>,
) -> Result<Reply, ApiError> {
    call.user_only(PROMPT_WRITE)?;
    assert_workspace(&call.deps.db(), &project)?;
    let roles: Vec<(Profile, usize)> = body.roles.iter().map(|p| (p.role, p.position)).collect();
    let Some(from) = body.from else {
        let new = NewPart {
            id: body.id,
            title: body.title,
            kind: match body.kind {
                schema::PartKindV1::Ruled => Kind::Ruled,
                schema::PartKindV1::Prose => Kind::Prose,
            },
            roles,
        };
        let by = by(&call, body.note.as_deref());
        let (done, briefs) =
            written(&call, &project, |db| create_part(db, &project, &new, &by)).await?;
        return ok(part_written(done, briefs));
    };
    let Some(sent) = body.confirm else {
        return Err(ApiError::http(
            StatusCode::UNPROCESSABLE_ENTITY,
            "a promotion changes its source part: restate the source's confirm from its preview",
        ));
    };
    let op = PartOp::Promote(Promote {
        id: body.id,
        title: body.title,
        rules: from.rules,
        block: from.block.map(ruled_block),
        roles,
    });
    part_write(&call, &project, &from.part, op, sent, body.note).await
}

#[utoipa::path(
    get,
    path = "/parts/{id}",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The part with its text: a ruled part's header, rules (switched-off ones included) and footer, a prose part's body; each as a template and rendered", body = schema::PartV1),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "The workspace has no part of this id", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error)
    )
)]
async fn part_read(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(PartPath { id }): Path<PartPath>,
) -> Result<Reply, ApiError> {
    let db = call.deps.db();
    assert_workspace(&db, &project)?;
    let p = find_part(&db, &project, &id)?;
    ok(part_v1(&db, &project, &p)?)
}

#[utoipa::path(
    delete,
    path = "/parts/{id}",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), Project),
    request_body(content = schema::ConfirmBodyV1),
    responses(
        (status = 200, description = "The workspace's part is deleted: every stack reading it no longer does; its history is kept", body = schema::PartWrittenV1),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The workspace has no part of this id", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), no such workspace, or the part moved since the preview (its revision, or the roles reading it)", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 422, description = "Refused: a shipped part is never deleted", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn part_delete(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(PartPath { id }): Path<PartPath>,
    Json(body): Json<schema::ConfirmBodyV1>,
) -> Result<Reply, ApiError> {
    call.user_only(PROMPT_WRITE)?;
    part_write(
        &call,
        &project,
        &id,
        PartOp::Delete,
        body.confirm,
        body.note,
    )
    .await
}

#[utoipa::path(
    post,
    path = "/parts/{id}/preview",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), Project),
    request_body(content = schema::PreviewBodyV1),
    responses(
        (status = 200, description = "What the change would do, nothing saved: the confirm its write restates, each role whose prompt changes (its rule ids and a unified diff), its sessions as of now, and the problems it brings", body = schema::BlastRadiusV1),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The workspace has no part, rule or revision the change names", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 422, description = "The change itself is refused as stated (a bad id, a tagged text, an op the part's kind lacks)", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn part_preview(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(PartPath { id }): Path<PartPath>,
    Json(body): Json<schema::PreviewBodyV1>,
) -> Result<Reply, ApiError> {
    let db = call.deps.db();
    assert_workspace(&db, &project)?;
    let op = part_op(body.change);
    let blast = preview_part_op(&db, &project, &id, &op, &by(&call, None)).map_err(edit_error)?;
    ok(blast_v1(blast))
}

#[utoipa::path(
    put,
    path = "/parts/{id}/blocks/{block}",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), ("block" = schema::BlockNameV1, Path), Project),
    request_body(content = schema::BlockBodyV1),
    responses(
        (status = 200, description = "The block is the workspace's text, a new revision; every brief is rewritten and re-sent to the sessions holding a ticket", body = schema::PartWrittenV1),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The workspace has no part of this id", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), no such workspace, or the part moved since the preview", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 422, description = "Refused: a header or footer of a prose part, a body of a ruled one, tag lines in the text, or a problem it brings to a role's stack", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn block_set(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(BlockPath { id, block }): Path<BlockPath>,
    Json(body): Json<schema::BlockBodyV1>,
) -> Result<Reply, ApiError> {
    call.user_only(PROMPT_WRITE)?;
    let bytes = body.text.len();
    let reply = part_write(
        &call,
        &project,
        &id,
        block_op(block, Some(body.text)),
        body.confirm,
        body.note,
    )
    .await?;
    Ok(reply.detail(format!("{bytes} bytes")))
}

#[utoipa::path(
    delete,
    path = "/parts/{id}/blocks/{block}",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), ("block" = schema::BlockNameV1, Path), Project),
    request_body(content = schema::ConfirmBodyV1),
    responses(
        (status = 200, description = "The block reads the shipped text again (empty for a part the workspace made), a new revision", body = schema::PartWrittenV1),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The workspace has no part of this id", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), no such workspace, or the part moved since the preview", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 422, description = "Refused: a block the part's kind lacks, or a problem it brings to a role's stack", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn block_reset(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(BlockPath { id, block }): Path<BlockPath>,
    Json(body): Json<schema::ConfirmBodyV1>,
) -> Result<Reply, ApiError> {
    call.user_only(PROMPT_WRITE)?;
    part_write(
        &call,
        &project,
        &id,
        block_op(block, None),
        body.confirm,
        body.note,
    )
    .await
}

// ── rules ───────────────────────────────────────────────────────────────────────────────────────────────────────

#[utoipa::path(
    get,
    path = "/parts/{id}/rules",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The part's rules in the order a session reads them, switched-off ones in their place, each as a template and rendered; none for a prose part", body = schema::RulesV1),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "The workspace has no part of this id", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error)
    )
)]
async fn rules_read(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(PartPath { id }): Path<PartPath>,
) -> Result<Reply, ApiError> {
    let db = call.deps.db();
    assert_workspace(&db, &project)?;
    let p = find_part(&db, &project, &id)?;
    ok(schema::RulesV1 {
        rules: rules_of(&db, &project, &p)?,
        part: p.id,
        version: brief_version(&db, &project)?,
    })
}

#[utoipa::path(
    post,
    path = "/parts/{id}/rules",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), Project),
    request_body(content = schema::NewRuleBodyV1),
    responses(
        (status = 200, description = "The rule is the workspace's own, a new revision; every brief is rewritten and re-sent to the sessions holding a ticket", body = schema::PartWrittenV1),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The workspace has no part of this id", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), no such workspace, or the part moved since the preview", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 422, description = "Refused: a bad id, one the part has, empty or tagged text, a place after no rule of the part, a prose part, or a problem it brings to a role's stack (an id another part of the stack gives a rule, a value the stack does not fill)", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn rule_add(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(PartPath { id }): Path<PartPath>,
    Json(body): Json<schema::NewRuleBodyV1>,
) -> Result<Reply, ApiError> {
    call.user_only(PROMPT_WRITE)?;
    let op = PartOp::AddRule(NewRule {
        id: body.id,
        text: body.text,
        examples: body.examples.into_iter().map(example).collect(),
        when: rule_when(body.when),
        place: body.place.map_or(Place::Shipped, place),
    });
    part_write(&call, &project, &id, op, body.confirm, body.note).await
}

#[utoipa::path(
    get,
    path = "/parts/{id}/rules/{rule}",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), ("rule" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The rule, as a template and rendered", body = schema::RuleV1),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "The workspace has no part of this id, or the part no rule of this id", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error)
    )
)]
async fn rule_read(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(RulePath { id, rule }): Path<RulePath>,
) -> Result<Reply, ApiError> {
    let db = call.deps.db();
    assert_workspace(&db, &project)?;
    let p = find_part(&db, &project, &id)?;
    let found = rules_of(&db, &project, &p)?
        .into_iter()
        .find(|r| r.id == rule)
        .ok_or_else(|| Error::NotFound(format!("part `{id}` has no rule `{rule}`")))?;
    ok(found)
}

#[utoipa::path(
    put,
    path = "/parts/{id}/rules/{rule}",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), ("rule" = String, Path, min_length = 1), Project),
    request_body(content = schema::RulePatchBodyV1),
    responses(
        (status = 200, description = "The rule as patched, a new revision (a repo rule patched back to what ships drops the workspace's row); every brief is rewritten and re-sent to the sessions holding a ticket", body = schema::PartWrittenV1),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The workspace has no part of this id, or the part no rule of this id", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), no such workspace, or the part moved since the preview", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 422, description = "Refused: empty or tagged text, the common prompt's identity rule switched off, a place after no rule of the part, or a problem it brings to a role's stack", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn rule_edit(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(RulePath { id, rule }): Path<RulePath>,
    Json(body): Json<schema::RulePatchBodyV1>,
) -> Result<Reply, ApiError> {
    call.user_only(PROMPT_WRITE)?;
    let bytes = body.text.as_ref().map_or(0, String::len);
    let op = PartOp::EditRule {
        rule,
        patch: RulePatch {
            text: body.text,
            examples: body.examples.map(|e| e.into_iter().map(example).collect()),
            active: body.active,
            when: body.when.map(rule_when),
            place: body.place.map(place),
        },
    };
    let reply = part_write(&call, &project, &id, op, body.confirm, body.note).await?;
    Ok(reply.detail(format!("{bytes} bytes")))
}

#[utoipa::path(
    delete,
    path = "/parts/{id}/rules/{rule}",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), ("rule" = String, Path, min_length = 1), Project),
    request_body(content = schema::ConfirmBodyV1),
    responses(
        (status = 200, description = "A rule of the workspace's own is deleted; a repo rule's edit is dropped, its shipped text read again; a new revision", body = schema::PartWrittenV1),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The workspace has no part of this id, or the part no rule of this id", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), no such workspace, or the part moved since the preview", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 422, description = "Refused: a problem it brings to a role's stack", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn rule_delete(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(RulePath { id, rule }): Path<RulePath>,
    Json(body): Json<schema::ConfirmBodyV1>,
) -> Result<Reply, ApiError> {
    call.user_only(PROMPT_WRITE)?;
    part_write(
        &call,
        &project,
        &id,
        PartOp::DeleteRule { rule },
        body.confirm,
        body.note,
    )
    .await
}

// ── fork, history ───────────────────────────────────────────────────────────────────────────────────────────────

#[utoipa::path(
    post,
    path = "/parts/{id}/fork",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), Project),
    request_body(content = schema::ForkBodyV1),
    responses(
        (status = 200, description = "A copy of the shared part as the role reads it (`<id>-<role>`), the role's own, read right before its own parts (in the part's place when the part was read there); the answer names the copy", body = schema::PartWrittenV1),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The workspace has no part of this id", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), no such workspace, or the part moved since the preview", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 422, description = "Refused: the common prompt, a part already a role's own, a role that does not read it, a copy's id already taken", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn part_fork(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(PartPath { id }): Path<PartPath>,
    Json(body): Json<schema::ForkBodyV1>,
) -> Result<Reply, ApiError> {
    call.user_only(PROMPT_WRITE)?;
    part_write(
        &call,
        &project,
        &id,
        PartOp::Fork { role: body.role },
        body.confirm,
        body.note,
    )
    .await
}

/// One revision of part `p` as it reads over today's shipped text: whole (`source`), and block by block and rule by
/// rule, its rules rendered with `values`.
fn revision_v1(p: &Part, r: Revision, values: &Values) -> Result<schema::RevisionV1, Error> {
    let (source, header, footer, body, rules) = match p.kind {
        Kind::Ruled => {
            let doc = apply(&p.shipped_doc()?, &r.layer);
            let rules = rule_views(p, &r.layer)?
                .iter()
                .map(|v| rule_v1(p, v, values))
                .collect();
            (
                doc.to_toml()?,
                Some(doc.header),
                Some(doc.footer),
                None,
                rules,
            )
        }
        Kind::Prose => {
            let body = apply_prose(p.shipped.unwrap_or_default(), &r.layer);
            (body.clone(), None, None, Some(body), Vec::new())
        }
    };
    Ok(schema::RevisionV1 {
        rev: r.rev,
        by: r.by,
        note: r.note,
        ts: r.ts,
        source,
        header,
        footer,
        body,
        rules,
    })
}

#[utoipa::path(
    get,
    path = "/parts/{id}/revisions",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "Every save of the part, oldest first, each as it reads over today's shipped text", body = schema::RevisionsV1),
        (status = 400, description = "The path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "The workspace has no part of this id", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error)
    )
)]
async fn revisions_read(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(PartPath { id }): Path<PartPath>,
) -> Result<Reply, ApiError> {
    let db = call.deps.db();
    assert_workspace(&db, &project)?;
    let p = find_part(&db, &project, &id)?;
    let values = part_values(&db, &project, &p)?;
    let revisions = revisions(&db, &project, &id)?
        .into_iter()
        .map(|r| revision_v1(&p, r, &values))
        .collect::<Result<_, Error>>()?;
    ok(schema::RevisionsV1 {
        part: p.id,
        revisions,
    })
}

#[utoipa::path(
    post,
    path = "/parts/{id}/restore",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), Project),
    request_body(content = schema::RestoreBodyV1),
    responses(
        (status = 200, description = "The part reads as revision `rev` did, saved as a new revision", body = schema::PartWrittenV1),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The workspace has no part of this id, or the part no such revision", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), no such workspace, or the part moved since the preview", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 422, description = "Refused: a problem it brings to a role's stack", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn part_restore(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(PartPath { id }): Path<PartPath>,
    Json(body): Json<schema::RestoreBodyV1>,
) -> Result<Reply, ApiError> {
    call.user_only(PROMPT_WRITE)?;
    part_write(
        &call,
        &project,
        &id,
        PartOp::Restore { rev: body.rev },
        body.confirm,
        body.note,
    )
    .await
}

#[utoipa::path(
    post,
    path = "/parts/{id}/reset",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), Project),
    request_body(content = schema::ConfirmBodyV1),
    responses(
        (status = 200, description = "The shipped part reads as shipped, the workspace's layer emptied, saved as a new revision", body = schema::PartWrittenV1),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The workspace has no part of this id", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), no such workspace, or the part moved since the preview", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 422, description = "Refused: a part the workspace made has nothing shipped to reset to, or a problem it brings to a role's stack", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn part_reset(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(PartPath { id }): Path<PartPath>,
    Json(body): Json<schema::ConfirmBodyV1>,
) -> Result<Reply, ApiError> {
    call.user_only(PROMPT_WRITE)?;
    part_write(&call, &project, &id, PartOp::Reset, body.confirm, body.note).await
}

#[utoipa::path(
    post,
    path = "/parts/{id}/rules/{rule}/restore",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), ("rule" = String, Path, min_length = 1), Project),
    request_body(content = schema::RestoreBodyV1),
    responses(
        (status = 200, description = "The rule reads as revision `rev` had it, the rest of the part as it is, saved as a new revision: a rule of the workspace's own written since is deleted, a repo rule unedited then reads as shipped", body = schema::PartWrittenV1),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The workspace has no part of this id, the part no such revision, or no such rule then or now", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), no such workspace, or the part moved since the preview", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 422, description = "Refused: a prose part has no rules, or a problem it brings to a role's stack", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn rule_restore(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(RulePath { id, rule }): Path<RulePath>,
    Json(body): Json<schema::RestoreBodyV1>,
) -> Result<Reply, ApiError> {
    call.user_only(PROMPT_WRITE)?;
    part_write(
        &call,
        &project,
        &id,
        PartOp::RestoreRule {
            rule,
            rev: body.rev,
        },
        body.confirm,
        body.note,
    )
    .await
}
