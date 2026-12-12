//! One ntfy push, and the verdict collector run by hand.

use overlord_core::Error;
use overlord_core::http::HttpClient;
use serde_json::json;

use super::{Ctx, Handler, Output, Registry};
use crate::notify::ntfy::notify;
use crate::notify::sync::notify_sync;

/// `overlord notify`: one ntfy push to the user; exit 1 unless sent.
async fn notify_verb(ctx: Ctx) -> Result<Output, Error> {
    let title = ctx.required("title")?;
    let message = ctx.required("message")?;
    let refused = |e: Error| Error::refused(e.message());
    let http = HttpClient::new(&ctx.env).map_err(refused)?;
    let result = notify(&http, &ctx.env, ctx.now, title, message)
        .await
        .map_err(refused)?;
    if result != "sent" {
        return Err(Error::refused(result));
    }
    Ok(Output::Json(json!({ "notify": result })))
}

/// `overlord notify-sync`: fold the verdicts from the ntfy topic into the notification log, as overlordd does every
/// five minutes.
async fn notify_sync_verb(ctx: Ctx) -> Result<Output, Error> {
    let http = HttpClient::new(&ctx.env)?;
    Ok(Output::Json(
        notify_sync(&ctx.env, ctx.exec.as_ref(), &http, ctx.now).await?,
    ))
}

/// Replace the stubs of `notify` and `notify-sync`.
pub(super) fn register(registry: &mut Registry) -> Result<(), Error> {
    registry.set("notify", Handler::async_fn(notify_verb))?;
    registry.set("notify-sync", Handler::async_fn(notify_sync_verb))?;
    Ok(())
}
