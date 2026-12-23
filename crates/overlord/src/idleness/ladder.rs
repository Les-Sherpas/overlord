//! The broken-agent ladder. Each undeclared stop of a session whose `undeclared-stop` card is still open climbs one
//! rung ([`step`]): 1 compacts the session and relaunches it, telling it to declare or continue; 2 moves it to a
//! rescue model (`idleness.rescue-models`) through a temporary override, as the provider fallback does; 3 tells the
//! user with a host alert. Each rung runs once per card, and the card remembers the rung it reached. Owned by slice G1.

use overlord_core::Error;
use overlord_core::state::iso;

use crate::config::stored::{RESCUE_MODELS, RESCUE_MODELS_SETTING};
use crate::future::BoxFuture;
use crate::notice::{Notice, OVERLORD, tell};
use crate::store::blockers::{self, BlockerRow};
use crate::store::overrides::{ModelOverride, move_under_override, override_of};
use crate::store::sessions::{ListOptions, RecordedModel, Session, sessions};
use crate::store::stored::stored_text;
use crate::swarm::Swarm;
use crate::swarm::models::override_back;
use crate::swarm::set_model::{
    CatalogSource, LiveCatalog, SetModelOptions, lock_model, set_model, set_model_held,
};

/// The last rung: the user is told.
pub const LAST_RUNG: i64 = 3;

/// What a rung does beyond the db: production's is [`SwarmLadder`].
pub trait LadderOps: Send + Sync {
    /// Compact the agent of `pane`. A host that cannot refuses, and the rung relaunches without it.
    fn compact<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, ()>;
    /// Relaunch the agent on the model it runs, as the hung pass does.
    fn restart<'a>(&'a self, key: &'a str, name: &'a str) -> BoxFuture<'a, ()>;
    /// Tell `session` (holding `slug`) `body` under the notice header `subject`.
    fn tell<'a>(
        &'a self,
        session: &'a str,
        slug: &'a str,
        subject: &'a str,
        body: &'a str,
    ) -> BoxFuture<'a, ()>;
    /// The enabled `provider/id` catalog now.
    fn catalog(&self) -> BoxFuture<'_, Vec<String>>;
    /// Switch `name` to `model` for now, its row keeping its own model.
    fn move_to<'a>(&'a self, key: &'a str, name: &'a str, model: &'a str) -> BoxFuture<'a, ()>;
}

/// The production ops: the swarm's host, notifier and live catalog.
#[derive(Debug, Clone, Copy)]
pub struct SwarmLadder<'s>(pub &'s Swarm);

impl LadderOps for SwarmLadder<'_> {
    fn compact<'a>(&'a self, pane: &'a str) -> BoxFuture<'a, ()> {
        self.0.host.compact(pane, None)
    }

    fn restart<'a>(&'a self, key: &'a str, name: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let options = SetModelOptions {
                keep: true,
                ..SetModelOptions::default()
            };
            set_model(self.0, key, name, "", &options).await?;
            Ok(())
        })
    }

    fn tell<'a>(
        &'a self,
        session: &'a str,
        slug: &'a str,
        subject: &'a str,
        body: &'a str,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let notice = Notice {
                tag: slug,
                subject,
                from: OVERLORD,
                body,
            };
            tell(self.0.notify.as_ref(), session, &notice).await
        })
    }

    fn catalog(&self) -> BoxFuture<'_, Vec<String>> {
        Box::pin(async move {
            let live = LiveCatalog {
                env: self.0.env.clone(),
            };
            Ok(live.catalog().await?.into_keys().collect())
        })
    }

    fn move_to<'a>(&'a self, key: &'a str, name: &'a str, model: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let options = SetModelOptions {
                temporary: true,
                exact_effort: Some("inherit".to_owned()),
                ..SetModelOptions::default()
            };
            set_model_held(self.0, key, name, model, &options).await?;
            Ok(())
        })
    }
}

/// `text` matches `pattern`, a glob whose only wildcard is `*` (any run of characters, case-insensitive).
fn glob_matches(pattern: &str, text: &str) -> bool {
    let pattern = pattern.to_lowercase();
    let text = text.to_lowercase();
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let mut parts: Vec<&str> = parts.collect();
    let Some(last) = parts.pop() else {
        return rest.is_empty();
    };
    for part in parts {
        let Some(at) = rest.find(part) else {
            return false;
        };
        rest = &rest[at + part.len()..];
    }
    rest.ends_with(last)
}

/// Orders two ids by their digit runs as numbers, so `v10` is newer than `v9`.
fn version_order(a: &str, b: &str) -> std::cmp::Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let run = |it: &mut std::iter::Peekable<std::str::Chars<'_>>| {
                    let mut digits = String::new();
                    while let Some(d) = it.next_if(char::is_ascii_digit) {
                        digits.push(d);
                    }
                    digits.trim_start_matches('0').to_owned()
                };
                let (da, db) = (run(&mut a), run(&mut b));
                let order = da.len().cmp(&db.len()).then_with(|| da.cmp(&db));
                if order != std::cmp::Ordering::Equal {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                if x != y {
                    return x.cmp(&y);
                }
                a.next();
                b.next();
            }
        }
    }
}

/// `"deepseek*flash, glm*flash"` over a live catalog of `provider/id` keys: the newest id (digit runs compared as
/// numbers) matching the first pattern that matches anything besides the excluded model.
fn rescue_model<'a>(
    patterns: &str,
    catalog: &'a [String],
    exclude: Option<&str>,
) -> Option<&'a str> {
    patterns
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .find_map(|pattern| {
            catalog
                .iter()
                .filter(|key| Some(key.as_str()) != exclude && glob_matches(pattern, id_of(key)))
                .max_by(|a, b| version_order(id_of(a), id_of(b)))
                .map(String::as_str)
        })
}

/// The id part of a `provider/id` catalog key: the provider never decides which model is newest.
fn id_of(key: &str) -> &str {
    key.rsplit_once('/').map_or(key, |(_, id)| id)
}

/// What the card says once its rung ran.
fn rung_detail(card: &BlockerRow, said: &str, now: f64) -> String {
    let at = iso(Some(now)).unwrap_or_default();
    match card.detail.as_deref().filter(|d| !d.is_empty()) {
        Some(before) => format!("{before}; {said} ({at})"),
        None => format!("{said} ({at})"),
    }
}

/// The session's row: its pane and model.
fn row_of(s: &Swarm, key: &str, session: &str) -> Result<Option<Session>, Error> {
    Ok(sessions(&s.db(), key, ListOptions::default())?
        .into_iter()
        .find(|a| a.name == session))
}

/// Run the next rung of `card`: 1 compact and relaunch, 2 rescue model, 3 tell the user; recorded on the card with
/// `set_rung`. A no-op at rung 3. A rung's own failure is logged and the rung still counts, so a broken host never
/// holds the ladder on one step. Rungs 1 and 2 end by telling the session to declare or continue, the turn the next
/// rung waits for; when that notice fails no turn can come, so the ladder goes on to the next rung at once. Rung 2
/// with no rescue model, or a failed move, goes on to rung 3. The rung reached.
pub async fn step(
    s: &Swarm,
    ops: &dyn LadderOps,
    key: &str,
    card: &BlockerRow,
    session: &str,
    now: f64,
) -> Result<i64, Error> {
    if card.rung >= LAST_RUNG {
        return Ok(card.rung);
    }
    let mut rung = card.rung + 1;
    let mut said = Vec::new();
    if rung == 1 {
        let (did, told) = relaunch(s, ops, key, card, session).await?;
        said.push(did);
        if !told {
            rung = 2;
        }
    }
    if rung == 2 {
        match rescue(s, ops, key, card, session, now).await? {
            Ok(model) => {
                let told = tell_to_declare(ops, key, session, &card.slug).await;
                said.push(if told {
                    format!("moved to rescue model {model}, told to declare or continue")
                } else {
                    format!("moved to rescue model {model}, not told")
                });
                if !told {
                    rung = LAST_RUNG;
                }
            }
            Err(why) => {
                said.push(why);
                rung = LAST_RUNG;
            }
        }
    }
    if rung == LAST_RUNG {
        let what = format!(
            "{session} on {} stopped 3 times without a record: B{}",
            card.slug, card.id
        );
        let why = format!(
            "It never declared what it waits on after a compaction and relaunch, or a rescue model. Open B{} on the \
             Blockers panel, then answer it or clear the card.",
            card.id
        );
        crate::store::host_alerts::put(&s.db(), &alert_key(key, card.id), &what, &why, None, now)?;
        said.push("told the user".to_owned());
    }
    let said = said.join("; ");
    // `last_ts` (a probe's last run) marks when this rung ran, so the gate takes only a later turn for a new stop.
    let ran = s.now().max(now);
    let db = s.db();
    db.conn().execute(
        "UPDATE blockers SET detail=?3, last_ts=?4 WHERE workspace=?1 AND id=?2",
        rusqlite::params![key, card.id, rung_detail(card, &said, ran), ran],
    )?;
    blockers::set_rung(&db, key, card.id, rung)?;
    Ok(rung)
}

/// The host alert key of card `id`: one per card, in the characters a key allows.
pub fn alert_key(key: &str, id: i64) -> String {
    format!("{}{id}", alert_prefix(key))
}

/// What every rung-3 host alert key of workspace `key` starts with.
pub fn alert_prefix(key: &str) -> String {
    let digest = crate::digest::sha256_hex(key.as_bytes());
    format!("undeclared-stop.{}.", &digest[..12])
}

/// Tell `session` to declare what it waits on or continue: the turn the next rung waits for. Whether it was told.
async fn tell_to_declare(ops: &dyn LadderOps, key: &str, session: &str, slug: &str) -> bool {
    let body = "You stopped without a record. Declare what you wait on (`question`, `subject_depend`, \
                `subject_block`), close your ticket with `subject_close` if every done-criterion is met, or continue.";
    match ops
        .tell(session, slug, "You stopped without a record", body)
        .await
    {
        Ok(()) => true,
        Err(e) => {
            tracing::info!("idleness: {key} {session}: not told: {}", e.message());
            false
        }
    }
}

/// Rung 1: compact when the host can, relaunch, and tell the session what to do. What it did, in words, and whether
/// the session was told.
async fn relaunch(
    s: &Swarm,
    ops: &dyn LadderOps,
    key: &str,
    card: &BlockerRow,
    session: &str,
) -> Result<(String, bool), Error> {
    let pane = row_of(s, key, session)?
        .and_then(|a| a.pane)
        .filter(|p| !p.is_empty());
    let mut did = Vec::new();
    if let Some(pane) = &pane {
        match ops.compact(pane).await {
            Ok(()) => did.push("compacted"),
            Err(e) => tracing::info!(
                "idleness: {key} {session}: not compacted, relaunched only: {}",
                e.message()
            ),
        }
    }
    match ops.restart(key, session).await {
        Ok(()) => did.push("relaunched"),
        Err(e) => tracing::info!(
            "idleness: {key} {session}: relaunch failed: {}",
            e.message()
        ),
    }
    let told = tell_to_declare(ops, key, session, &card.slug).await;
    if told {
        did.push("told to declare or continue");
    }
    let did = if did.is_empty() {
        "rung 1 did nothing".to_owned()
    } else {
        did.join(", ")
    };
    Ok((did, told))
}

/// Rung 2: the rescue model. `Ok(Ok(model))` when the session now runs it; `Ok(Err(why))` when no model matches or the
/// move failed, which sends the ladder on to rung 3.
async fn rescue(
    s: &Swarm,
    ops: &dyn LadderOps,
    key: &str,
    card: &BlockerRow,
    session: &str,
    now: f64,
) -> Result<Result<String, String>, Error> {
    let patterns = stored_text(&s.db(), key, RESCUE_MODELS_SETTING, RESCUE_MODELS)?;
    let catalog = match ops.catalog().await {
        Ok(catalog) => catalog,
        Err(e) => {
            tracing::info!("idleness: {key} {session}: no catalog: {}", e.message());
            Vec::new()
        }
    };
    let Some(model) = rescue_model(&patterns, &catalog, None) else {
        return Ok(Err("no rescue model in the live catalog".to_owned()));
    };
    let _guard = lock_model(&s.env, key, session).await?;
    let Some(row) = row_of(s, key, session)? else {
        return Ok(Err("its session is gone".to_owned()));
    };
    let previous = override_of(&s.db(), key, session)?;
    if previous.as_ref().is_some_and(ModelOverride::unconfirmed) {
        return Ok(Err(
            "a previous model switch is still unconfirmed".to_owned()
        ));
    }
    let saved = previous.as_ref().map(ModelOverride::rollback).or_else(|| {
        row.model.as_deref().map(|model| {
            if row.model_exact || row.model_effort.is_some() {
                RecordedModel::Exact {
                    model,
                    effort: row.model_effort.as_deref(),
                }
            } else {
                RecordedModel::Legacy(model)
            }
        })
    });
    let live = async {
        match (previous.as_ref(), row.pane.as_deref()) {
            (None, Some(pane)) => s.host.live_model(pane).await,
            _ => Ok(None), // An override's live choice is not its original rollback pair.
        }
    };
    let back = match override_back(
        saved,
        || {
            crate::role_models::RoleLaunch::read(
                &s.db(),
                key,
                row.profile.unwrap_or(crate::profile::Profile::Worker),
            )
        },
        &s.env,
        live,
    )
    .await
    {
        Ok(Some(choice)) => choice,
        Ok(None) => return Ok(Err("no model to return to".to_owned())),
        Err(e @ Error::Refused { .. }) => {
            return Ok(Err(format!("no model to return to: {}", e.message())));
        }
        Err(e) => return Err(e),
    };
    let current = previous.as_ref().map_or(back.model.as_str(), |o| &o.model);
    let model = if model == current {
        let Some(other) = rescue_model(&patterns, &catalog, Some(current)) else {
            return Ok(Err(
                "the only matching rescue model is already running".to_owned()
            ));
        };
        other
    } else {
        model
    };
    let moved = move_under_override(
        &s.db,
        key,
        ModelOverride {
            session: session.to_owned(),
            slug: Some(card.slug.clone()),
            configured: previous
                .as_ref()
                .map_or(row.model, |o| o.configured.clone()),
            back: back.model,
            back_effort: back.thinking,
            back_exact: true,
            model: model.to_owned(),
            reason: "idleness rescue".to_owned(),
            since: now,
        },
        previous.as_ref(),
        async { ops.move_to(key, session, model).await },
    )
    .await?;
    if let Err(e) = moved {
        let what = if matches!(e, Error::Unanswered(_)) {
            "was not confirmed; rollback is still recorded"
        } else {
            "failed"
        };
        let why = e.message();
        tracing::info!("idleness: {key} {session}: move to {model} {what}: {why}");
        return Ok(Err(format!("move to {model} {what}: {why}")));
    }
    Ok(Ok(model.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::rescue_model;

    fn catalog(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|i| (*i).to_owned()).collect()
    }

    #[test]
    fn the_newest_id_wins_with_versions_compared_as_numbers() {
        let cat = catalog(&[
            "p/deepseek-v9-flash",
            "p/deepseek-v10-flash",
            "p/deepseek-v2-flash",
        ]);
        assert_eq!(
            rescue_model("deepseek*flash", &cat, None),
            Some("p/deepseek-v10-flash")
        );
    }

    #[test]
    fn the_provider_never_decides_which_id_is_newest() {
        let cat = catalog(&["zai/glm-4.5-flash", "openrouter/glm-4.7-flash"]);
        assert_eq!(
            rescue_model("glm*flash", &cat, None),
            Some("openrouter/glm-4.7-flash")
        );
    }
}
