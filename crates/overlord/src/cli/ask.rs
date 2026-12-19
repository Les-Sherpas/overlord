//! A session's asks to the user, read back (a session asks with `question`, [`super::question`]):
//! - `ask show --id <id>` and `ask list`: an ask read back by that id, the one its `[ask <id>]` message names, so the
//!   main session knows which question an answer or a dismissal settles without guessing. The workspace's main session,
//!   the session that asked and the user read them; any other session is refused.

use overlord_core::Error;
use overlord_core::json::repr;
use overlord_db::Db;
use super::{Ctx, Handler, Output, Registry};
use crate::caller::Caller;
use crate::store::asks::{AskLine, AskRecord, AskRow, asks_by_request, asks_of_session};
use crate::store::sessions::{find_session, main_name};

/// Whose asks a caller reads: every ask of the workspace (the user, overlordd, the main session), or its own alone.
enum Reader {
    Workspace,
    Own(String),
}

fn reader(db: &Db, key: &str, caller: &Caller) -> Result<Reader, Error> {
    match caller.claimed_session() {
        None => Ok(Reader::Workspace),
        Some(session) if session == main_name(db, key)? => Ok(Reader::Workspace),
        Some(session) => Ok(Reader::Own(session)),
    }
}

impl Reader {
    fn reads(&self, db: &Db, key: &str, session: &str) -> Result<bool, Error> {
        Ok(match self {
            Reader::Own(own) => own == session,
            Reader::Workspace => find_session(db, session, Some(key))?.is_some(),
        })
    }

    fn name(&self) -> &str {
        match self {
            Reader::Own(own) => own,
            Reader::Workspace => "the user",
        }
    }
}

const READERS: &str = "only the main session, the session that asked and the user read an ask";

fn ask_show(ctx: &Ctx) -> Result<Output, Error> {
    let (db, key, id) = (ctx.db()?, ctx.key()?, ctx.required("id")?);
    let reader = reader(db, key, &ctx.caller())?;
    let rows = asks_by_request(db, id)?;
    let Some(owner) = rows.first().map(|row| row.session.clone()) else {
        return Err(Error::NotFound(format!(
            "no ask {}: an ask's id is its question's id, as [ask <id>] names it",
            repr(id)
        )));
    };
    let mut readable = None;
    for row in rows {
        if reader.reads(db, key, &row.session)? {
            readable = Some(row);
            break;
        }
    }
    let row: AskRow = readable.ok_or_else(|| {
        Error::refused(format!(
            "{} is {owner}'s ask, not {}'s: {READERS}",
            repr(id),
            reader.name()
        ))
    })?;
    let record = AskRecord::from(row);
    Ok(Output::Json(
        serde_json::to_value(record).map_err(Error::internal)?,
    ))
}

fn ask_list(ctx: &Ctx) -> Result<Output, Error> {
    let (db, key) = (ctx.db()?, ctx.key()?);
    let reader = reader(db, key, &ctx.caller())?;
    let session = match (ctx.args.str("session"), &reader) {
        (Some(session), _) => session.to_owned(),
        (None, Reader::Own(own)) => own.clone(),
        (None, Reader::Workspace) => ctx
            .caller()
            .claimed_session()
            .map_or_else(|| main_name(db, key), Ok)?,
    };
    if !reader.reads(db, key, &session)? {
        return Err(Error::refused(format!(
            "{session}'s asks are not {}'s to read: {READERS}",
            reader.name()
        )));
    }
    let limit = ctx.args.int("limit").unwrap_or(20).max(0);
    let lines: Vec<AskLine> = asks_of_session(db, &session, limit)?
        .iter()
        .map(AskLine::from)
        .collect();
    Ok(Output::Json(
        serde_json::to_value(lines).map_err(Error::internal)?,
    ))
}

pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("ask show", Handler::sync(|ctx| ask_show(&ctx)))?;
    registry.set("ask list", Handler::sync(|ctx| ask_list(&ctx)))
}
