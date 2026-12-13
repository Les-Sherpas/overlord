//! What a role's Access tab reads besides its rows (`GET /role-access`): the names a role may list (the servers of
//! `mcp.json`, the skills omp lists) with the ones turned off for every role, read without a server's login probe, so
//! the tab never waits on one; each role's overlord verbs, which the role fixes; and each running session of the
//! workspace with whether it runs the access its role has saved now. A session reads its access at its start
//! ([`crate::session_access`]): a running one keeps what it started with until then.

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
use crate::cli::tools::{for_role, tools};
use crate::mcp_servers::entries;
use crate::profile::Profile;
use crate::session_access::{access_profile, runs_saved_access, saved_overlay_text};
use crate::store::sessions::{ListOptions, ListScope, sessions};
use crate::store::workspaces::assert_workspace;
use crate::swarm::assembly::tool_role;

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(read().on(routes!(role_access_read)))
}

/// The overlord verbs each role's sessions see, as Overlord's MCP server lists them to a session of the role.
fn role_verbs(env: &overlord_core::Env) -> Result<Vec<schema::RoleVerbs>, Error> {
    let catalogue = tools(env)?;
    let vigie = crate::vigie::config::enabled(env)?;
    Ok(Profile::ALL
        .into_iter()
        .map(|role| schema::RoleVerbs {
            role,
            verbs: for_role(catalogue, tool_role(role), vigie)
                .map(|t| schema::RoleVerb {
                    name: t.name.clone(),
                    summary: t.description.lines().next().unwrap_or_default().to_owned(),
                })
                .collect(),
        })
        .collect())
}

/// The servers and skills a role's access may name and those turned off for every role, each role's overlord verbs, and each running session of the workspace with whether it started with the access its role has saved now (false: it gets it at its next start)
#[utoipa::path(
    get,
    path = "/role-access",
    tag = "settings",
    params(Project),
    responses(
        (status = 200, description = "The names, the verbs, and the running sessions", body = schema::RoleAccess),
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
    let (servers, skills, verbs, verbs_error, members, saved) =
        tokio::task::spawn_blocking(move || {
            let db = deps.db();
            assert_workspace(&db, &key)?;
            let servers: Vec<_> = entries(&agent_dir(&deps.env))?
                .into_iter()
                .filter(|e| !e.managed)
                .collect();
            let skills =
                crate::skill_sources::states(&deps.env, exec.as_ref()).unwrap_or_else(|e| {
                    tracing::warn!("role access lists no skill: {e}");
                    Vec::new()
                });
            let (verbs, verbs_error) = match role_verbs(&deps.env) {
                Ok(verbs) => (verbs, None),
                Err(e) => {
                    tracing::warn!("role access lists no verb: {e}");
                    (Vec::new(), Some(e.to_string()))
                }
            };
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
            Ok::<_, Error>((servers, skills, verbs, verbs_error, members, saved))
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
    let mut skill_names: Vec<String> = skills.iter().map(|s| s.name.clone()).collect();
    skill_names.dedup();
    ok(schema::RoleAccess {
        servers_off: servers
            .iter()
            .filter(|e| !e.enabled)
            .map(|e| e.name.clone())
            .collect(),
        servers: servers.into_iter().map(|e| e.name).collect(),
        skills_off: skills
            .into_iter()
            .filter(|s| !s.enabled)
            .map(|s| s.name)
            .collect(),
        skills: skill_names,
        verbs,
        verbs_error,
        sessions: running,
    })
}
