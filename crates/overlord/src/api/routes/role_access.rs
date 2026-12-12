//! What the Role access page reads besides its rows (`GET /role-access`): the names a role may list (the servers of
//! `mcp.json`, the skills omp lists), read without a server's login
//! probe, so the page never waits on one, and each running session of the workspace with whether it runs the access its role has saved now. A session
//! reads its access at its start ([`crate::session_access`]): a running one keeps what it started with until then.

use std::collections::BTreeMap;
use std::sync::Arc;

use overlord_core::Error;
use overlord_core::version::agent_dir;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::Query;
use crate::api::gate::read;
use crate::api::schema::{self, Project};
use crate::api::{ApiError, Call, Reply, Shared, ok};
use crate::mcp_servers::entries;
use crate::profile::Profile;
use crate::session_access::{access_profile, runs_saved_access, saved_overlay_text};
use crate::store::sessions::{ListOptions, ListScope, sessions};
use crate::store::workspaces::assert_workspace;

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(read().on(routes!(role_access_read)))
}

/// The servers and skills a role's access may name, and each running session of the workspace with whether it started with the access its role has saved now (false: it gets it at its next start)
#[utoipa::path(
    get,
    path = "/role-access",
    tag = "settings",
    params(Project),
    responses(
        (status = 200, description = "The names, and the running sessions", body = schema::RoleAccess),
        (status = 400, description = "The query does not fit", body = schema::Error),
        (status = 401, description = "Missing or wrong bearer token, and no session", body = schema::Error),
        (status = 409, description = "No such workspace, or mcp.json is not JSON", body = schema::Error)
    )
)]
async fn role_access_read(
    call: Call,
    Query(Project { project }): Query<Project>,
) -> Result<Reply, ApiError> {
    let deps = Arc::clone(&call.deps);
    let exec = deps.seams.skills.exec(&deps.env);
    let key = project.clone();
    let (servers, skills, members, saved) = tokio::task::spawn_blocking(move || {
        let db = deps.db();
        assert_workspace(&db, &key)?;
        let servers: Vec<String> = entries(&agent_dir(&deps.env))?
            .into_iter()
            .filter(|e| !e.managed)
            .map(|e| e.name)
            .collect();
        let skills = crate::skill_sources::known_skill_names(&deps.env, exec.as_ref())
            .unwrap_or_else(|e| {
                tracing::warn!("role access lists no skill: {e}");
                Vec::new()
            });
        let mut members = sessions(
            &db,
            &key,
            ListOptions {
                include_retired: false,
                scope: ListScope::Every,
                include_main: true,
            },
        )?;
        members.sort_by_key(|s| !s.main);
        let mut saved: BTreeMap<Profile, Option<String>> = BTreeMap::new();
        for profile in Profile::ALL {
            saved.insert(profile, saved_overlay_text(&db, &deps.env, &key, profile)?);
        }
        Ok::<_, Error>((servers, skills, members, saved))
    })
    .await
    .map_err(Error::internal)??;
    let mut running = Vec::new();
    for member in members {
        let reply = call.deps.rpc.status(&member.name).await?;
        let Some(status) = reply.status.filter(|s| s.running) else {
            continue;
        };
        let role = access_profile(member.main, member.profile);
        let current = runs_saved_access(&status.argv, saved.get(&role).and_then(Option::as_deref));
        running.push(schema::RoleAccessSession {
            name: member.name,
            role,
            current,
        });
    }
    ok(schema::RoleAccess {
        servers,
        skills,
        sessions: running,
    })
}
