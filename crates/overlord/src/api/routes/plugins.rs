//! The plugin routes: the plugins omp has installed that carry an Overlord block ([`crate::plugins::loader`]), a
//! capability for one of a plugin's screens to load its files under ([`crate::plugins::frame`]), consent, and Settings →
//! Plugins' actions. Adding a marketplace, installing, turning on or off, upgrading and removing are omp's own commands
//! ([`crate::plugins::manage`]); showing a plugin in a workspace and the kill switch are Overlord's
//! ([`crate::plugins::shown`]).

use std::sync::Arc;

use axum::http::StatusCode;
use overlord_core::exec::Exec;
use overlord_core::{Env, Error, RealExec};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::{self, ANY, Json, Path, Query};
use crate::api::gate::{audited, read};
use crate::api::http::{ApiError, Call, Principal, Reply, Shared, Target, ok};
use crate::api::schema::{self, MaybeProject, Project};
use crate::plugins::frame::{self, PluginGrant};
use crate::plugins::grants::{self, Components, GrantState};
use crate::plugins::loader::{LoadedPlugin, Loader, PluginSource, PluginState};
use crate::plugins::manage::{self, ManageError, OmpErrorCode, PluginActionOutcome};
use crate::plugins::manifest::{
    CardDecl, ContractVersion, IconName, Placement, ScreenDecl, SettingDecl, web_relative,
};
use crate::plugins::bridge::PluginGithubToken;
use crate::plugins::github as plugin_github;
use crate::plugins::github_token::{self, PluginGithubTokenView};
use crate::plugins::marketplace::{MarketplacesView, marketplaces_view};
use crate::plugins::marketplace_token::{self, Token, TokenSecret, TokenView};
use crate::plugins::permission::Permission;
use crate::plugins::settings;
use crate::plugins::shown;
use crate::plugins::suggest::{self, SettingSuggestionsView};
use crate::store::workspaces::assert_workspace;

/// What the plugin routes run omp (and `github.graphql` runs `gh auth token`) through, instead of the real thing.
#[derive(Debug, Default, Clone)]
pub struct PluginsSeams {
    pub exec: Option<Arc<dyn Exec>>,
}

impl PluginsSeams {
    pub fn exec(&self, env: &Env) -> Arc<dyn Exec> {
        self.exec
            .clone()
            .unwrap_or_else(|| Arc::new(RealExec::new(env.clone())))
    }
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(plugins_read)))
        .routes(read().on(routes!(plugin_frame)))
        .routes(audited("plugin.allow", Target::Param("id")).on(routes!(plugin_allow)))
        .routes(read().on(routes!(plugin_settings_read)))
        .routes(read().on(routes!(plugin_setting_suggestions)))
        .routes(
            audited("plugin.setting.set", Target::Param("id")).on(routes!(plugin_setting_write)),
        )
        .routes(read().on(routes!(plugin_github_token_read)))
        .routes(
            audited("plugin.github_token.set", Target::Param("id"))
                .on(routes!(plugin_github_token_set)),
        )
        .routes(
            audited("plugin.github_token.remove", Target::Param("id"))
                .on(routes!(plugin_github_token_remove)),
        )
        .routes(read().on(routes!(plugin_marketplaces_read)))
        .routes(
            audited("plugin.marketplace.add", Target::Body(source_of))
                .on(routes!(plugin_marketplace_add)),
        )
        .routes(
            audited("plugin.marketplace.token", Target::Param("name"))
                .on(routes!(plugin_marketplace_token)),
        )
        .routes(
            audited("plugin.marketplace.refresh", Target::Param("name"))
                .on(routes!(plugin_marketplace_refresh)),
        )
        .routes(audited("plugin.install", Target::Body(id_of)).on(routes!(plugin_install)))
        .routes(audited("plugin.enable", Target::Param("id")).on(routes!(plugin_enabled)))
        .routes(audited("plugin.upgrade", Target::Param("id")).on(routes!(plugin_upgrade)))
        .routes(audited("plugin.remove", Target::Param("id")).on(routes!(plugin_remove)))
        .routes(audited("plugin.show", Target::Param("id")).on(routes!(plugin_shown)))
}

/// The audit row's target: the body's text field `field`.
fn body_text(body: &[u8], field: &str) -> String {
    serde_json::from_slice::<serde_json::Value>(body)
        .ok()
        .and_then(|body| body.get(field)?.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn source_of(body: &[u8]) -> String {
    body_text(body, "source")
}

fn id_of(body: &[u8]) -> String {
    body_text(body, "id")
}

/// What is wrong with a plugin's Overlord block, and where in its `plugin.json`.
#[derive(Debug, Serialize, ToSchema)]
pub struct ManifestIssueView {
    /// A JSON pointer into the plugin's `plugin.json`, e.g. `/extensions/com.les-sherpas.overlord/screens/0/icon`.
    pub pointer: String,
    pub message: String,
}

/// Whether Overlord loads the plugin's screens.
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PluginStateView {
    /// Its block is valid and its contract served: its screens are in `screens`.
    Ok,
    /// Its block failed validation: nothing of it is loaded.
    Invalid { errors: Vec<ManifestIssueView> },
    /// It was written for a contract this Overlord does not serve: it needs a newer one.
    Unsupported { contract: ContractVersion },
}

/// A dock screen a plugin adds.
#[derive(Debug, Serialize, ToSchema)]
pub struct ScreenView {
    pub id: String,
    pub title: String,
    pub icon: IconName,
    pub placement: Placement,
    pub order: i32,
    pub fill: bool,
    /// Set when the screen also draws as a dashboard card (contract 1.5): the card's size.
    pub card: Option<CardDecl>,
}

/// One installed plugin that carries an Overlord block.
#[derive(Debug, Serialize, ToSchema)]
pub struct PluginView {
    /// omp's id: `name@marketplace`, or the package name of an npm plugin.
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    /// Where omp installed it from.
    pub source: PluginSource,
    /// omp's enabled flag, shared by every omp the user runs.
    pub enabled: bool,
    /// Whether its screens show in the workspace the list was read for; true when no workspace was named.
    pub shown: bool,
    pub state: PluginStateView,
    /// The screens to draw: empty unless `state` is `ok`. While `grant` is `needs_review` a screen shows the review prompt, not its frame.
    pub screens: Vec<ScreenView>,
    /// What the plugin asks to be allowed: empty unless `state` is `ok`.
    pub permissions: Vec<Permission>,
    /// The settings the plugin declares, which Settings draws: empty unless `state` is `ok`.
    pub settings: Vec<SettingDecl>,
    /// What its package gives omp's sessions, which run unsandboxed: consent names them.
    pub components: Components,
    /// Whether the user's consent covers `permissions` and `components` as they are now.
    pub grant: GrantState,
    /// The key an `allow` must name: the sha256 of the canonical permissions and components.
    pub grant_key: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PluginsView {
    /// This Overlord's version, which the host tells a screen in `init`.
    pub overlord_version: String,
    /// The kill switch `plugins.enabled` of the workspace the list was read for: false, no plugin screen loads there.
    /// True when no workspace was named.
    pub plugins_enabled: bool,
    pub plugins: Vec<PluginView>,
}

fn screen_view(screen: &ScreenDecl) -> ScreenView {
    ScreenView {
        id: screen.id.clone(),
        title: screen.title.clone(),
        icon: screen.icon,
        placement: screen.placement,
        order: screen.order,
        fill: screen.fill,
        card: screen.card,
    }
}

/// What consent covers for `plugin`: its permissions, its components, and the key of both.
fn consent_of(plugin: &LoadedPlugin) -> (Vec<Permission>, Components, String) {
    let permissions = match &plugin.state {
        PluginState::Ok(manifest) => manifest.permissions.clone(),
        _ => Vec::new(),
    };
    let components = Components::read(&plugin.root);
    let key = grants::grant_key(&permissions, &components);
    (permissions, components, key)
}

fn view(plugin: &LoadedPlugin, stored: Option<&grants::Grant>, shown: bool) -> PluginView {
    let (permissions, components, grant_key) = consent_of(plugin);
    let grant = grants::state_of(
        &grant_key,
        grants::nothing_to_review(&permissions, &components),
        stored,
    );
    let declared = match &plugin.state {
        PluginState::Ok(manifest) => manifest.settings.clone(),
        _ => Vec::new(),
    };
    let (state, screens) = match &plugin.state {
        PluginState::Ok(manifest) => (
            PluginStateView::Ok,
            manifest.screens.iter().map(screen_view).collect(),
        ),
        PluginState::Invalid(issues) => (
            PluginStateView::Invalid {
                errors: issues
                    .iter()
                    .map(|i| ManifestIssueView {
                        pointer: i.pointer.clone(),
                        message: i.message.clone(),
                    })
                    .collect(),
            },
            Vec::new(),
        ),
        PluginState::Unsupported(contract) => (
            PluginStateView::Unsupported {
                contract: *contract,
            },
            Vec::new(),
        ),
    };
    PluginView {
        id: plugin.id.clone(),
        name: plugin.name.clone(),
        version: plugin.version.clone(),
        description: plugin.description.clone(),
        source: plugin.source.clone(),
        enabled: plugin.enabled,
        shown,
        state,
        screens,
        permissions,
        settings: declared,
        components,
        grant,
        grant_key,
    }
}

/// omp's installed plugins with an Overlord block, read off the async runtime.
async fn installed(call: &Call) -> Result<Vec<LoadedPlugin>, ApiError> {
    let env = call.deps.env.clone();
    let exec = call.deps.seams.plugins.exec(&env);
    let plugins = tokio::task::spawn_blocking(move || Loader::list(&env, exec.as_ref()))
        .await
        .map_err(Error::internal)?
        .map_err(|e| ApiError::from(Error::refused(e.to_string())))?;
    call.deps.plugins.listed.put(call.now(), &plugins);
    Ok(plugins)
}

/// The installed plugins that carry an Overlord block, with their screens, from omp's own list; with `project`, whether each shows in that workspace and its kill switch
#[utoipa::path(
    get,
    path = "/plugins",
    tag = "plugins",
    params(MaybeProject),
    responses(
        (status = 200, description = "Each plugin by id, with whether its block is valid and its screens", body = PluginsView),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "omp cannot be run, or prints a plugin list of a shape this Overlord does not know, or no such workspace", body = schema::Error)
    )
)]
async fn plugins_read(
    call: Call,
    Query(MaybeProject { project }): Query<MaybeProject>,
) -> Result<Reply, ApiError> {
    let plugins = installed(&call).await?;
    let db = call.deps.db();
    let (plugins_enabled, hidden) = match &project {
        Some(key) => {
            assert_workspace(&db, key)?;
            (shown::plugins_on(&db, key)?, shown::hidden(&db, key)?)
        }
        None => (true, Vec::new()),
    };
    let mut views = Vec::with_capacity(plugins.len());
    for plugin in &plugins {
        let stored = grants::stored(&db, &plugin.id)?;
        views.push(view(plugin, stored.as_ref(), !hidden.contains(&plugin.id)));
    }
    ok(PluginsView {
        overlord_version: env!("CARGO_PKG_VERSION").to_owned(),
        plugins_enabled,
        plugins: views,
    })
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PluginFrameBody {
    /// The screen's id in the plugin's manifest.
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[schema(min_length = 1)]
    pub screen: String,
    /// The workspace the screen shows in: a frame is refused while its kill switch is off or the plugin is hidden there.
    #[serde(default, deserialize_with = "extract::opt_text::<_, 1, ANY>")]
    #[schema(min_length = 1, nullable = false)]
    pub project: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PluginFrame {
    /// The iframe's `src`, under a capability: `/plugins/v/<cap>/<file>?plugin_load_token=<token>`.
    pub src: String,
}

/// A frame of a plugin's screen: the iframe's `src` under a fresh capability, for the user's web session
#[utoipa::path(
    post,
    path = "/plugins/{id}/frame",
    tag = "plugins",
    params(("id" = String, Path, description = "The plugin's id")),
    request_body(content = PluginFrameBody),
    responses(
        (status = 200, description = "The screen's frame", body = PluginFrame),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such plugin or screen, or its files are gone", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, the plugin's block is not valid, plugins are off or the plugin is hidden in the workspace, or omp cannot be run", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn plugin_frame(
    call: Call,
    Path(id): Path<String>,
    Json(body): Json<PluginFrameBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session views a plugin")?;
    let Some(Principal::Session { session_id, .. }) = &call.principal else {
        return Err(Error::refused("only the user's web session views a plugin").into());
    };
    if let Some(key) = &body.project {
        let db = call.deps.db();
        assert_workspace(&db, key)?;
        if !shown::plugins_on(&db, key)? {
            return Err(Error::refused(format!(
                "plugin screens are turned off in workspace {key}: turn them on in Settings → Integrations → Plugins"
            ))
            .into());
        }
        if shown::hidden(&db, key)?.contains(&id) {
            return Err(Error::refused(format!(
                "plugin `{id}` is hidden in workspace {key}: show it in Settings → Integrations → Plugins"
            ))
            .into());
        }
    }
    let plugins = installed(&call).await?;
    let plugin = plugins
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| Error::NotFound(format!("no plugin `{id}` with an Overlord block")))?;
    let PluginState::Ok(manifest) = &plugin.state else {
        return Err(Error::refused(format!(
            "plugin `{id}` has no valid Overlord block: nothing of it loads"
        ))
        .into());
    };
    let screen = manifest
        .screens
        .iter()
        .find(|s| s.id == body.screen)
        .ok_or_else(|| Error::NotFound(format!("plugin `{id}` has no screen `{}`", body.screen)))?;
    let entry = web_relative(&screen.entry).ok_or_else(|| {
        Error::refused(format!(
            "screen entry `{}` is not inside web/",
            screen.entry
        ))
    })?;
    let (permissions, components, key) = consent_of(plugin);
    let stored = grants::stored(&call.deps.db(), &plugin.id)?;
    let nothing = grants::nothing_to_review(&permissions, &components);
    if grants::state_of(&key, nothing, stored.as_ref()) != GrantState::Granted {
        return Err(Error::refused(format!(
            "plugin `{id}` needs the user's review: allow its permissions and components first"
        ))
        .into());
    }
    let web_dir = plugin.root.join("web");
    if frame::contained_file(&web_dir, entry).is_none() {
        return Err(ApiError::http(
            StatusCode::NOT_FOUND,
            format!("plugin `{id}` has no file `{}`", screen.entry),
        ));
    }
    let grant = PluginGrant {
        plugin: plugin.id.clone(),
        version: plugin.version.clone(),
        web_dir,
        network_origins: permissions
            .iter()
            .flat_map(|p| match p {
                Permission::Network { origins } => origins.clone(),
                _ => Vec::new(),
            })
            .collect(),
        dev: plugin.dev,
    };
    let cap = call
        .deps
        .plugins
        .capabilities
        .mint(grant, session_id, call.deps.now())?;
    ok(PluginFrame {
        src: frame::frame_src(&cap, entry, &frame::load_token()?),
    })
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PluginAllowBody {
    /// The `grant_key` the user was shown: a key that is no longer the plugin's current one is refused.
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[schema(min_length = 1)]
    pub grant_key: String,
}

/// Allows a plugin's permissions and components as the user reviewed them
#[utoipa::path(
    post,
    path = "/plugins/{id}/allow",
    tag = "plugins",
    params(("id" = String, Path, description = "The plugin's id")),
    request_body(content = PluginAllowBody),
    responses(
        (status = 200, description = "The plugin as it reads now", body = PluginView),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such plugin", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, the plugin's block is not valid, or its permissions or components changed since the user reviewed them", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn plugin_allow(
    call: Call,
    Path(id): Path<String>,
    Json(body): Json<PluginAllowBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session allows a plugin")?;
    let plugins = installed(&call).await?;
    let plugin = plugins
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| Error::NotFound(format!("no plugin `{id}` with an Overlord block")))?;
    if !matches!(plugin.state, PluginState::Ok(_)) {
        return Err(Error::refused(format!(
            "plugin `{id}` has no valid Overlord block: there is nothing to allow"
        ))
        .into());
    }
    let (_, _, key) = consent_of(plugin);
    if key != body.grant_key {
        return Err(Error::refused(format!(
            "plugin `{id}` changed since the user reviewed it: review its permissions and components again"
        ))
        .into());
    }
    let db = call.deps.db();
    grants::allow(&db, &id, &key, call.now())?;
    let stored = grants::stored(&db, &id)?;
    ok(view(plugin, stored.as_ref(), true))
}

/// A plugin action's failure as the API answers it: an id omp does not list is 404, anything else omp or the input
/// refused is 409 in its own words.
fn action_error(e: &ManageError) -> ApiError {
    match e {
        ManageError::NotInstalled(_)
        | ManageError::Omp {
            code: OmpErrorCode::PluginNotInstalled,
            ..
        } => Error::NotFound(e.to_string()).into(),
        _ => Error::refused(e.to_string()).into(),
    }
}

/// Runs `action` through omp off the async runtime, then forgets the plugin list the plugin-v1 routes reuse.
async fn run_action<F>(call: &Call, action: F) -> Result<PluginActionOutcome, ApiError>
where
    F: FnOnce(&Env, &dyn Exec) -> Result<PluginActionOutcome, ManageError> + Send + 'static,
{
    call.user_only("only the user's web session manages plugins")?;
    let env = call.deps.env.clone();
    let exec = call.deps.seams.plugins.exec(&env);
    let done = tokio::task::spawn_blocking(move || action(&env, exec.as_ref()))
        .await
        .map_err(Error::internal)?;
    call.deps.plugins.listed.clear();
    done.map_err(|e| action_error(&e))
}

/// The token `marketplace` names, read for one omp command; none when it names no secret. Read before the command runs,
/// so the db is not held across it.
fn token_of(call: &Call, marketplace: &str) -> Result<Option<Token>, ApiError> {
    let db = call.deps.db();
    marketplace_token::resolve(&db, &call.deps.env, marketplace, call.now())
        .map_err(|e| action_error(&e))
}

/// The token of the marketplace a plugin id `<name>@<marketplace>` names; none for an npm or linked plugin's id.
fn plugin_token(call: &Call, id: &str) -> Result<Option<Token>, ApiError> {
    match id.rsplit_once('@') {
        Some((name, marketplace)) if !name.is_empty() && !marketplace.contains('/') => {
            token_of(call, marketplace)
        }
        _ => Ok(None),
    }
}

/// The marketplaces omp knows, each with the plugins its catalog offers and the version installed of each, and the marketplace Settings → Marketplaces offers to add when omp has none from its source
#[utoipa::path(
    get,
    path = "/plugins/marketplaces",
    tag = "plugins",
    responses(
        (status = 200, description = "omp's marketplaces in its order, with their plugins", body = MarketplacesView),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "omp cannot be run, or answers in a shape this Overlord does not read (an omp older than the typed plugin JSON): its reason", body = schema::Error)
    )
)]
async fn plugin_marketplaces_read(call: Call) -> Result<Reply, ApiError> {
    let env = call.deps.env.clone();
    let exec = call.deps.seams.plugins.exec(&env);
    let mut view = tokio::task::spawn_blocking(move || marketplaces_view(&env, exec.as_ref()))
        .await
        .map_err(Error::internal)?
        .map_err(|e| action_error(&e))?;
    let db = call.deps.db();
    for m in &mut view.marketplaces {
        m.token = marketplace_token::view(&db, &call.deps.env, &m.name)?;
    }
    ok(view)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MarketplaceAddBody {
    /// What omp adds: `owner/repo` on GitHub, a git URL or a local path.
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[schema(min_length = 1)]
    pub source: String,
    /// The secret (Settings → Security) whose value git sends as the token for the source, for a private repository;
    /// once omp added it, the marketplace keeps taking its token from that secret.
    #[serde(default)]
    #[schema(nullable = false)]
    pub token: Option<TokenSecret>,
}

/// Adds a marketplace to omp (`omp plugin marketplace add`), git given the token of `token` when named: its plugins then install as `<name>@<marketplace>`; a source omp already has is no error and changes nothing but its token
#[utoipa::path(
    post,
    path = "/plugins/marketplaces",
    tag = "plugins",
    request_body(content = MarketplaceAddBody),
    responses(
        (status = 200, description = "omp added the marketplace, or already had one from this source", body = PluginActionOutcome),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, the source or the token's secret is refused, or omp failed: its reason, the token masked", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn plugin_marketplace_add(
    call: Call,
    Json(body): Json<MarketplaceAddBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session manages plugins")?;
    let source = body.source;
    let token = match &body.token {
        Some(secret) => {
            let db = call.deps.db();
            Some(
                marketplace_token::open(&db, &call.deps.env, &source, secret, &source, call.now())
                    .map_err(|e| action_error(&e))?,
            )
        }
        None => None,
    };
    let outcome = run_action(&call, move |env, exec| {
        manage::add_marketplace(env, exec, &source, token.as_ref())
    })
    .await?;
    if let (
        Some(secret),
        PluginActionOutcome::MarketplaceAdded { name, source }
        | PluginActionOutcome::MarketplaceKnown { name, source },
    ) = (&body.token, &outcome)
    {
        marketplace_token::set(&call.deps.db(), name, secret, source, call.now())?;
    }
    ok(outcome)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MarketplaceTokenBody {
    /// The secret (Settings → Security) whose value git sends as the marketplace's token from now on; null: none.
    #[schema(required = true)]
    pub token: Option<TokenSecret>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MarketplaceTokenView {
    pub marketplace: String,
    /// The secret the token is read from; null when the marketplace has none.
    #[schema(required = true)]
    pub token: Option<TokenView>,
}

/// Names the secret a marketplace's token is read from, or clears it; the value never leaves the secrets store
#[utoipa::path(
    put,
    path = "/plugins/marketplaces/{name}/token",
    tag = "plugins",
    params(("name" = String, Path, description = "The marketplace's name, as omp lists it")),
    request_body(content = MarketplaceTokenBody),
    responses(
        (status = 200, description = "The marketplace's token as it stands now", body = MarketplaceTokenView),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, omp knows no such marketplace, its source takes no token (ssh, a local path), or the secret's name is refused", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn plugin_marketplace_token(
    call: Call,
    Path(name): Path<String>,
    Json(body): Json<MarketplaceTokenBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session manages plugins")?;
    match &body.token {
        Some(secret) => {
            crate::secrets::store::valid_name(&secret.name)?;
            let env = call.deps.env.clone();
            let exec = call.deps.seams.plugins.exec(&env);
            let marketplace = name.clone();
            let source = tokio::task::spawn_blocking(move || {
                marketplace_token::check_takes_token(&env, exec.as_ref(), &marketplace)
            })
            .await
            .map_err(Error::internal)?
            .map_err(|e| action_error(&e))?;
            marketplace_token::set(&call.deps.db(), &name, secret, &source, call.now())?;
        }
        None => {
            marketplace_token::clear(&call.deps.db(), &name)?;
        }
    }
    let token = marketplace_token::view(&call.deps.db(), &call.deps.env, &name)?;
    ok(MarketplaceTokenView {
        marketplace: name,
        token,
    })
}

/// Clones a marketplace again (`omp plugin marketplace update`), git given its token when it names one: its catalog's new plugins and versions then install
#[utoipa::path(
    post,
    path = "/plugins/marketplaces/{name}/refresh",
    tag = "plugins",
    params(("name" = String, Path, description = "The marketplace's name, as omp lists it")),
    responses(
        (status = 200, description = "omp cloned the marketplace again: what its catalog changed", body = PluginActionOutcome),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, the token's secret is not set, or omp failed: git's reason, the token masked", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn plugin_marketplace_refresh(
    call: Call,
    Path(name): Path<String>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session manages plugins")?;
    let token = token_of(&call, &name)?;
    ok(run_action(&call, move |env, exec| {
        manage::refresh_marketplace(env, exec, &name, token.as_ref())
    })
    .await?)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PluginInstallBody {
    /// The plugin as `<name>@<marketplace>`, from a marketplace omp knows.
    #[serde(deserialize_with = "extract::text::<_, 1, ANY>")]
    #[schema(min_length = 1)]
    pub id: String,
}

/// Installs a plugin from a marketplace omp knows (`omp plugin install <name>@<marketplace>`), for every omp the user runs
#[utoipa::path(
    post,
    path = "/plugins/install",
    tag = "plugins",
    request_body(content = PluginInstallBody),
    responses(
        (status = 200, description = "omp installed the plugin, as its list shows it", body = PluginActionOutcome),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, the id is not `<name>@<marketplace>` of a known marketplace, or omp failed: its reason", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn plugin_install(
    call: Call,
    Json(body): Json<PluginInstallBody>,
) -> Result<Reply, ApiError> {
    let id = body.id;
    call.user_only("only the user's web session manages plugins")?;
    let token = plugin_token(&call, &id)?;
    ok(run_action(&call, move |env, exec| {
        manage::install(env, exec, &id, token.as_ref())
    })
    .await?)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PluginEnabledBody {
    pub enabled: bool,
}

/// Turns a plugin on or off in omp (`omp plugin enable|disable`): its screens, skills and MCP servers together, for every omp the user runs
#[utoipa::path(
    post,
    path = "/plugins/{id}/enabled",
    tag = "plugins",
    params(("id" = String, Path, description = "The plugin's id")),
    request_body(content = PluginEnabledBody),
    responses(
        (status = 200, description = "omp turned the plugin on or off, as its list shows it", body = PluginActionOutcome),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "omp has no installed plugin of that id", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, or omp failed: its reason", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn plugin_enabled(
    call: Call,
    Path(id): Path<String>,
    Json(body): Json<PluginEnabledBody>,
) -> Result<Reply, ApiError> {
    let enabled = body.enabled;
    ok(run_action(&call, move |env, exec| {
        manage::set_enabled(env, exec, &id, enabled)
    })
    .await?)
}

/// Upgrades a plugin from its source (`omp plugin upgrade`); the answer names the version before and after
#[utoipa::path(
    post,
    path = "/plugins/{id}/upgrade",
    tag = "plugins",
    params(("id" = String, Path, description = "The plugin's id")),
    responses(
        (status = 200, description = "omp reinstalled the plugin from its source", body = PluginActionOutcome),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "omp has no installed plugin of that id", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, or omp failed: its reason", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn plugin_upgrade(call: Call, Path(id): Path<String>) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session manages plugins")?;
    let token = plugin_token(&call, &id)?;
    ok(run_action(&call, move |env, exec| {
        manage::upgrade(env, exec, &id, token.as_ref())
    })
    .await?)
}

/// Removes a plugin (`omp plugin uninstall`), then everything Overlord kept for it: its grant, its settings and its place in every workspace's hidden list
#[utoipa::path(
    delete,
    path = "/plugins/{id}",
    tag = "plugins",
    params(("id" = String, Path, description = "The plugin's id")),
    responses(
        (status = 200, description = "omp removed the plugin and Overlord forgot it", body = PluginActionOutcome),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "omp has no installed plugin of that id", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, or omp failed: its reason", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn plugin_remove(call: Call, Path(id): Path<String>) -> Result<Reply, ApiError> {
    let target = id.clone();
    let outcome = run_action(&call, move |env, exec| {
        manage::uninstall(env, exec, &target)
    })
    .await?;
    shown::forget_plugin(&call.deps.db(), &id, call.now())?;
    ok(outcome)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PluginShownBody {
    pub shown: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PluginShown {
    pub id: String,
    pub shown: bool,
}

/// Shows a plugin's screens in a workspace, or hides them there; omp and the other workspaces are untouched
#[utoipa::path(
    post,
    path = "/plugins/{id}/shown",
    tag = "plugins",
    params(("id" = String, Path, description = "The plugin's id"), Project),
    request_body(content = PluginShownBody),
    responses(
        (status = 200, description = "Where the plugin shows now", body = PluginShown),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, or no such workspace", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn plugin_shown(
    call: Call,
    Query(Project { project }): Query<Project>,
    Path(id): Path<String>,
    Json(body): Json<PluginShownBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session shows or hides a plugin")?;
    let db = call.deps.db();
    assert_workspace(&db, &project)?;
    shown::set_shown(&db, &project, &id, body.shown, call.now())?;
    ok(PluginShown {
        id,
        shown: body.shown,
    })
}

/// A plugin's settings as the user set them in one workspace.
#[derive(Debug, Serialize, ToSchema)]
pub struct PluginSettingsView {
    /// Each setting the plugin declares, by key: the user's value, else its default, else null.
    #[schema(required = true)]
    pub values: std::collections::BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PluginSettingBody {
    /// The new value, which must fit the setting's declaration; null gives the setting back its default.
    #[schema(required = true)]
    pub value: serde_json::Value,
}

#[derive(Debug, Deserialize)]
struct SettingPath {
    id: String,
    key: String,
}

fn declared_settings(plugin: &LoadedPlugin) -> Result<&[SettingDecl], Error> {
    match &plugin.state {
        PluginState::Ok(manifest) => Ok(&manifest.settings),
        _ => Err(Error::refused(format!(
            "plugin `{}` has no valid Overlord block: it declares no settings",
            plugin.id
        ))),
    }
}

/// A plugin's settings in a workspace
#[utoipa::path(
    get,
    path = "/plugins/{id}/settings",
    tag = "plugins",
    params(("id" = String, Path, description = "The plugin's id"), Project),
    responses(
        (status = 200, description = "Each declared setting's value", body = PluginSettingsView),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such plugin or workspace", body = schema::Error),
        (status = 409, description = "The plugin's block is not valid, or omp cannot be run", body = schema::Error)
    )
)]
async fn plugin_settings_read(
    call: Call,
    Path(id): Path<String>,
    Query(Project { project }): Query<Project>,
) -> Result<Reply, ApiError> {
    let plugins = installed(&call).await?;
    let plugin = plugins
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| Error::NotFound(format!("no plugin `{id}` with an Overlord block")))?;
    let db = call.deps.db();
    crate::store::workspaces::assert_workspace(&db, &project).map_err(|e| match e {
        Error::Refused { message, .. } => Error::NotFound(message),
        other => other,
    })?;
    let values = settings::read_all(&db, &project, &id, declared_settings(plugin)?)?;
    ok(PluginSettingsView { values })
}

/// The values Settings offers for one of a plugin's text settings as the user types (contract 1.9)
///
/// GitHub is read at each call: a source it cannot read is a note, never a failure.
#[utoipa::path(
    get,
    path = "/plugins/{id}/settings/{key}/suggestions",
    tag = "plugins",
    params(("id" = String, Path, description = "The plugin's id"), ("key" = String, Path, description = "The setting's key"), Project),
    responses(
        (status = 200, description = "The values to offer, and what could not be read", body = SettingSuggestionsView),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such plugin, workspace or setting, or the setting declares no suggestions", body = schema::Error),
        (status = 409, description = "The plugin's block is not valid, or omp cannot be run", body = schema::Error)
    )
)]
async fn plugin_setting_suggestions(
    call: Call,
    Path(SettingPath { id, key }): Path<SettingPath>,
    Query(Project { project }): Query<Project>,
) -> Result<Reply, ApiError> {
    let plugins = installed(&call).await?;
    let plugin = plugins
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| Error::NotFound(format!("no plugin `{id}` with an Overlord block")))?;
    let PluginState::Ok(manifest) = &plugin.state else {
        return Err(Error::refused(format!(
            "plugin `{id}` has no valid Overlord block: it declares no settings"
        ))
        .into());
    };
    crate::store::workspaces::assert_workspace(&call.deps.db(), &project).map_err(|e| match e {
        Error::Refused { message, .. } => Error::NotFound(message),
        other => other,
    })?;
    let decl = manifest
        .settings
        .iter()
        .find(|d| d.key() == key)
        .ok_or_else(|| Error::NotFound(format!("plugin `{id}` declares no setting `{key}`")))?;
    let view = suggest::suggestions(&call, &project, &id, decl, &manifest.permissions)
        .await?
        .ok_or_else(|| {
            Error::NotFound(format!(
                "setting `{key}` of plugin `{id}` declares no suggestions"
            ))
        })?;
    ok(view)
}

/// Sets one of a plugin's settings in a workspace, or gives it back its default
#[utoipa::path(
    put,
    path = "/plugins/{id}/settings/{key}",
    tag = "plugins",
    params(("id" = String, Path, description = "The plugin's id"), ("key" = String, Path, description = "The setting's key"), Project),
    request_body(content = PluginSettingBody),
    responses(
        (status = 200, description = "The plugin's settings as they read now", body = PluginSettingsView),
        (status = 400, description = "The body does not fit, or the value does not fit the setting's declaration", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such plugin, workspace or setting", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, the plugin's block is not valid, or omp cannot be run", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn plugin_setting_write(
    call: Call,
    Path(SettingPath { id, key }): Path<SettingPath>,
    Query(Project { project }): Query<Project>,
    Json(body): Json<PluginSettingBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session changes a plugin's settings")?;
    let plugins = installed(&call).await?;
    let plugin = plugins
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| Error::NotFound(format!("no plugin `{id}` with an Overlord block")))?;
    let decls = declared_settings(plugin)?;
    let db = call.deps.db();
    crate::store::workspaces::assert_workspace(&db, &project).map_err(|e| match e {
        Error::Refused { message, .. } => Error::NotFound(message),
        other => other,
    })?;
    let value = (!body.value.is_null()).then_some(&body.value);
    settings::write(&db, &project, &id, decls, &key, value, call.now()).map_err(
        |e| -> ApiError {
            match e {
                settings::SettingError::NoSuchKey(key) => {
                    Error::NotFound(format!("plugin `{id}` declares no setting `{key}`")).into()
                }
                settings::SettingError::Invalid(why) => ApiError::Invalid(why),
                settings::SettingError::Db(e) => e.into(),
            }
        },
    )?;
    ok(PluginSettingsView {
        values: settings::read_all(&db, &project, &id, decls)?,
    })
}

/// The installed plugin `id`, which must read GitHub (`github.read`) to take a token of its own.
async fn github_plugin(call: &Call, id: &str) -> Result<(), ApiError> {
    let plugins = installed(call).await?;
    let plugin = plugins
        .iter()
        .find(|p| p.id == id)
        .ok_or_else(|| Error::NotFound(format!("no plugin `{id}` with an Overlord block")))?;
    let PluginState::Ok(manifest) = &plugin.state else {
        return Err(Error::refused(format!("plugin `{id}` has no valid Overlord block")).into());
    };
    if !manifest
        .permissions
        .iter()
        .any(|p| matches!(p, Permission::GithubRead { .. }))
    {
        return Err(Error::refused(format!(
            "plugin `{id}` does not read GitHub (no `github.read`): it takes no GitHub token"
        ))
        .into());
    }
    Ok(())
}

/// `id`'s token as Settings shows it: whether it is set, and the login and scopes GitHub gives for it now.
async fn github_token_view(call: &Call, id: &str) -> Result<PluginGithubTokenView, ApiError> {
    let (token, hint) = {
        let db = call.deps.db();
        let Some(token) = github_token::open(&db, &call.deps.env, id, call.now())? else {
            return Ok(github_token::unset(id));
        };
        (token, github_token::hint(&db, &call.deps.env, id)?)
    };
    let secret = github_token::unset(id).secret;
    let login = match plugin_github::post(call, &token, "query { viewer { login } }", None).await {
        Ok(reply) => plugin_github::read_reply(
            reply.status,
            &reply.headers,
            &reply.body,
            &PluginGithubToken::Plugin,
        )
        .map(|data| (data, plugin_github::granted_scopes(&reply.headers)))
        .map_err(|f| f.body.error),
        Err(f) => Err(f.body.error),
    };
    Ok(github_token::view_of(secret, hint, login))
}

/// A plugin's own GitHub token, never its value: whether it is set, the login it reads as and its scopes, read from GitHub
#[utoipa::path(
    get,
    path = "/plugins/{id}/github-token",
    tag = "plugins",
    params(("id" = String, Path, description = "The plugin's id")),
    responses(
        (status = 200, description = "The token as GitHub sees it; `set` false when the plugin has none", body = PluginGithubTokenView),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 404, description = "No such plugin", body = schema::Error),
        (status = 409, description = "The plugin does not read GitHub, its block is not valid, its token's secret cannot be opened, or omp cannot be run", body = schema::Error)
    )
)]
async fn plugin_github_token_read(call: Call, Path(id): Path<String>) -> Result<Reply, ApiError> {
    github_plugin(&call, &id).await?;
    ok(github_token_view(&call, &id).await?)
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginGithubTokenBody {
    /// The token, as GitHub shows it once created; sealed in Overlord's secrets, never shown again.
    #[schema(min_length = 1, max_length = 4096)]
    pub token: String,
}

/// Gives a plugin its own GitHub token, which its GitHub reads send instead of the server's accounts; replaces any
#[utoipa::path(
    put,
    path = "/plugins/{id}/github-token",
    tag = "plugins",
    params(("id" = String, Path, description = "The plugin's id")),
    request_body(content = PluginGithubTokenBody),
    responses(
        (status = 200, description = "The token as GitHub sees it now", body = PluginGithubTokenView),
        (status = 400, description = "The body does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such plugin", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, the plugin does not read GitHub, or the token is no single word", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn plugin_github_token_set(
    call: Call,
    Path(id): Path<String>,
    Json(body): Json<PluginGithubTokenBody>,
) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session sets a plugin's GitHub token")?;
    github_plugin(&call, &id).await?;
    {
        let db = call.deps.db();
        github_token::set(&db, &call.deps.env, &id, &body.token, call.now())?;
    }
    ok(github_token_view(&call, &id).await?)
}

/// Removes a plugin's own GitHub token: its GitHub reads go back to the server's accounts
#[utoipa::path(
    delete,
    path = "/plugins/{id}/github-token",
    tag = "plugins",
    params(("id" = String, Path, description = "The plugin's id")),
    responses(
        (status = 200, description = "The plugin has no token of its own now", body = PluginGithubTokenView),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 403, description = "A session's mutation without a listed Origin or its x-overlord-csrf", body = schema::Error),
        (status = 404, description = "No such plugin", body = schema::Error),
        (status = 409, description = "The caller is not the user's web session, or the plugin does not read GitHub", body = schema::Error),
        (status = 429, description = "A session's mutation past its address's or its session's action bucket", body = schema::Error)
    )
)]
async fn plugin_github_token_remove(call: Call, Path(id): Path<String>) -> Result<Reply, ApiError> {
    call.user_only("only the user's web session removes a plugin's GitHub token")?;
    github_plugin(&call, &id).await?;
    github_token::clear(&call.deps.db(), &call.deps.env, &id, call.now())?;
    ok(github_token::unset(&id))
}
