//! The values Settings offers for a text setting that declares `suggest` (contract 1.9): the field still takes any value
//! that fits the declaration, and offers these as the user types. Settings ranks them (`@overlord/core/plugins/settings`);
//! this module only lists them.
//!
//! `github-projects`: the open GitHub projects (V2) the user's `gh` accounts read, as `owner/number`. Each account is the
//! active one and every account the workspace's `github.accounts` names; each reads its own projects and those of its
//! organisations (100 of each, most recently updated first). The GitHub App is not asked: an installation token has no
//! viewer. Only owners the plugin's `github.read` covers are offered. An account that cannot read (no token, a missing
//! `read:project` or `read:org` scope, an organisation that refuses it) gives what it could and a note, never a failure:
//! the field works without suggestions.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use super::api::V1Failure;
use super::github::{self, covers_owner};
use super::manifest::{SettingDecl, SettingSuggest};
use super::permission::Permission;
use crate::api::http::Call;
use crate::merge::policy::github_accounts;

/// One value Settings offers for a setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SettingSuggestion {
    /// What picking it stores: it fits the setting's declaration.
    pub value: String,
    /// What the list shows first: a project's title.
    pub label: String,
    /// What the list shows under it: a project's `owner/number`.
    pub detail: String,
}

/// What Settings offers for one setting, and why some could not be read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct SettingSuggestionsView {
    /// In the order Settings shows them before the user types.
    #[schema(required = true)]
    pub suggestions: Vec<SettingSuggestion>,
    /// Each source that could not be read, in words; empty when every one was.
    #[schema(required = true)]
    pub notes: Vec<String>,
}

/// The query each account runs: its login, its open projects and its organisations' open projects.
pub const PROJECTS_QUERY: &str = "query {
  viewer {
    login
    projectsV2(first: 100, orderBy: {field: UPDATED_AT, direction: DESC}) { nodes { number title closed } }
    organizations(first: 100) {
      nodes {
        login
        projectsV2(first: 100, orderBy: {field: UPDATED_AT, direction: DESC}) { nodes { number title closed } }
      }
    }
  }
}";

#[derive(Debug, Deserialize)]
struct Data {
    viewer: Owner,
}

#[derive(Debug, Deserialize)]
struct Owner {
    login: String,
    #[serde(rename = "projectsV2", default)]
    projects: Option<Nodes<Option<Project>>>,
    #[serde(default)]
    organizations: Option<Nodes<Option<Owner>>>,
}

#[derive(Debug, Deserialize)]
struct Nodes<T> {
    #[serde(default = "Vec::new")]
    nodes: Vec<T>,
}

#[derive(Debug, Deserialize)]
struct Project {
    number: u64,
    title: String,
    #[serde(default)]
    closed: bool,
}

/// The open projects `data` (GraphQL's answer to [`PROJECTS_QUERY`], partial or not) lists, the viewer's first, then
/// each organisation's in GitHub's order, skipping owners `permissions` do not cover.
pub fn projects_of(
    data: Value,
    permissions: &[Permission],
) -> Result<Vec<SettingSuggestion>, String> {
    let Data { mut viewer } = serde_json::from_value(data)
        .map_err(|e| format!("GitHub's projects answer has an unexpected shape: {e}"))?;
    let orgs = viewer
        .organizations
        .take()
        .map_or_else(Vec::new, |o| o.nodes);
    let owners = std::iter::once(viewer)
        .chain(orgs.into_iter().flatten())
        .filter(|owner| covers_owner(permissions, &owner.login));
    Ok(owners
        .flat_map(|owner| {
            let login = owner.login;
            owner
                .projects
                .map_or_else(Vec::new, |p| p.nodes)
                .into_iter()
                .flatten()
                .filter(|project| !project.closed)
                .map(move |project| {
                    let value = format!("{login}/{}", project.number);
                    SettingSuggestion {
                        detail: value.clone(),
                        value,
                        label: project.title,
                    }
                })
        })
        .collect())
}

/// `lists` joined in order, each value once (an owner in any case): two accounts in one organisation list its projects
/// twice.
pub fn merged(lists: Vec<Vec<SettingSuggestion>>) -> Vec<SettingSuggestion> {
    let mut seen = HashSet::new();
    lists
        .into_iter()
        .flatten()
        .filter(|s| seen.insert(s.value.to_ascii_lowercase()))
        .collect()
}

/// The suggestions of `decl` in `workspace`, for a plugin holding `permissions`; `None` when `decl` declares none.
pub async fn suggestions(
    call: &Call,
    workspace: &str,
    decl: &SettingDecl,
    permissions: &[Permission],
) -> Result<Option<SettingSuggestionsView>, crate::api::http::ApiError> {
    let SettingDecl::Text {
        suggest: Some(source),
        ..
    } = decl
    else {
        return Ok(None);
    };
    match source {
        SettingSuggest::GithubProjects => Ok(Some(
            github_projects(call, workspace, decl, permissions).await?,
        )),
    }
}

async fn github_projects(
    call: &Call,
    workspace: &str,
    decl: &SettingDecl,
    permissions: &[Permission],
) -> Result<SettingSuggestionsView, crate::api::http::ApiError> {
    let mut accounts: Vec<Option<String>> = vec![None];
    let mut named = HashSet::new();
    for (_, account) in github_accounts(&call.deps.db(), workspace)? {
        if named.insert(account.to_ascii_lowercase()) {
            accounts.push(Some(account));
        }
    }
    let (mut lists, mut notes) = (Vec::new(), Vec::new());
    for account in &accounts {
        let whom = account.as_deref().map_or_else(
            || "the active gh account".to_owned(),
            |a| format!("gh account {a}"),
        );
        match account_projects(call, account.as_deref(), permissions).await {
            Ok((list, note)) => {
                lists.push(list);
                notes.extend(note.map(|why| format!("{whom}: {why}")));
            }
            Err(why) => notes.push(format!("{whom}: {why}")),
        }
    }
    let suggestions = merged(lists)
        .into_iter()
        .filter(|s| super::settings::stored_text(decl, &Value::String(s.value.clone())).is_ok())
        .collect();
    Ok(SettingSuggestionsView { suggestions, notes })
}

/// One account's projects, and the words of what it could not read.
async fn account_projects(
    call: &Call,
    account: Option<&str>,
    permissions: &[Permission],
) -> Result<(Vec<SettingSuggestion>, Option<String>), String> {
    let words = |f: V1Failure| f.body.error;
    let token = github::account_token(call, account).await.map_err(words)?;
    let reply = github::post(call, &token, PROJECTS_QUERY, None)
        .await
        .map_err(words)?;
    let (data, failed) =
        github::read_partial_reply(reply.status, &reply.headers, &reply.body).map_err(words)?;
    Ok((projects_of(data, permissions)?, failed.map(words)))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use serde_json::json;

    use super::*;
    use crate::plugins::permission::{EveryOwner, GithubOwners};

    fn suggestion(value: &str, label: &str) -> SettingSuggestion {
        SettingSuggestion {
            value: value.to_owned(),
            label: label.to_owned(),
            detail: value.to_owned(),
        }
    }

    fn read(owners: GithubOwners) -> Vec<Permission> {
        vec![Permission::GithubRead { owners }]
    }

    #[test]
    fn the_viewers_open_projects_come_first_then_each_organisations_and_closed_ones_never() {
        let data = json!({ "viewer": {
            "login": "loup",
            "projectsV2": { "nodes": [{ "number": 2, "title": "Home", "closed": false }] },
            "organizations": { "nodes": [
                { "login": "Les-Sherpas", "projectsV2": { "nodes": [
                    { "number": 4, "title": "Product", "closed": false },
                    { "number": 1, "title": "Old", "closed": true },
                    null
                ] } },
                null,
                { "login": "acme", "projectsV2": null }
            ] }
        } });
        let any = read(GithubOwners::Every(EveryOwner::Any));
        assert_eq!(
            projects_of(data.clone(), &any).unwrap(),
            [
                suggestion("loup/2", "Home"),
                suggestion("Les-Sherpas/4", "Product")
            ]
        );
        let named = read(GithubOwners::Named(vec!["les-sherpas".to_owned()]));
        assert_eq!(
            projects_of(data, &named).unwrap(),
            [suggestion("Les-Sherpas/4", "Product")],
            "an owner github.read does not cover is never offered"
        );
    }

    #[test]
    fn an_organisation_that_refuses_the_token_still_leaves_the_others_and_a_shape_github_never_sends_is_said()
     {
        let body = json!({
            "data": { "viewer": { "login": "loup", "projectsV2": { "nodes": [] },
                "organizations": { "nodes": [
                    { "login": "saml-org", "projectsV2": null },
                    { "login": "open", "projectsV2": { "nodes": [{ "number": 7, "title": "Seven", "closed": false }] } }
                ] } } },
            "errors": [{ "type": "FORBIDDEN", "message": "Resource protected by organization SAML enforcement." }]
        });
        let (data, failed) =
            github::read_partial_reply(200, &[], body.to_string().as_bytes()).unwrap();
        assert!(
            failed.unwrap().body.error.contains("SAML"),
            "the refusal is kept as a note"
        );
        let any = read(GithubOwners::Every(EveryOwner::Any));
        assert_eq!(
            projects_of(data, &any).unwrap(),
            [suggestion("open/7", "Seven")]
        );
        let none = github::read_partial_reply(
            200,
            &[],
            json!({ "errors": [{ "message": "boom" }] })
                .to_string()
                .as_bytes(),
        );
        assert!(none.unwrap_err().body.error.contains("boom"));
        assert!(projects_of(json!({ "viewer": 3 }), &any).is_err());
    }

    #[test]
    fn two_accounts_in_one_organisation_offer_each_project_once_in_the_first_ones_order() {
        assert_eq!(
            merged(vec![
                vec![suggestion("a/1", "One"), suggestion("Org/2", "Two")],
                vec![suggestion("org/2", "Two"), suggestion("b/3", "Three")],
            ]),
            [
                suggestion("a/1", "One"),
                suggestion("Org/2", "Two"),
                suggestion("b/3", "Three")
            ]
        );
    }
}
