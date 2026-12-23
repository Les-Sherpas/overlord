//! Each group's routes, each route with its `#[utoipa::path]`: the router and the document are built together.

pub mod accounts;
pub mod actions;
pub mod approvals;
pub mod artifacts;
pub mod auth;
pub mod blockers;
pub mod browser;
pub mod chantiers;
pub mod commands;
pub mod conditions;
pub mod dashboard;
pub mod egress;
pub mod events;
pub mod files;
pub mod github;
pub mod host_alerts;
pub mod lenses;
pub mod mcp;
pub mod mcp_auth;
pub mod mcp_servers;
pub mod memory;
pub mod message_pins;
pub mod node_approvals;
pub mod panel;
pub mod plugin_v1;
pub mod plugins;
pub mod prompts;
pub mod reads;
pub mod restart;
pub mod role_access;
pub mod schedules;
pub mod settings;
pub mod setup;
pub mod skills;
pub mod sources;
pub mod spinoffs;
pub mod stream;
pub(super) mod task_atlas;
pub mod terminals;
pub mod titles;
pub mod upgrade;
pub mod vault;
pub mod verb;
pub mod vigie;

use utoipa_axum::router::OpenApiRouter;

use super::Shared;

/// Every route, paths under `/api`.
pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .merge(reads::router())
        .merge(task_atlas::router())
        .merge(accounts::router())
        .merge(actions::router())
        .merge(artifacts::router())
        .merge(blockers::router())
        .merge(commands::router())
        .merge(conditions::router())
        .merge(lenses::router())
        .merge(egress::router())
        .merge(events::router())
        .merge(stream::router())
        .merge(panel::router())
        .merge(dashboard::router())
        .merge(host_alerts::router())
        .merge(node_approvals::router())
        .merge(approvals::router())
        .merge(vault::router())
        .merge(github::router())
        .merge(settings::router())
        .merge(setup::router())
        .merge(sources::router())
        .merge(upgrade::router())
        .merge(restart::router())
        .merge(terminals::router())
        .merge(browser::router())
        .merge(chantiers::router())
        .merge(files::router())
        .merge(titles::router())
        .merge(spinoffs::router())
        .merge(schedules::router())
        .merge(auth::router())
        .merge(verb::router())
        .merge(mcp::router())
        .merge(mcp_auth::router())
        .merge(mcp_servers::router())
        .merge(memory::router())
        .merge(message_pins::router())
        .merge(skills::router())
        .merge(plugins::router())
        .merge(plugin_v1::router())
        .merge(role_access::router())
        .merge(prompts::router())
        .merge(vigie::router())
}
