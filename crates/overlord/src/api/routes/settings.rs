//! The settings page as API operations: every row `overlord config get` builds, with
//! its tab, whether it differs from its default and whether its `when` shows it; the writes `config set|unset` make
//! (a row whose editor is another verb runs that verb for the user's session alone); the catalog's models; the allowlists'
//! chats (Vigie's); and the sealed secrets, whose value is never answered nor recorded.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::sync::Arc;

use axum::Extension;
use axum::http::StatusCode;
use overlord_core::http::encode_uri_component;
use overlord_core::main_only::main_only;
use overlord_core::{Env, Error};
use overlord_db::Db;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use utoipa_axum::router::{OpenApiRouter, UtoipaMethodRouterExt};
use utoipa_axum::routes;

use crate::api::extract::{Json, Path, Query, RawBody, decode};
use crate::api::gate::{BodyCap, audited, read};
use crate::api::http::{Params, param};
use crate::api::schema::{self, Project};
use crate::api::setup::{CatalogFn, model_keys, no_tool_choice, read_catalog};
use crate::api::{ApiError, BODY_MAX, Call, Principal, Reply, Shared, Target, Verbs, ok};
use crate::catalog::{
    load_bare_picker_catalog, load_gateway_no_tools, load_native_embedding_models,
    load_picker_efforts,
};
use crate::config::layout::arrange;
use crate::config::row::{AllowlistSource, Section, SettingRow, is_changed, visible_rows};
use crate::config::settings::plan_set_with_model_choice;
use crate::config::stored::{
    FALLBACK_OFF, FALLBACK_SETTING, MEMORY_API_MODEL, MODEL_CHOICE_SETTINGS, WATCHERS_MODEL,
    stored_model_choice,
};
use crate::config::{
    OwnVerb, Planned, Setting, Writer, control_kind, overlord_writes, plan_unset, reread, settings,
    user_decides, written_detail,
};
use crate::memory::embed::{is_native_embedding_selector, mimic_embedding_selector};
use crate::mimic::Gateway;
use crate::secrets::store::valid_name;
use crate::secrets::{PutKind, Scope, SecretStore};
use crate::session_files::session::SessionModel;
use crate::store::sessions::main_name;
use crate::store::workspaces::assert_workspace;
use crate::vigie::client::{Request, Timeout};
use crate::vigie::config;
use crate::vigie::forward;
use crate::vigie::merge::{
    MODEL_ROWS, health, health_row, in_workspace_row, merge, omp_model_selectors,
};
use crate::watcher::{call as watcher_call, is_native_effort};

/// How long one catalog read answers `GET /models`, in seconds.
const MODELS_TTL: f64 = 60.0;

/// What this group may be handed instead of its production default: the model catalog's reader. A row's own verb
/// runs through `ApiDeps::verbs`.
#[derive(Default, Clone)]
pub struct SettingsSeams {
    pub fetch_catalog: Option<CatalogFn>,
}

impl fmt::Debug for SettingsSeams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SettingsSeams")
            .field("fetch_catalog", &self.fetch_catalog.is_some())
            .finish()
    }
}

/// A row's own `overlord` verb, run in-process for the user's session.
/// `panel`: the caller is the user's web session; any other caller holds only a token, and a verb acting for
/// the user then waits for the panel's approval ([`Verbs::run_from_token`]).
struct OwnVerbs<'a> {
    verbs: &'a dyn Verbs,
    panel: bool,
}

impl OwnVerb for OwnVerbs<'_> {
    fn run(&self, argv: &[String]) -> Result<(), Error> {
        let ran = if self.panel {
            self.verbs.run(argv)
        } else {
            self.verbs.run_from_token(argv)
        };
        ran.map(|_| ())
    }
}

/// A row as the API answers it: changed, visible (its id among `shown`); a sealed secret reads set or unset.
fn api_row(row: &Setting, shown: &HashSet<String>) -> SettingRow {
    let mut shown_row = row.clone();
    if let Some(sealed) = &row.sealed {
        let word = if sealed.stored { "set" } else { "unset" };
        shown_row.value = Some(word.to_owned());
    }
    SettingRow {
        row: shown_row,
        changed: is_changed(row),
        visible: shown.contains(&row.id),
    }
}

/// The ids `when` keeps among `rows`: the API holds no edit in flight.
fn shown_ids(rows: &[Setting]) -> HashSet<String> {
    visible_rows(rows, &BTreeMap::new())
        .into_iter()
        .map(|r| r.id.clone())
        .collect()
}

/// A written row, re-read with every other so its `when` is judged against the values after the write.
fn written(db: &Db, env: &Env, key: &str, row: &Setting) -> Result<SettingRow, Error> {
    let mut rows: Vec<Setting> = settings(db, env, key)?
        .into_iter()
        .filter(|r| r.id != row.id)
        .collect();
    rows.push(row.clone());
    Ok(api_row(row, &shown_ids(&rows)))
}

/// A setting only the user's own hand changes ([`user_decides`]) is written by the user's signed-in panel alone: the
/// bearer and the client tokens sit in files every session reads. Every other id stays open to them.
fn user_decides_gate(call: &Call, id: &str) -> Result<(), ApiError> {
    if user_decides(id) {
        call.user_only(&format!(
            "only the user's signed-in panel changes {id}: its row in Settings"
        ))?;
    }
    Ok(())
}

/// `overlord config set`'s main gate: a main-only id is refused the bearer, a caller with no workspace identity, in
/// its gate's words; the user's session passes as their panel did.
fn main_gate(call: &Call, key: &str, id: &str) -> Result<(), Error> {
    if let Some((_, does)) = main_only(id)
        && !call.from_web_session()
    {
        let main = main_name(&call.deps.db(), key)?;
        return Err(Error::refused(format!(
            "only {main}, this workspace's main session, {does}: message it what should change"
        )));
    }
    Ok(())
}

/// Whether the setting `id` of the workspace `key` is Vigie's: Vigie is on and the id is not one of Overlord's own
/// ([`overlord_writes`]). Vigie's rows are whatever its `GET /v1/settings` lists, so a setting Vigie adds is written to
/// Vigie with no list to keep here; an id neither knows is refused by Vigie (404). While Vigie is off every id is
/// Overlord's, and one it does not know is refused in `config set`'s words.
async fn vigie_owns(call: &Call, key: &str, id: &str) -> Result<bool, Error> {
    let deps = Arc::clone(&call.deps);
    let (key, id) = (key.to_owned(), id.to_owned());
    tokio::task::spawn_blocking(move || {
        let db = deps.db();
        assert_workspace(&db, &key)?;
        Ok(config::enabled(&deps.env)? && !overlord_writes(&db, &deps.env, &key, &id)?)
    })
    .await
    .map_err(Error::internal)?
}

/// Who writes: a session as the user's panel did, its row's own verb run for it; the bearer as `api`.
fn caller_of(call: &Call) -> Option<String> {
    match &call.principal {
        Some(Principal::Session { subject, .. }) => Some(format!("web:{subject}")),
        _ => None,
    }
}

/// Run one `config set|unset` write off the async workers, then answer the row. A row's own verb runs a whole verb (a
/// session's model restarts the session): it runs with the db's guard dropped, and the row is read back after it.
async fn write_setting<F>(
    call: &Call,
    key: String,
    id: String,
    reset: bool,
    plan: F,
) -> Result<(Setting, SettingRow), Error>
where
    F: FnOnce(&Db, &Env, &Writer<'_>) -> Result<Planned, Error> + Send + 'static,
{
    let session = caller_of(call);
    let panel = call.from_web_session();
    let deps = Arc::clone(&call.deps);
    tokio::task::spawn_blocking(move || {
        let own = OwnVerbs {
            verbs: deps.verbs.as_ref(),
            panel,
        };
        let writer = match &session {
            Some(caller) => Writer {
                caller: Some(caller.as_str()),
                own_verb: Some(&own),
            },
            None => Writer {
                caller: Some("api"),
                own_verb: None,
            },
        };
        let db = deps.db();
        let (row, db) = match plan(&db, &deps.env, &writer)? {
            Planned::Written(row) => (*row, db),
            Planned::OwnVerb(verb) => {
                drop(db);
                own.run(&verb.argv)?;
                let db = deps.db();
                (reread(&db, &deps.env, &key, &id, reset, verb.gone)?, db)
            }
        };
        let answer = written(&db, &deps.env, &key, &row)?;
        Ok((row, answer))
    })
    .await
    .map_err(Error::internal)?
}

/// A write of a node's `nodes.exec.<node>` row (`value` none: its unset): the row answered, or none when `id` is no
/// enrolled node's row. Asked of the node, not stored: the settings library holds no node link.
async fn write_node_exec(
    call: &Call,
    key: &str,
    id: &str,
    value: Option<&str>,
) -> Result<Option<SettingRow>, Error> {
    if !id.starts_with(crate::node::exec_setting::ROW_PREFIX) {
        return Ok(None);
    }
    let deps = Arc::clone(&call.deps);
    let (key, id, value) = (key.to_owned(), id.to_owned(), value.map(str::to_owned));
    tokio::task::spawn_blocking(move || {
        let db = deps.db();
        let row = match &value {
            Some(value) => crate::node::exec_setting::set(&deps.nodes, &db, &key, &id, value)?,
            None => crate::node::exec_setting::unset(&deps.nodes, &db, &key, &id)?,
        };
        Ok(row.map(|row| api_row(&row, &shown_ids(std::slice::from_ref(&row)))))
    })
    .await
    .map_err(Error::internal)?
}

fn setting_target(params: Params<'_>) -> String {
    param(params, "id").to_owned()
}

fn secret_target(params: Params<'_>) -> String {
    format!("{}/{}", param(params, "scope"), param(params, "name"))
}

/// The `{scope}` parameter: a secret's scope ([`Scope`]).
fn scope_of(scope: &str) -> Result<Scope, ApiError> {
    Scope::parse(scope).ok_or_else(|| ApiError::Invalid(format!("no secret scope {scope}")))
}

/// A memoized read: its time and its answer.
type Memo<T> = Arc<tokio::sync::Mutex<Option<(f64, T)>>>;

/// The catalog's models, read at most once a [`MODELS_TTL`].
#[derive(Clone, Default)]
struct Models {
    chat: Memo<schema::Models>,
    bare: Memo<crate::swarm::models::Catalog>,
}

/// Raw Mimic and provider-qualified native embedding IDs, shared by the picker and its write guard.
#[derive(Clone, Default)]
struct EmbeddingModels(Memo<Vec<String>>);

impl EmbeddingModels {
    async fn read<T>(
        &self,
        call: &Call,
        fresh: bool,
        select: impl FnOnce(&[String]) -> T,
    ) -> Result<T, Error> {
        let at = call.now();
        let mut memo = self.0.lock().await;
        if !fresh
            && let Some((read_at, ids)) = memo.as_ref()
            && at - read_at < MODELS_TTL
        {
            return Ok(select(ids));
        }
        let env = &call.deps.env;
        let (mimic, native) = tokio::join!(
            async { Gateway::of(env)?.embedding_models().await },
            load_native_embedding_models(env),
        );
        if let (Err(mimic), Err(native)) = (&mimic, &native) {
            return Err(Error::refused(format!(
                "the embedding catalog could not be read: {mimic}; {native}"
            )));
        }
        let mut ids: Vec<_> = mimic
            .into_iter()
            .flatten()
            .filter_map(|raw| mimic_embedding_selector(&raw).map(std::borrow::Cow::into_owned))
            .collect();
        ids.extend(
            native
                .into_iter()
                .flatten()
                .filter(|id| is_native_embedding_selector(id)),
        );
        let answer = select(&ids);
        *memo = Some((at, ids));
        Ok(answer)
    }
}

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct ModelsQuery {
    /// `embedding`: embedding IDs; `vigie`: the connected Vigie's route; `command`: one-shot inference route.
    #[param(nullable = false)]
    kind: Option<String>,
}

/// A setting's path.
#[derive(Debug, serde::Deserialize)]
struct SettingId {
    id: String,
}

/// A secret's path.
#[derive(Debug, serde::Deserialize)]
struct SecretPath {
    scope: String,
    name: String,
}

pub fn router() -> OpenApiRouter<Shared> {
    let models_cache = Models::default();
    let embeddings = EmbeddingModels::default();
    OpenApiRouter::new()
        .routes(read().on(routes!(settings_read)))
        .routes(
            read().on(routes!(models)
                .layer::<_, std::convert::Infallible>(Extension(models_cache))
                .layer(Extension(embeddings.clone()))),
        )
        .routes(read().on(routes!(allowlist_read)))
        .routes(
            audited("setting.set", Target::Params(setting_target))
                .cap(BodyCap::setting())
                .on(routes!(setting_set).layer(Extension(embeddings.clone()))),
        )
        .routes(
            audited("setting.set", Target::Params(setting_target))
                .cap(BodyCap::setting())
                .on(routes!(setting_model).layer(Extension(embeddings))),
        )
        .routes(
            audited("setting.remove", Target::Params(setting_target)).on(routes!(setting_remove)),
        )
        .routes(audited("setting.unset", Target::Params(setting_target)).on(routes!(setting_unset)))
        .routes(
            audited("secret.set", Target::Params(secret_target))
                .cap(BodyCap::secret())
                .on(routes!(secret_set)),
        )
        .routes(audited("secret.delete", Target::Params(secret_target)).on(routes!(secret_delete)))
}

#[utoipa::path(
    get,
    path = "/settings",
    tag = "settings",
    params(Project),
    responses(
        (status = 200, description = "The sections (groups) in drawing order, and every row of `overlord config get`; while Vigie is on, Vigie's rows (its scouts, models and prompts), or none of them while Vigie does not answer, and `vigie.url` carrying Vigie's health: its note the scheduler, the outbox and the last scans, its warning the events stuck, a clock off by more than 60 s, or Vigie not answering", body = schema::Settings),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "No such workspace", body = schema::Error)
    )
)]
async fn settings_read(
    call: Call,
    Query(Project { project }): Query<Project>,
) -> Result<Reply, ApiError> {
    let deps = Arc::clone(&call.deps);
    let key = project.clone();
    let (rows, model_choices) = tokio::task::spawn_blocking(move || {
        let db = deps.db();
        assert_workspace(&db, &key)?;
        let mut rows = settings(&db, &deps.env, &key)?;
        rows.extend(crate::node::exec_setting::rows(&deps.nodes, &db, &key)?);
        arrange(&mut rows);
        let shown = shown_ids(&rows);
        let mut model_choices = BTreeMap::new();
        for id in MODEL_CHOICE_SETTINGS {
            if let Some(choice) = stored_model_choice(&db, &key, id)? {
                model_choices.insert(id.to_owned(), choice);
            }
        }
        Ok::<_, Error>((
            rows.iter().map(|row| api_row(row, &shown)).collect(),
            model_choices,
        ))
    })
    .await
    .map_err(Error::internal)??;
    let rows = if config::enabled(&call.deps.env)? {
        // Vigie down, or answering anything but its rows: the page shows Overlord's own (§12 D11).
        let (vigie, found) = tokio::join!(
            forward::send_as(&call, Request::get("/settings"), false),
            health(&call.deps.env)
        );
        // Vigie not answering, refusing or not answering a list leaves the page Overlord's own; a list whose rows do
        // not fit is an error answer.
        let vigie = match vigie.ok().and_then(|answer| answer.json()) {
            Some(rows @ Value::Array(_)) => Some(
                serde_json::from_value::<Vec<SettingRow>>(rows).map_err(|why| {
                    Error::refused(format!("Vigie answered what does not fit: {why}"))
                })?,
            ),
            _ => None,
        };
        let mut rows = merge(rows, vigie, &project);
        health_row(&mut rows, &found, call.now());
        rows
    } else {
        rows
    };
    let sections = Section::ALL
        .iter()
        .map(|section| schema::SettingsSection {
            id: *section,
            title: section.title().to_owned(),
            lead: section.lead().to_owned(),
        })
        .collect();
    ok(schema::Settings {
        sections,
        rows,
        model_choices,
    })
}

#[utoipa::path(
    get,
    path = "/models",
    tag = "settings",
    params(ModelsQuery),
    responses(
        (status = 200, description = "Chat and embedding models, with ordered effort choices. `kind=vigie` respects the connected sidecar's capabilities", body = schema::Models),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "The model catalog could not be read", body = schema::Error)
    )
)]
async fn models(
    call: Call,
    Query(ModelsQuery { kind }): Query<ModelsQuery>,
    Extension(models): Extension<Models>,
    Extension(embeddings): Extension<EmbeddingModels>,
) -> Result<Reply, ApiError> {
    if kind.as_deref() == Some("embedding") {
        let answer = embeddings
            .read(&call, false, |ids| schema::Models {
                models: ids.to_vec(),
                efforts: ids.iter().map(|id| (id.clone(), Vec::new())).collect(),
                no_tool_choice: Vec::new(),
                no_tools: Vec::new(),
                no_messages: Vec::new(),
                no_commands: Vec::new(),
                thinking: BTreeMap::new(),
                command_efforts: BTreeMap::new(),
                notice: None,
            })
            .await?;
        return ok(answer);
    }
    if kind.as_deref() == Some("command") {
        let mut answer = chat_models(&call, &models).await?;
        if answer
            .models
            .iter()
            .any(|id| id.starts_with(watcher_call::PREFIX))
        {
            let at = call.now();
            let mut memo = models.bare.lock().await;
            if memo
                .as_ref()
                .is_none_or(|(read_at, _)| at - read_at >= MODELS_TTL)
            {
                *memo = Some((at, bare_picker(&call).await?));
            }
            if let Some((_, picker)) = memo.as_ref() {
                for id in answer
                    .models
                    .iter()
                    .filter(|id| id.starts_with(watcher_call::PREFIX))
                {
                    if let Some(levels) = picker.get(id) {
                        let levels = levels
                            .iter()
                            .filter(|level| !picker.contains_key(&format!("{id}:{level}")))
                            .cloned()
                            .collect();
                        answer.command_efforts.insert(id.clone(), levels);
                    } else {
                        answer.no_commands.push(id.clone());
                        answer.command_efforts.remove(id);
                    }
                }
            }
        }
        return ok(answer);
    }
    if kind.as_deref() != Some("vigie") {
        return ok(chat_models(&call, &models).await?);
    }
    let (answer, native) = tokio::join!(
        chat_models(&call, &models),
        omp_model_selectors(&call.deps.env)
    );
    let mut answer = answer?;
    // Keep every literal ID for interpreting saved text. Only the selectable subset is limited:
    // Vigie's native route persists text, not an exact model/effort pair.
    answer.no_messages.extend(
        answer
            .models
            .iter()
            .filter(|id| {
                !id.starts_with(watcher_call::PREFIX) && (!native || !vigie_native_model(id, None))
            })
            .cloned(),
    );
    answer
        .thinking
        .retain(|id, _| id.starts_with(watcher_call::PREFIX));
    answer.notice = Some(if native {
        "The connected Vigie uses the provider default effort for direct models."
    } else {
        "Direct providers are unavailable until the connected Vigie supports OMP model selection."
    }.to_owned());
    ok(answer)
}

async fn chat_models(call: &Call, models: &Models) -> Result<schema::Models, Error> {
    let at = call.now();
    // Held across the read: a request arriving meanwhile waits for it rather than reading the catalog again.
    let mut memo = models.chat.lock().await;
    if let Some((read_at, answer)) = memo.as_ref()
        && at - read_at < MODELS_TTL
    {
        return Ok(answer.clone());
    }
    // A failed read is not remembered: the next request reads the catalog again.
    let answer = read_chat_models(call).await?;
    *memo = Some((at, answer.clone()));
    Ok(answer)
}

async fn bare_picker(call: &Call) -> Result<crate::swarm::models::Catalog, Error> {
    load_bare_picker_catalog(&call.deps.env)
        .await
        .map_err(|why| Error::refused(why.to_string()))
}

async fn read_chat_models(call: &Call) -> Result<schema::Models, Error> {
    let seam = call.deps.seams.settings.fetch_catalog.as_ref();
    let catalog = read_catalog(&call.deps.env, seam).await?;
    let models = model_keys(&catalog);
    let (efforts, no_tools) = tokio::try_join!(
        load_picker_efforts(&call.deps.env, &models),
        load_gateway_no_tools(&call.deps.env, &models),
    )
    .map_err(|e| Error::refused(e.to_string()))?;
    let transport_efforts = |direct_messages: bool| {
        efforts
            .iter()
            .filter_map(|(key, levels)| {
                let levels: Vec<_> = levels
                    .iter()
                    .filter(|level| {
                        if key.starts_with(watcher_call::PREFIX) {
                            !direct_messages || watcher_call::EFFORTS.contains(&level.as_str())
                        } else {
                            is_native_effort(level)
                        }
                    })
                    .cloned()
                    .collect();
                (!levels.is_empty()).then(|| (key.clone(), levels))
            })
            .collect()
    };
    let no_messages = models
        .iter()
        .filter(|key| !messages_model(key))
        .cloned()
        .collect();
    Ok(schema::Models {
        models,
        no_tool_choice: no_tool_choice(&catalog),
        no_messages,
        no_commands: Vec::new(),
        no_tools,
        thinking: transport_efforts(true),
        command_efforts: transport_efforts(false),
        efforts,
        notice: None,
    })
}

#[utoipa::path(
    get,
    path = "/settings/allowlists/{source}",
    tag = "settings",
    params(("source" = inline(AllowlistSource), Path)),
    responses(
        (status = 200, description = "The allowlist's chats by name, then the source's others, read at most once a minute; the user's session only", body = schema::Allowlist),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "Vigie has no such source", body = schema::Error),
        (status = 409, description = "Not the user's session", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn allowlist_read(call: Call, Path(name): Path<String>) -> Result<Reply, ApiError> {
    // The names are private contacts: the bearer, any session's hand, gets the count `config get` shows and no more.
    call.user_only("the allowlists' chat names show only in the user's signed-in browser")?;
    let path = format!("/allowlists/{}", encode_uri_component(&name));
    forward::send_as(&call, Request::get(&path), false)
        .await?
        .reply::<schema::Allowlist>()
}

/// Vigie can execute native selectors but stores only text: accept IDs that can't be reinterpreted as a suffix.
fn vigie_native_model(model: &str, effort: Option<&str>) -> bool {
    effort.is_none() && !model.contains(':')
}

/// Mimic's Messages routes take an ID and parse `:<effort>`; a literal `:` in an ID cannot go through that encoding.
fn messages_model(model: &str) -> bool {
    model
        .strip_prefix(watcher_call::PREFIX)
        .is_none_or(|id| !id.contains(':'))
}

/// Model rows shown by the signed-in panel use the exact catalog and the same route as their picker.
/// Config files, CLI and bearer clients retain their original textual setting contract.
async fn check_panel_model(
    call: &Call,
    id: &str,
    value: &str,
    picked: Option<&SessionModel>,
    vigie: bool,
) -> Result<(), Error> {
    let off = id == FALLBACK_SETTING && value == FALLBACK_OFF;
    let is_model = if vigie {
        MODEL_ROWS.contains(&id)
    } else {
        MODEL_CHOICE_SETTINGS.contains(&id) && !off
    };
    if !is_model {
        if picked.is_some() && id != MEMORY_API_MODEL && !off {
            return Err(Error::refused(format!("{id} is not a model setting")));
        }
        return Ok(());
    }

    let catalog = read_chat_models(call).await?;
    let levels = match id {
        FALLBACK_SETTING => &catalog.efforts,
        WATCHERS_MODEL => &catalog.thinking,
        _ if vigie => &catalog.thinking,
        _ => &catalog.command_efforts,
    };
    let (model, effort) = match picked {
        Some(choice) if id == FALLBACK_SETTING => (&*choice.model, choice.thinking.as_deref()),
        _ if catalog.efforts.contains_key(value) => (value, None),
        _ => value
            .rsplit_once(':')
            .map_or((value, None), |(model, effort)| (model, Some(effort))),
    };
    let allows = |offered: &[String]| {
        effort.is_none_or(|effort| offered.iter().any(|level| level == effort))
    };
    let mimic = model.starts_with(watcher_call::PREFIX);
    let bare_mimic = mimic && !vigie && id != FALLBACK_SETTING && id != WATCHERS_MODEL;
    let valid_effort = if bare_mimic {
        let print_models = bare_picker(call).await?;
        (effort.is_none() || !print_models.contains_key(value))
            && print_models
                .get(model)
                .map(Vec::as_slice)
                .is_some_and(allows)
    } else {
        effort.is_none() || levels.get(model).map(Vec::as_slice).is_some_and(allows)
    };
    let same_choice =
        picked.is_none_or(|picked| picked.model == model && picked.thinking.as_deref() == effort);

    // Scout's calendar-order route calls tools, including when it follows the default model.
    let needs_tools =
        id == WATCHERS_MODEL || (vigie && matches!(id, "scout.model" | "models.default"));
    let usable = catalog.efforts.contains_key(model)
        && ((id != WATCHERS_MODEL && !vigie) || messages_model(model))
        && (!needs_tools || !catalog.no_tools.iter().any(|key| key == model))
        && (!vigie
            || mimic
            || (vigie_native_model(model, effort) && omp_model_selectors(&call.deps.env).await));
    if usable && valid_effort && same_choice {
        return Ok(());
    }
    Err(Error::refused(format!(
        "{id} needs an available model and effort supported by its execution route"
    )))
}

/// A setting's body: a default prompt's override (`prompt.<id>`) may be as long as its text, any other setting's is
/// held to the standard cap.
fn setting_body<T: DeserializeOwned>(id: &str, body: &[u8]) -> Result<T, ApiError> {
    if !id.starts_with("prompt.") && body.len() > BODY_MAX {
        return Err(ApiError::http(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("the body is larger than {BODY_MAX} bytes"),
        ));
    }
    decode(body)
}

#[utoipa::path(
    put,
    path = "/settings/{id}",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), Project),
    request_body(content = schema::ValueBody),
    responses(
        (status = 200, description = "The row after `overlord config set`, or its own verb's write", body = SettingRow),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The setting is Vigie's, and Vigie has no such setting", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token) for a setting only the user decides (guard., merge., sessions., prompt., models., plugins., backup., upgrade., otel., vigie., vault., secret.), or refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "The setting is Vigie's and Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn setting_set(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(SettingId { id }): Path<SettingId>,
    Extension(embeddings): Extension<EmbeddingModels>,
    RawBody(body): RawBody,
) -> Result<Reply, ApiError> {
    user_decides_gate(&call, &id)?;
    let schema::ValueBody { value } = setting_body(&id, &body)?;
    set_setting_value(call, project, id, embeddings, value, None).await
}

#[utoipa::path(
    put,
    path = "/settings/{id}/model",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), Project),
    request_body(content = SessionModel),
    responses(
        (status = 200, description = "The model setting after applying an exact choice", body = SettingRow),
        (status = 400, description = "The choice or path does not fit", body = schema::Error),
        (status = 401, description = "Not signed in", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "The setting, model or effort is unavailable on the execution route", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its action bucket", body = schema::Error),
        (status = 503, description = "The setting is Vigie's and Vigie does not answer", body = schema::Error)
    )
)]
async fn setting_model(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(SettingId { id }): Path<SettingId>,
    Extension(embeddings): Extension<EmbeddingModels>,
    RawBody(body): RawBody,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's signed-in panel changes model settings via a picker")?;
    let choice: SessionModel = setting_body(&id, &body)?;
    let value = choice.label();
    set_setting_value(call, project, id, embeddings, value, Some(choice)).await
}

async fn set_setting_value(
    call: Call,
    project: String,
    id: String,
    embeddings: EmbeddingModels,
    value: String,
    model_choice: Option<SessionModel>,
) -> Result<Reply, ApiError> {
    main_gate(&call, &project, &id)?;
    if model_choice.is_none()
        && let Some(answer) = write_node_exec(&call, &project, &id, Some(&value)).await?
    {
        let detail = written_detail(false, control_kind(&answer.row.control), &value);
        return Ok(ok(answer)?.detail(detail));
    }
    let vigie = vigie_owns(&call, &project, &id).await?;
    if call.from_web_session() {
        check_panel_model(&call, &id, &value, model_choice.as_ref(), vigie).await?;
    }
    if vigie {
        let path = format!("/settings/{}", encode_uri_component(&id));
        let request = Request {
            body: Some(json!({ "value": value }).to_string()),
            ..Request::new("PUT", &path, Timeout::Mutation)
        };
        let forwarded = forward::send_as(&call, request, false).await?;
        if !forwarded.ok() {
            return forwarded.into_reply();
        }
        let mut row = forwarded.answer::<SettingRow>()?;
        in_workspace_row(&mut row, &project);
        let detail = written_detail(row.row.secret, control_kind(&row.row.control), &value);
        return Ok(ok(row)?.detail(detail));
    }
    if id == MEMORY_API_MODEL
        && call.from_web_session()
        && (model_choice
            .as_ref()
            .is_some_and(|picked| picked.thinking.is_some())
            || !embeddings
                .read(&call, true, |ids| ids.contains(&value))
                .await?)
    {
        return Err(Error::refused(
            "memory.api-model must be an exact advertised embedding model ID, without an effort suffix",
        )
        .into());
    }
    let now = call.now();
    let (key, wid, wvalue) = (project.clone(), id.clone(), value.clone());
    let (row, answer) = write_setting(
        &call,
        project.clone(),
        id.clone(),
        false,
        move |db, env, w| {
            let choice = model_choice.as_ref().filter(|_| {
                MODEL_CHOICE_SETTINGS.contains(&wid.as_str())
                    && !(wid == FALLBACK_SETTING && wvalue == FALLBACK_OFF)
            });
            plan_set_with_model_choice(db, env, &key, &wid, (&wvalue, choice), now, w)
        },
    )
    .await?;
    Ok(ok(answer)?.detail(written_detail(
        row.secret,
        control_kind(&row.control),
        &value,
    )))
}

#[utoipa::path(
    post,
    path = "/settings/{id}/remove",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The row's own `remove` verb ran (a listed scout: turned off first when it is on); the row is gone", body = schema::SettingRemoved),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token) for a setting only the user decides, or refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn setting_remove(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(SettingId { id }): Path<SettingId>,
) -> Result<Reply, ApiError> {
    user_decides_gate(&call, &id)?;
    // A secret's remove has its own route (`DELETE /secrets/...`); only a listed scout is removed here.
    let Some(source) = id.strip_prefix("scout.source.") else {
        return Err(Error::refused(format!(
            "{id} is not removed here: only a listed scout (scout.source.*) is"
        ))
        .into());
    };
    main_gate(&call, &project, &id)?;
    assert_workspace(&call.deps.db(), &project)?;
    if !call.from_web_session() {
        return Err(Error::refused(format!(
            "{id} is removed by its own verb: overlord scout remove --project {project} --source {source}"
        ))
        .into());
    }
    let path = format!("/settings/{}/remove", encode_uri_component(&id));
    let request = Request::new("POST", &path, Timeout::Mutation);
    forward::send_as(&call, request, false)
        .await?
        .reply::<schema::SettingRemoved>()
}

#[utoipa::path(
    delete,
    path = "/settings/{id}",
    tag = "settings",
    params(("id" = String, Path, min_length = 1), Project),
    responses(
        (status = 200, description = "The row with its default back, as `overlord config unset` leaves it", body = SettingRow),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The setting is Vigie's, and Vigie has no such setting", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token) for a setting only the user decides (guard., merge., sessions., prompt., models., plugins., backup., upgrade., otel., vigie., vault., secret.), or refused, in the CLI's own words", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error),
        (status = 503, description = "The setting is Vigie's and Vigie is off or does not answer", body = schema::Error)
    )
)]
async fn setting_unset(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(SettingId { id }): Path<SettingId>,
) -> Result<Reply, ApiError> {
    user_decides_gate(&call, &id)?;
    main_gate(&call, &project, &id)?;
    if let Some(answer) = write_node_exec(&call, &project, &id, None).await? {
        return ok(answer);
    }
    if vigie_owns(&call, &project, &id).await? {
        let path = format!("/settings/{}", encode_uri_component(&id));
        let request = Request::new("DELETE", &path, Timeout::Mutation);
        let forwarded = forward::send_as(&call, request, false).await?;
        if !forwarded.ok() {
            return forwarded.into_reply();
        }
        let mut row = forwarded.answer::<SettingRow>()?;
        in_workspace_row(&mut row, &project);
        return ok(row);
    }
    let now = call.now();
    let (key, wid) = (project.clone(), id.clone());
    let (_, answer) = write_setting(
        &call,
        project.clone(),
        id.clone(),
        true,
        move |db, env, w| plan_unset(db, env, &key, &wid, now, w),
    )
    .await?;
    ok(answer)
}

#[utoipa::path(
    put,
    path = "/secrets/{scope}/{name}",
    tag = "settings",
    params(
        ("scope" = inline(Scope), Path),
        ("name" = String, Path, min_length = 1)
    ),
    request_body(content = schema::ValueBody),
    responses(
        (status = 200, description = "The value is sealed and stored, as `overlord secret set` stores it; it is never answered", body = schema::SecretState),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), or refused, in the CLI's own words", body = schema::Error),
        (status = 413, description = "The body is larger than 128 KiB", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn secret_set(
    call: Call,
    Path(SecretPath { scope, name }): Path<SecretPath>,
    Json(schema::ValueBody { value }): Json<schema::ValueBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's signed-in panel stores a secret: Settings → Security")?;
    let scope = scope_of(&scope)?;
    let now = call.now();
    let deps = Arc::clone(&call.deps);
    let stored = name.clone();
    tokio::task::spawn_blocking(move || {
        let db = deps.db();
        SecretStore::new(&db, &deps.env)
            .put(scope, &stored, &value, now, PutKind::Set, false)
            .map(|_| ())
    })
    .await
    .map_err(Error::internal)??;
    let answer = ok(schema::SecretState {
        scope,
        name: name.clone(),
        set: true,
    })?;
    Ok(answer.detail(format!("{}/{name}", scope.name())))
}

#[utoipa::path(
    delete,
    path = "/secrets/{scope}/{name}",
    tag = "settings",
    params(
        ("scope" = inline(Scope), Path),
        ("name" = String, Path, min_length = 1)
    ),
    responses(
        (status = 200, description = "The secret is deleted; its history stays", body = schema::SecretState),
        (status = 400, description = "The body, the path or the query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The secret is not stored", body = schema::Error),
        (status = 409, description = "Not the user's signed-in panel (the bearer, a client token), or refused, in the CLI's own words", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn secret_delete(
    call: Call,
    Path(SecretPath { scope, name }): Path<SecretPath>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's signed-in panel deletes a secret: Settings → Security")?;
    let scope = scope_of(&scope)?;
    valid_name(&name)?;
    let gone = {
        let db = call.deps.db();
        SecretStore::new(&db, &call.deps.env).remove(scope, &name, call.now())?
    };
    if !gone {
        return Err(Error::NotFound(format!("{}/{name} not set", scope.name())).into());
    }
    let answer = ok(schema::SecretState {
        scope,
        name: name.clone(),
        set: false,
    })?;
    Ok(answer.detail(format!("{}/{name}", scope.name())))
}
