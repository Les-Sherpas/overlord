//! `artifact publish` (tool `artifact_publish`), `artifact end` (`artifact_end`) and `artifact list` (`artifact_list`):
//! the one way a session shows the user a file as an artifact (an HTML page, a Markdown document, an SVG diagram, images),
//! ends its own HTML one, and lists the workspace's. Listing reads the store. Publishing and ending need the lavish
//! server and the stream pages watch, which only overlordd's API holds, so each is one call to its own `/api/artifacts`
//! under a token issued for the caller's session for that call alone and revoked after it.

use std::time::Duration;

use overlord_core::{Env, Error};
use serde_json::{Map, Value, json};

use super::{Ctx, Handler, Keyed, Output, Registry, is_success};
use crate::api::routes::artifacts::view;
use crate::caller::{Gate, require_session};
use crate::client::api_request;
use crate::lavish::store::{self, ArtifactKind};
use crate::store::tokens::{issue_session_token, revoke_token};

pub const PUBLISH_HELP: &str = "Show the user one or more files as an artifact in their Artifacts space: one .html page they can answer (read `overlord lavish design` first), one .md document, one .svg diagram, or one to twenty .png/.jpg/.jpeg/.gif/.webp images.\n\nFiles must be inside your worktree or working directory; all but the HTML page are copied, so they outlive it. Publishing the same HTML file again updates its artifact, and the user's feedback on it arrives as messages in your chat.\n\nA report, research or plan that ships in the repository is instead a Markdown file directly under `docs/reports/`, `docs/research/` or `docs/plans/` (first line an H1, images under `docs/<dir>/<name>/` linked relatively): overlord files it in Artifacts once its pull request merges.";
pub const END_HELP: &str =
    "End your own HTML artifact: it stays readable, and no longer takes feedback.";
pub const LIST_HELP: &str =
    "List the workspace's artifacts, newest first: id, kind, title, state and files.";
pub const FILES_HELP: &str = "The files to publish, absolute or relative to your working directory: one HTML, Markdown or SVG file, or up to 20 images.";
pub const TITLE_HELP: &str = "The title. Default: a Markdown file's first `# ` heading, an HTML or SVG `<title>`, else the first file's name.";
pub const ID_HELP: &str =
    "The artifact's id (`art-…`), as `artifact publish` or `artifact list` printed it.";
pub const SLUG_HELP: &str = "Only the artifacts of this ticket.";
pub const KIND_HELP: &str = "Only this kind: report, doc, lavish, diagram or images.";

/// What publishing prints after the id and the link of an HTML artifact. `{id}` is the artifact's.
pub const FEEDBACK_NOTE: &str = "The user's feedback arrives as messages in your chat, each part headed `[cite · artifact {id} · …]`. Do not run `lavish-axi poll` or `reply`: answer in your chat, and edit the file to change the artifact; the viewer reloads by itself.";

/// What publishing prints when an Overlord page of the workspace was open and now shows the artifact.
pub const SHOWN_NOTE: &str = "It is open in the user's Overlord window now. Do not open its link or paste it in your reply: name the artifact by its title.";

/// What publishing prints under the link when no Overlord page of the workspace is open.
pub const UNSHOWN_NOTE: &str = "No Overlord window of this workspace is open: give the user this link, and do not open it yourself.";

const GATE: Gate = Gate {
    does: "publishes artifacts",
    instead: "only a session publishes: an artifact has an authoring session",
};

/// A publish may start lavish up: a generous bound.
const TIMEOUT: Duration = Duration::from_secs(60);

/// A string field of a reply, empty when it is absent.
fn field<'a>(body: &'a Value, name: &str) -> &'a str {
    body.get(name).and_then(Value::as_str).unwrap_or_default()
}

/// One request to overlordd's API as `session`, under a token issued for it and revoked once the call is answered.
fn call(
    ctx: &Ctx,
    k: &Keyed,
    session: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, Error> {
    let token = issue_session_token(&k.db(), &k.key, session, ctx.now)?;
    let env: Env = ctx
        .env
        .clone()
        .with("OVERLORD_URL", crate::bind::overlord_url(&ctx.env))
        .with("OVERLORD_TOKEN", token.as_str());
    let answered = api_request(&env, method, path, body, TIMEOUT);
    revoke_token(&k.db(), &token, ctx.now)?;
    let (status, body) = answered?;
    if is_success(status) {
        return Ok(body);
    }
    let said = field(&body, "error");
    Err(Error::refused(if said.is_empty() {
        format!("overlordd answered {status}")
    } else {
        said.to_owned()
    }))
}

/// What publishing prints from overlordd's answer: the id, kind and title, then, when an Overlord page showed the
/// artifact, that it is on screen and its link is not to be opened, else the link to give the user; for an HTML artifact,
/// then the feedback note.
fn published_text(body: &Value) -> String {
    let (id, kind, title, url) = (
        field(body, "id"),
        field(body, "kind"),
        field(body, "title"),
        field(body, "url"),
    );
    let where_ = if body.get("shown").and_then(Value::as_bool) == Some(true) {
        SHOWN_NOTE.to_owned()
    } else {
        format!("link: {url}\n{UNSHOWN_NOTE}")
    };
    let feedback = if kind == "lavish" {
        format!("\n{}\n", FEEDBACK_NOTE.replace("{id}", id))
    } else {
        String::new()
    };
    format!("{kind} artifact {id}: {title}\n{where_}\n{feedback}")
}

fn artifact_publish(mut ctx: Ctx) -> Result<Output, Error> {
    let files = ctx
        .args
        .strs("files")
        .filter(|f| !f.is_empty())
        .ok_or_else(|| Error::refused("`files` names no file to publish"))?
        .iter()
        .map(|f| ctx.inputs.client_path(f))
        .collect::<Result<Vec<_>, _>>()?;
    let title = ctx.args.str("title").map(str::to_owned);
    let k = Keyed::of(&mut ctx)?;
    let session = require_session(&k.db, &k.key, &GATE, &k.caller)?;
    let mut body = Map::new();
    body.insert("files".to_owned(), json!(files));
    if let Some(title) = title {
        body.insert("title".to_owned(), Value::String(title));
    }
    let body = Value::Object(body);
    let answer = call(&ctx, &k, &session, "POST", "/api/artifacts", Some(&body))?;
    Ok(Output::Text(published_text(&answer)))
}

fn artifact_end(mut ctx: Ctx) -> Result<Output, Error> {
    let id = ctx.required("id")?.to_owned();
    let k = Keyed::of(&mut ctx)?;
    let session = require_session(&k.db, &k.key, &GATE, &k.caller)?;
    let ended = call(
        &ctx,
        &k,
        &session,
        "POST",
        &format!("/api/artifacts/{id}/end"),
        None,
    )?;
    Ok(Output::Text(format!(
        "ended {id}: {}",
        field(&ended, "title")
    )))
}

fn artifact_list(mut ctx: Ctx) -> Result<Output, Error> {
    let slug = ctx.args.str("slug").map(str::to_owned);
    let kind = ctx
        .args
        .str("kind")
        .map(|k| {
            ArtifactKind::parse(k).ok_or_else(|| {
                Error::refused(format!(
                    "`kind` is `{k}`: report, doc, lavish, diagram or images"
                ))
            })
        })
        .transpose()?;
    let k = Keyed::of(&mut ctx)?;
    require_session(&k.db, &k.key, &GATE, &k.caller)?;
    let rows = store::list(&k.db(), &k.key, None, slug.as_deref(), kind)?;
    Ok(Output::Json(serde_json::to_value(
        rows.into_iter().map(view).collect::<Vec<_>>(),
    )?))
}

pub fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("artifact publish", Handler::sync(artifact_publish))?;
    registry.set("artifact end", Handler::sync(artifact_end))?;
    registry.set("artifact list", Handler::sync(artifact_list))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::published_text;

    #[test]
    fn an_html_artifact_prints_where_feedback_arrives_and_a_document_does_not() {
        let html = published_text(&json!({
            "id": "art-k3j9x2qd", "kind": "lavish", "title": "Billing options",
            "url": "http://localhost:7380/artifacts?artifact=art-k3j9x2qd", "shown": true,
        }));
        assert!(
            html.starts_with("lavish artifact art-k3j9x2qd: Billing options\n"),
            "{html}"
        );
        assert!(
            !html.contains("http://") && html.contains("[cite · artifact art-k3j9x2qd"),
            "{html}"
        );
        let doc = published_text(&json!({
            "id": "art-aaaaaaaa", "kind": "doc", "title": "Plan",
            "url": "http://localhost:7380/artifacts?artifact=art-aaaaaaaa", "shown": false,
        }));
        assert!(
            doc.contains("link: http://localhost:7380/artifacts?artifact=art-aaaaaaaa"),
            "{doc}"
        );
        assert!(!doc.contains("[cite"), "{doc}");
    }
}
