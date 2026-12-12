//! Overlord's plugin marketplace: the omp marketplace Settings → Marketplaces offers to add, the host-wide setting
//! `plugins.marketplace` (`overlordd.json`, else `$OVERLORD_PLUGIN_MARKETPLACE`; by default
//! [`DEFAULT_MARKETPLACE`]), the marketplaces omp knows with their plugins ([`marketplaces_view`]), and
//! [`migrate_legacy`], which moves an install that added the marketplace from its first home, the Overlord repository,
//! to the setting's source.
//!
//! Both homes publish a catalog named [`MARKETPLACE_NAME`], so plugin ids stay `<name>@overlord` across the move: omp's
//! `marketplace remove` keeps installed plugins, and Overlord's consent, settings and storage are keyed by the id.
//! Which marketplace omp knows is read from `omp plugin marketplace list --json` ([`manage::marketplaces`],
//! `plugin-marketplace.schema.json` v1); an omp that prints words there instead moves nothing. The move is resumable: a
//! start that removed the old marketplace but could not add the new one leaves `@overlord` plugins with no `overlord`
//! marketplace, and every later start adds it until it holds.

use overlord_core::clock::{Clock as _, SystemClock};
use overlord_core::exec::Exec;
use overlord_core::{Env, Error};
use serde::Serialize;
use utoipa::ToSchema;

use super::grants::Components;
use super::loader::{Loader, PluginSource};
use super::manage::{self, ManageError, OmpMarketplace};
use super::marketplace_token::{self, Token, TokenView};
use crate::config::daemon::daemon_setting;

/// The setting's id, as `overlord config set` takes it.
pub const MARKETPLACE_ID: &str = "plugins.marketplace";
/// The environment variable that stands for it.
pub const MARKETPLACE_ENV: &str = "OVERLORD_PLUGIN_MARKETPLACE";
/// Where Overlord's own plugins live.
pub const DEFAULT_MARKETPLACE: &str = "Les-Sherpas/overlord-plugins";
/// The name both catalogs carry: the marketplace part of `<name>@overlord`.
pub const MARKETPLACE_NAME: &str = "overlord";

/// The marketplace Settings → Marketplaces offers to add.
pub fn marketplace(env: &Env) -> Result<String, Error> {
    Ok(daemon_setting(env, MARKETPLACE_ENV)?
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_MARKETPLACE.to_owned()))
}

/// Refuses a `plugins.marketplace` value omp could not take as a marketplace source; empty stands for the default.
pub fn check_marketplace(value: &str) -> Result<(), Error> {
    if value.trim().is_empty() {
        return Ok(());
    }
    manage::checked_source(value)
        .map(|_| ())
        .map_err(|e| Error::refused(format!("{MARKETPLACE_ID}: {e}")))
}

/// Whether `source` names the Overlord repository, where the plugins' catalog first lived: `Les-Sherpas/overlord` as
/// `owner/repo`, an https or ssh git URL, with or without `.git`, in any case.
pub fn is_legacy_source(source: &str) -> bool {
    manage::github_repo(source).as_deref() == Some("les-sherpas/overlord")
}

/// How omp has a catalog plugin installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CatalogInstallView {
    pub version: String,
    /// omp's flag: off, omp keeps it installed and loads none of it.
    pub enabled: bool,
    /// The names of the MCP servers its `mcp.json` gives sessions, sorted: what consent names (`Components`).
    pub mcp_servers: Vec<String>,
}

/// One plugin a marketplace offers, and whether omp has it installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct CatalogPluginView {
    /// What `POST /plugins/install` takes: `name@marketplace`.
    pub id: String,
    pub name: String,
    /// The catalog's version; null when the catalog declares none.
    pub version: Option<String>,
    pub description: Option<String>,
    /// null when omp has not installed it.
    pub installed: Option<CatalogInstallView>,
}

/// One marketplace omp knows, with the plugins its cached catalog offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct MarketplaceView {
    /// omp's name for it: the marketplace part of `name@marketplace`.
    pub name: String,
    /// As omp registered it: an URL, `owner/repo` or an absolute local path.
    pub source: String,
    /// Whether it comes from `plugins.marketplace`, Overlord's own.
    pub overlord: bool,
    pub plugins: Vec<CatalogPluginView>,
    /// Whether git can send it a token: its source is an https URL or a GitHub owner/repo (not ssh, not a local path).
    pub takes_token: bool,
    /// The secret its token is read from; null when it names none.
    #[schema(required = true)]
    pub token: Option<TokenView>,
}

/// The marketplaces omp knows, in omp's order, and Overlord's own when omp has none from its source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct MarketplacesView {
    /// The marketplace Settings → Marketplaces offers to add (`plugins.marketplace`); null once omp has one from that
    /// source, whatever its name.
    pub offered: Option<String>,
    pub marketplaces: Vec<MarketplaceView>,
}

/// omp's marketplaces (`plugin marketplace list --json`), each with its catalog's plugins (`plugin discover --json`) and
/// how omp installed each (`plugin list --json`). [`marketplace`] is offered unless a known marketplace has the same
/// source ([`manage::same_source`]).
pub fn marketplaces_view(env: &Env, exec: &dyn Exec) -> Result<MarketplacesView, ManageError> {
    let known = manage::marketplaces(env, exec)?;
    let mut catalog = manage::discover(env, exec)?;
    let installed = Loader::installed(env, exec)?;
    let ours = marketplace(env).map_err(|e| ManageError::Refused(e.message().to_owned()))?;
    let mut offered = Some(ours);
    let marketplaces = known
        .into_iter()
        .map(|m| {
            let (offers, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut catalog)
                .into_iter()
                .partition(|p| p.marketplace == m.name);
            catalog = rest;
            let plugins = offers
                .into_iter()
                .map(|p| {
                    let id = format!("{}@{}", p.name, m.name);
                    let installed =
                        installed
                            .iter()
                            .find(|i| i.id == id)
                            .map(|i| CatalogInstallView {
                                version: i.version.clone(),
                                enabled: i.enabled,
                                mcp_servers: Components::read(&i.root)
                                    .mcp_servers
                                    .into_iter()
                                    .map(|s| s.name)
                                    .collect(),
                            });
                    CatalogPluginView {
                        id,
                        name: p.name,
                        version: p.version,
                        description: p.description,
                        installed,
                    }
                })
                .collect();
            let overlord = offered
                .take_if(|ours| manage::same_source(&m.source, ours))
                .is_some();
            MarketplaceView {
                takes_token: marketplace_token::takes_token(&m.source),
                token: None,
                name: m.name,
                source: m.source,
                overlord,
                plugins,
            }
        })
        .collect();
    Ok(MarketplacesView {
        offered,
        marketplaces,
    })
}

/// What [`migrate_legacy`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Migration {
    /// Nothing to move: omp has a marketplace named `overlord` from elsewhere than the Overlord repository, or none and
    /// no `@overlord` plugin, or the setting itself names the Overlord repository.
    Nothing,
    /// `added`, the setting's source, is now omp's `overlord` marketplace; `removed` names the marketplaces from the
    /// Overlord repository taken away first (empty when an earlier start had removed them and failed to add).
    Moved { removed: Vec<String>, added: String },
}

/// Points omp's `overlord` marketplace at [`marketplace`] when it comes from the Overlord repository: removes the old
/// one (its installed plugins stay, as omp keeps them), then adds the setting's source, from which they upgrade, git
/// given `token` (the `overlord` marketplace's, [`super::marketplace_token`]) only when it was set for that very source:
/// a token set for the old source never goes to another one. Both carry the name `overlord`, so the old one goes first.
/// When the add fails, its error is returned and the next start resumes: no `overlord` marketplace while an `@overlord`
/// plugin is installed means the add is still owed.
pub fn migrate_legacy(
    env: &Env,
    exec: &dyn Exec,
    token: Option<&Token>,
) -> Result<Migration, ManageError> {
    let known = manage::marketplaces(env, exec)?;
    let target = marketplace(env).map_err(|e| ManageError::Refused(e.message().to_owned()))?;
    if is_legacy_source(&target) {
        return Ok(Migration::Nothing);
    }
    let (legacy, others): (Vec<OmpMarketplace>, Vec<OmpMarketplace>) =
        known.into_iter().partition(|m| is_legacy_source(&m.source));
    if legacy.is_empty() {
        let named = others.iter().any(|m| m.name == MARKETPLACE_NAME);
        let orphaned = !named
            && Loader::installed(env, exec)?.iter().any(|p| {
                matches!(&p.source, PluginSource::Marketplace { marketplace } if marketplace == MARKETPLACE_NAME)
            });
        if !orphaned {
            return Ok(Migration::Nothing);
        }
    }
    for old in &legacy {
        manage::remove_marketplace(env, exec, &old.name)?;
    }
    manage::add_marketplace(env, exec, &target, token.filter(|t| t.bound_to(&target)))?;
    Ok(Migration::Moved {
        removed: legacy.into_iter().map(|m| m.name).collect(),
        added: target,
    })
}

/// [`migrate_legacy`] once at overlordd's start, its outcome logged; a failed add is owed and tried at the next start.
pub fn migrate_at_start(env: &Env, exec: &dyn Exec) {
    let token = overlord_core::state::StateDir::resolve(env)
        .and_then(|dir| overlord_db::Db::open(&overlord_db::path_in(dir.path()), env))
        .map_err(|e| ManageError::Refused(e.message().to_owned()))
        .and_then(|db| marketplace_token::resolve(&db, env, MARKETPLACE_NAME, SystemClock.now()));
    let migrated = token.and_then(|token| migrate_legacy(env, exec, token.as_ref()));
    match migrated {
        Ok(Migration::Nothing) => {}
        Ok(Migration::Moved { removed, added }) => tracing::info!(
            removed = ?removed,
            added = %added,
            "plugin marketplace moved from the Overlord repository; installed plugins upgrade from the new source"
        ),
        Err(e) => tracing::warn!(
            error = %e,
            "plugin marketplace not moved from the Overlord repository (it needs omp's typed `plugin marketplace list \
             --json` and the new source reachable); tried again at the next start"
        ),
    }
}
