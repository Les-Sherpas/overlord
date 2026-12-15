//! The web app's doors under `/api/auth`: passkey registration and login, sessions, CSRF
//! and Origin checks on every mutation, rate limits keyed on the address the server saw, an audit row per ceremony,
//! and a fail-closed 503 when the store cannot be read. These routes bypass the `/api` gate and keep their own
//! guards, so the action buckets are spent once and an Origin mismatch is refused before anything else.
//!
//! The request bodies are parsed by the handlers themselves, after their guards: a validator would run first and
//! answer a stranger's malformed body before the Origin check (the dispatch skips body validation under
//! `/api/auth/`).

use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use overlord_core::Error;
use overlord_core::json::stringify;
use serde_json::{Map, Value};
use webauthn_rs::prelude::{AuthenticationResult, Passkey};

use crate::api::auth::audit::{AuditEntry, audit};
use crate::api::auth::base64url;
use crate::api::auth::challenges::{ChallengeKind, consume_challenge, store_challenge};
use crate::api::auth::enrolled::{enrolled_before, mark_enrolled};
use crate::api::auth::passkey::{PasskeyError, RelyingParty, credential_key};
use crate::api::auth::passkeys::{
    add_passkey, credential_of, credential_taken, passkey_count, passkeys_of, remove_passkey,
    update_passkey, user_handle_of,
};
use crate::api::auth::sessions::{
    SESSION_SECONDS, Session, create_session, csrf_ok, revoke_all, same_token, session_count,
    sweep_sessions,
};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::api::extract::RawBody;
use crate::api::gate::read;
use crate::api::http::{ApiError, Call, Reply, Shared};
use crate::api::schema;
use crate::api::session_auth::{cookie, cookie_rules, ip_of, session_of};
use crate::api::web::WebDeps;

/// A passkey may be added or revoked only from a login this recent; a stolen cookie is not a spare key.
const FRESH_SECONDS: f64 = 5.0 * 60.0;

/// An auth answer's text, as the status and cookies carry it: compact JSON and a newline, `no-store`.
fn rendered(status: StatusCode, text: &str, cookies: &[String]) -> Reply {
    let mut response = Response::new(Body::from(format!("{text}\n")));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    for one in cookies {
        if let Ok(value) = HeaderValue::from_str(one) {
            headers.append(header::SET_COOKIE, value);
        }
    }
    Reply::raw(response)
}

/// An auth answer: `value` as compact JSON and a newline, `no-store`, and the cookies it sets.
fn answer<T: crate::api::http::Answer>(status: StatusCode, value: T, cookies: &[String]) -> Answer {
    Ok(rendered(
        status,
        &stringify(&serde_json::to_value(value)?),
        cookies,
    ))
}

fn error(status: StatusCode, message: &str, cookies: &[String]) -> Reply {
    let body = schema::Error {
        error: message.to_owned(),
    };
    // A struct of one string always serializes.
    let text = stringify(&serde_json::to_value(body).unwrap_or_default());
    rendered(status, &text, cookies)
}

type Answer = Result<Reply, ApiError>;

/// A guard's verdict: what passed it, or the refusal to send instead of the route.
enum Gate<T> {
    Pass(T),
    Stop(Reply),
}

/// The web app, or a 404: overlordd without it serves the JSON API alone.
fn web_of(call: &Call) -> Result<WebDeps, ApiError> {
    call.deps.web.clone().ok_or_else(|| {
        Error::NotFound("the web app is off: this overlordd serves the JSON API alone".into())
            .into()
    })
}

/// A 503 when the session or passkey store cannot be read.
fn fail_closed(call: &Call) -> Option<Reply> {
    let db = call.deps.db();
    if passkey_count(&db).is_ok() && session_count(&db).is_ok() {
        None
    } else {
        Some(error(
            StatusCode::SERVICE_UNAVAILABLE,
            "the session or passkey store is unreadable",
            &[],
        ))
    }
}

/// The request's Origin is one `OVERLORD_WEB_ORIGINS` lists: the list CORS and the `/api` gate read too.
fn listed_origin(call: &Call) -> bool {
    call.header("origin")
        .is_some_and(|origin| call.deps.origins().iter().any(|o| o == origin))
}

fn ip(call: &Call, web: &WebDeps) -> Option<String> {
    ip_of(call, &call.deps.guards, web)
}

/// A ceremony's refusal: its audit row, then the 403 naming why.
fn refused(
    call: &Call,
    web: &WebDeps,
    (ip, target, verb): (Option<String>, &str, &str),
    message: &str,
    cookies: &[String],
) -> Reply {
    let entry = AuditEntry {
        subject: Some(web.subject.clone()),
        verb: verb.to_owned(),
        target: Some(target.to_owned()),
        ip,
        outcome: "refused",
        detail: Some(message.to_owned()),
    };
    audit(&call.deps.db(), &entry, call.now());
    error(StatusCode::FORBIDDEN, message, cookies)
}

/// A mutation from a browser: a listed Origin, a bucket for the peer, the session's CSRF token, one for the session.
/// Every refusal after the session read carries its rotated cookie, or the browser is signed out after the grace.
fn mutating(call: &Call, web: &WebDeps) -> Gate<(Session, Vec<String>)> {
    if !listed_origin(call) {
        return Gate::Stop(error(StatusCode::FORBIDDEN, "origin mismatch", &[]));
    }
    let guards = &call.deps.guards;
    if let Some(ip) = ip(call, web)
        && !guards.action.take(&format!("ip:{ip}"), call.now())
    {
        return Gate::Stop(error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many actions from this address",
            &[],
        ));
    }
    let Some((session, cookies)) = session_of(call, web) else {
        return Gate::Stop(error(StatusCode::UNAUTHORIZED, "no session", &[]));
    };
    if !csrf_ok(&session, call.header("x-overlord-csrf")) {
        return Gate::Stop(error(
            StatusCode::FORBIDDEN,
            "missing or wrong x-overlord-csrf",
            &cookies,
        ));
    }
    if !guards
        .action
        .take(&format!("session:{}", session.id), call.now())
    {
        return Gate::Stop(error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many actions in this session",
            &cookies,
        ));
    }
    Gate::Pass((session, cookies))
}

/// Who may add a passkey: the enrollment password while none exists, else a *fresh* session through the same Origin
/// and CSRF gate every mutation uses.
fn may_register(call: &Call, web: &WebDeps) -> Result<Gate<(bool, Vec<String>)>, ApiError> {
    if !enrolled_before(&call.deps.db())? {
        if !listed_origin(call) {
            // An Origin mismatch is noise, not an act: no audit row for it, or a stranger could grow the table.
            return Ok(Gate::Stop(error(
                StatusCode::FORBIDDEN,
                "origin mismatch",
                &[],
            )));
        }
        let given = call.header("x-overlord-enroll");
        let fits = matches!((web.enroll.token(), given), (Some(want), Some(given)) if same_token(given, &want));
        if !fits {
            return Ok(Gate::Stop(error(
                StatusCode::FORBIDDEN,
                "the enrollment token is missing or wrong",
                &[],
            )));
        }
        return Ok(Gate::Pass((true, Vec::new())));
    }
    let (session, cookies) = match mutating(call, web) {
        Gate::Pass(found) => found,
        Gate::Stop(refusal) => return Ok(Gate::Stop(refusal)),
    };
    if call.now() - session.created_ts > FRESH_SECONDS {
        return Ok(Gate::Stop(error(
            StatusCode::FORBIDDEN,
            "log in again before adding a passkey",
            &cookies,
        )));
    }
    Ok(Gate::Pass((false, cookies)))
}

/// The body's string fields `keys`, each non-empty (zod's `z.string().min(1)`), or `None` when the body is not JSON,
/// not an object, or misses one.
fn fields<const N: usize>(body: &[u8], keys: [&str; N]) -> Option<[String; N]> {
    let body: Map<String, Value> = serde_json::from_slice(body).ok()?;
    let mut out: [String; N] = std::array::from_fn(|_| String::new());
    for (slot, key) in out.iter_mut().zip(keys) {
        match body.get(key) {
            Some(Value::String(text)) if !text.is_empty() => text.clone_into(slot),
            _ => return None,
        }
    }
    Some(out)
}

/// What a login's options answer when no passkey can sign in: the enrollment is open.
const NO_PASSKEY: &str = "no passkey is enrolled yet";

/// The passkeys `subject` may log in with or must not register twice.
fn passkeys(call: &Call, subject: &str) -> Result<Vec<Passkey>, Error> {
    Ok(passkeys_of(&call.deps.db(), subject)?
        .into_iter()
        .map(|one| one.passkey)
        .collect())
}

fn register_options(call: &Call) -> Answer {
    let web = web_of(call)?;
    if let Some(closed) = fail_closed(call) {
        return Ok(closed);
    }
    let (_, cookies) = match may_register(call, &web)? {
        Gate::Pass(allowed) => allowed,
        // No audit row on a refusal here: this route is unauthenticated, and a stranger could grow the table.
        Gate::Stop(refusal) => return Ok(refusal),
    };
    let user_handle = user_handle_of(&call.deps.db(), &web.subject)?;
    let started = RelyingParty::of(&web)?.start_registration(
        &web.subject,
        user_handle,
        &passkeys(call, &web.subject)?,
    )?;
    store_challenge(
        &call.deps.db(),
        ChallengeKind::Register,
        &started.challenge,
        &started.state,
        call.now(),
    )?;
    answer(StatusCode::OK, started.options, &cookies)
}

/// The transaction's refusal, or its failure.
enum TxFail {
    Refused(String),
    Core(Error),
}

impl From<rusqlite::Error> for TxFail {
    fn from(e: rusqlite::Error) -> TxFail {
        TxFail::Core(e.into())
    }
}

impl From<Error> for TxFail {
    fn from(e: Error) -> TxFail {
        TxFail::Core(e)
    }
}

/// The challenge's ceremony state, or the refusal of a challenge this server never minted, already spent, or expired.
fn take_state(
    call: &Call,
    kind: ChallengeKind,
    challenge: &str,
    cookies: &[String],
) -> Result<Result<String, Reply>, ApiError> {
    Ok(
        consume_challenge(&call.deps.db(), kind, challenge, call.now())?.ok_or_else(|| {
            error(
                StatusCode::FORBIDDEN,
                "the challenge is not one this server minted, or it expired",
                cookies,
            )
        }),
    )
}

fn register_passkey(call: &Call, body: &[u8]) -> Answer {
    let web = web_of(call)?;
    if let Some(closed) = fail_closed(call) {
        return Ok(closed);
    }
    let (enrol, cookies) = match may_register(call, &web)? {
        Gate::Pass(allowed) => allowed,
        Gate::Stop(refusal) => return Ok(refusal),
    };
    let Ok(body) = serde_json::from_slice::<schema::RegisterBody>(body) else {
        return Ok(error(
            StatusCode::BAD_REQUEST,
            "the body is not a registration response",
            &cookies,
        ));
    };
    let state = match take_state(call, ChallengeKind::Register, &body.challenge, &cookies)? {
        Ok(state) => state,
        Err(refusal) => return Ok(refusal),
    };
    let ip = ip(call, &web);
    let passkey = match RelyingParty::of(&web)?.finish_registration(&body.credential, &state) {
        Ok(passkey) => passkey,
        Err(PasskeyError::Refused(message)) => {
            return Ok(refused(
                call,
                &web,
                (ip, "register", "auth.register"),
                &message,
                &cookies,
            ));
        }
        Err(PasskeyError::Crash(e)) => return Err(e.into()),
    };
    let id = credential_key(&passkey);
    match store_passkey(call, &web.subject, enrol, &id, &passkey) {
        Ok(()) => {}
        Err(TxFail::Refused(message)) => {
            return Ok(refused(
                call,
                &web,
                (ip, &id, "auth.register"),
                &message,
                &cookies,
            ));
        }
        Err(TxFail::Core(e)) => return Err(e.into()),
    }
    if enrol {
        web.enroll.retire()?;
    }
    let entry = AuditEntry {
        subject: Some(web.subject.clone()),
        verb: "auth.register".into(),
        target: Some(id.clone()),
        ip,
        outcome: "ok",
        detail: None,
    };
    audit(&call.deps.db(), &entry, call.now());
    answer(StatusCode::OK, schema::Registered { id }, &cookies)
}

/// `passkey` stored as `subject`'s under `id`, and the enrollment marked done when `enrol`. One transaction: the count
/// the enrollment password was accepted for, and the INSERT it authorises. Two concurrent first enrollments cannot
/// both see zero.
fn store_passkey(
    call: &Call,
    subject: &str,
    enrol: bool,
    id: &str,
    passkey: &Passkey,
) -> Result<(), TxFail> {
    let db = call.deps.db();
    db.tx(|_| {
        if enrol && passkey_count(&db)? > 0 {
            return Err(TxFail::Refused("a passkey already exists".into()));
        }
        if credential_taken(&db, id)? {
            return Err(TxFail::Refused(
                "that credential id is already registered".into(),
            ));
        }
        if enrol {
            mark_enrolled(&db)?;
        }
        add_passkey(
            &db,
            subject,
            user_handle_of(&db, subject)?,
            passkey,
            call.now(),
        )?;
        Ok(())
    })
}

fn login_options(call: &Call) -> Answer {
    let web = web_of(call)?;
    if let Some(closed) = fail_closed(call) {
        return Ok(closed);
    }
    // Two buckets: one per address, and one for the service, because an address is the server's own count but a
    // botnet still has many. The address's own first: a client that spends its five attempts must not also drain
    // the bucket that stands in front of everyone else's.
    let guards = &call.deps.guards;
    let key = format!(
        "login:{}",
        ip(call, &web).unwrap_or_else(|| "local".to_owned())
    );
    if !guards.login.take(&key, call.now()) {
        return Ok(error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many logins from this address",
            &[],
        ));
    }
    if !guards.login_global.take("all", call.now()) {
        return Ok(error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many logins in flight",
            &[],
        ));
    }
    let passkeys = passkeys(call, &web.subject)?;
    if passkeys.is_empty() {
        return Ok(error(StatusCode::CONFLICT, NO_PASSKEY, &[]));
    }
    let started = RelyingParty::of(&web)?.start_authentication(&passkeys)?;
    store_challenge(
        &call.deps.db(),
        ChallengeKind::Login,
        &started.challenge,
        &started.state,
        call.now(),
    )?;
    answer(StatusCode::OK, started.options, &[])
}

/// A verified assertion's counter against the row's, then the row updated: in one transaction, so two logins at once
/// cannot both pass with the same count. A count that does not advance (both zero excepted: a synced passkey keeps
/// none) is a clone's. The state's own check reads the counter as it stood when the options were minted; this one
/// reads it as it stands.
fn record_login(
    call: &Call,
    id: &str,
    subject: &str,
    result: &AuthenticationResult,
) -> Result<(), TxFail> {
    let db = call.deps.db();
    db.tx(|_| {
        let Some(mut row) = credential_of(&db, id, subject)? else {
            return Err(TxFail::Refused("unknown credential".into()));
        };
        let count = result.counter();
        if (count > 0 || row.sign_count > 0) && count <= row.sign_count {
            return Err(TxFail::Refused(format!(
                "sign count went from {} to {count}: the credential may be cloned",
                row.sign_count
            )));
        }
        row.passkey.update_credential(result);
        update_passkey(&db, id, &row.passkey, count)?;
        Ok(())
    })
}

fn login(call: &Call, body: &[u8]) -> Answer {
    let web = web_of(call)?;
    if let Some(closed) = fail_closed(call) {
        return Ok(closed);
    }
    let ip = ip(call, &web);
    let key = format!("ip:{}", ip.as_deref().unwrap_or("local"));
    if !call.deps.guards.ip.take(&key, call.now()) {
        return Ok(error(
            StatusCode::TOO_MANY_REQUESTS,
            "too many attempts from this address",
            &[],
        ));
    }
    let Ok(body) = serde_json::from_slice::<schema::LoginBody>(body) else {
        return Ok(error(
            StatusCode::BAD_REQUEST,
            "the body is not an assertion response",
            &[],
        ));
    };
    // The challenge first: only a caller holding one this server minted (rate-limited at login/options) may add an
    // audit row, so a stranger cannot grow the table with made-up credential ids.
    let state = match take_state(call, ChallengeKind::Login, &body.challenge, &[])? {
        Ok(state) => state,
        Err(refusal) => return Ok(refusal),
    };
    // The credential is the raw id the signature is checked for, never the `id` text beside it.
    let id = base64url(&body.credential.raw_id);
    if credential_of(&call.deps.db(), &id, &web.subject)?.is_none() {
        let entry = AuditEntry {
            subject: None,
            verb: "auth.login".into(),
            target: Some(id),
            ip,
            outcome: "refused",
            detail: None,
        };
        audit(&call.deps.db(), &entry, call.now());
        return Ok(error(StatusCode::FORBIDDEN, "unknown credential", &[]));
    }
    let result = match RelyingParty::of(&web)?.finish_authentication(&body.credential, &state) {
        Ok(result) => result,
        Err(PasskeyError::Refused(message)) => {
            return Ok(refused(call, &web, (ip, &id, "auth.login"), &message, &[]));
        }
        Err(PasskeyError::Crash(e)) => return Err(e.into()),
    };
    match record_login(call, &id, &web.subject, &result) {
        Ok(()) => {}
        Err(TxFail::Refused(message)) => {
            return Ok(refused(call, &web, (ip, &id, "auth.login"), &message, &[]));
        }
        Err(TxFail::Core(e)) => return Err(e.into()),
    }
    open_session(call, &web, id, ip)
}

/// A web session opened for `web`'s subject once its credential `id` logged in from `ip`, audited, answered with its
/// cookies: the session id and its CSRF token.
fn open_session(call: &Call, web: &WebDeps, id: String, ip: Option<String>) -> Answer {
    let now = call.now();
    let (sid_value, session) = {
        let db = call.deps.db();
        sweep_sessions(&db, now)?;
        let made = create_session(&db, &web.subject, now)?;
        let entry = AuditEntry {
            subject: Some(web.subject.clone()),
            verb: "auth.login".into(),
            target: Some(id),
            ip,
            outcome: "ok",
            detail: None,
        };
        audit(&db, &entry, now);
        made
    };
    let (secure, sid) = cookie_rules(web);
    let cookies = [
        cookie(sid, &sid_value, SESSION_SECONDS, true, secure),
        cookie(
            "overlord_csrf",
            &session.csrf,
            SESSION_SECONDS,
            false,
            secure,
        ),
    ];
    answer(
        StatusCode::OK,
        schema::WebSession {
            csrf: session.csrf,
            subject: session.subject,
        },
        &cookies,
    )
}

fn logout(call: &Call) -> Answer {
    let web = web_of(call)?;
    let (session, mut cookies) = match mutating(call, &web) {
        Gate::Pass(found) => found,
        Gate::Stop(refusal) => return Ok(refusal),
    };
    let ip = ip(call, &web);
    {
        let db = call.deps.db();
        revoke_all(&db, &session.subject)?;
        let entry = AuditEntry {
            subject: Some(session.subject.clone()),
            verb: "auth.logout".into(),
            target: None,
            ip,
            outcome: "ok",
            detail: None,
        };
        audit(&db, &entry, call.now());
    }
    let (secure, sid) = cookie_rules(&web);
    cookies.push(cookie(sid, "", 0.0, true, secure));
    cookies.push(cookie("overlord_csrf", "", 0.0, false, secure));
    answer(StatusCode::OK, schema::Done { ok: true }, &cookies)
}

fn list_passkeys(call: &Call) -> Answer {
    let web = web_of(call)?;
    if let Some(closed) = fail_closed(call) {
        return Ok(closed);
    }
    let Some((_, cookies)) = session_of(call, &web) else {
        return Ok(error(StatusCode::UNAUTHORIZED, "no session", &[]));
    };
    let list = passkeys_of(&call.deps.db(), &web.subject)?
        .into_iter()
        .map(|one| schema::PasskeysItem {
            created_ts: one.created_ts,
            id: one.id,
        })
        .collect();
    answer(StatusCode::OK, schema::Passkeys(list), &cookies)
}

fn revoke(call: &Call, body: &[u8]) -> Answer {
    let web = web_of(call)?;
    if let Some(closed) = fail_closed(call) {
        return Ok(closed);
    }
    let (session, cookies) = match mutating(call, &web) {
        Gate::Pass(found) => found,
        Gate::Stop(refusal) => return Ok(refusal),
    };
    // Revoking is as dangerous as adding: a stolen cookie must not be able to lock the user out.
    if call.now() - session.created_ts > FRESH_SECONDS {
        return Ok(error(
            StatusCode::FORBIDDEN,
            "log in again before revoking a passkey",
            &cookies,
        ));
    }
    let Some([id]) = fields(body, ["id"]) else {
        return Ok(error(
            StatusCode::BAD_REQUEST,
            "the body names no credential",
            &cookies,
        ));
    };
    // The count and the delete in one transaction: two revokes at once must not each take one of the last two keys.
    let removed = {
        let db = call.deps.db();
        db.tx(|_| -> Result<Option<usize>, Error> {
            if passkey_count(&db)? <= 1 {
                Ok(None)
            } else {
                Ok(Some(remove_passkey(&db, &id, &session.subject)?))
            }
        })?
    };
    let Some(removed) = removed else {
        return Ok(error(
            StatusCode::CONFLICT,
            "the last passkey is the door: add another before revoking this one",
            &cookies,
        ));
    };
    let entry = AuditEntry {
        subject: Some(session.subject.clone()),
        verb: "auth.passkey.revoke".into(),
        target: Some(id),
        ip: ip(call, &web),
        outcome: if removed > 0 { "ok" } else { "refused" },
        detail: None,
    };
    audit(&call.deps.db(), &entry, call.now());
    if removed == 0 {
        return Ok(error(StatusCode::NOT_FOUND, "no such credential", &cookies));
    }
    answer(StatusCode::OK, schema::Done { ok: true }, &cookies)
}

fn me(call: &Call) -> Answer {
    let web = web_of(call)?;
    if let Some(closed) = fail_closed(call) {
        return Ok(closed);
    }
    let Some((session, cookies)) = session_of(call, &web) else {
        return Ok(error(StatusCode::UNAUTHORIZED, "no session", &[]));
    };
    answer(
        StatusCode::OK,
        schema::WebSession {
            csrf: session.csrf,
            subject: session.subject,
        },
        &cookies,
    )
}

/// Whether this Overlord waits for its first passkey: never enrolled, or its passkeys cleared by an upgrade. The
/// sign-in page offers the enrollment then.
fn enrollment(call: &Call) -> Answer {
    web_of(call)?;
    if let Some(closed) = fail_closed(call) {
        return Ok(closed);
    }
    let open = !enrolled_before(&call.deps.db())?;
    answer(StatusCode::OK, schema::Enrollment { open }, &[])
}

pub fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new()
        .routes(read().on(routes!(post_register_options)))
        .routes(read().on(routes!(post_register)))
        .routes(read().on(routes!(post_login_options)))
        .routes(read().on(routes!(post_login)))
        .routes(read().on(routes!(post_logout)))
        .routes(read().on(routes!(get_passkeys)))
        .routes(read().on(routes!(post_passkeys)))
        .routes(read().on(routes!(get_me)))
        .routes(read().on(routes!(get_enrollment)))
}

/// Start a passkey registration: the first passkey needs the enrollment token, any later one a fresh session
#[utoipa::path(
    post,
    path = "/auth/register/options",
    tag = "auth",
    responses(
        (status = 200, description = "The `PublicKeyCredentialCreationOptionsJSON` `PublicKeyCredential.parseCreationOptionsFromJSON` takes", body = schema::RegisterOptions),
        (status = 401, description = "Overlord is enrolled and the request carries no session", body = schema::Error),
        (status = 403, description = "Origin mismatch, a wrong enrollment token or CSRF, or a login older than five minutes", body = schema::Error),
        (status = 404, description = "The web app is off: this overlordd serves the JSON API alone", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "Too many actions from this address or session", body = schema::Error),
        (status = 503, description = "The session or passkey store is unreadable", body = schema::Error)
    ),
    security(())
)]
async fn post_register_options(call: Call) -> Answer {
    register_options(&call)
}

/// Finish a passkey registration
#[utoipa::path(
    post,
    path = "/auth/register",
    tag = "auth",
    request_body(content = schema::RegisterBody),
    responses(
        (status = 200, description = "The passkey is registered", body = schema::Registered),
        (status = 400, description = "The body is not a registration response", body = schema::Error),
        (status = 401, description = "Overlord is enrolled and the request carries no session", body = schema::Error),
        (status = 403, description = "A guard refused, the challenge is spent or expired, or the credential did not verify", body = schema::Error),
        (status = 404, description = "The web app is off: this overlordd serves the JSON API alone", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "Too many actions from this address or session", body = schema::Error),
        (status = 503, description = "The session or passkey store is unreadable", body = schema::Error)
    ),
    security(())
)]
async fn post_register(call: Call, RawBody(body): RawBody) -> Answer {
    register_passkey(&call, &body)
}

/// Start a passkey login
#[utoipa::path(
    post,
    path = "/auth/login/options",
    tag = "auth",
    responses(
        (status = 200, description = "The `PublicKeyCredentialRequestOptionsJSON` `PublicKeyCredential.parseRequestOptionsFromJSON` takes", body = schema::LoginOptions),
        (status = 404, description = "The web app is off: this overlordd serves the JSON API alone", body = schema::Error),
        (status = 409, description = "No passkey is enrolled yet: the enrollment is open", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "Too many logins from this address, or in flight", body = schema::Error),
        (status = 503, description = "The session or passkey store is unreadable", body = schema::Error)
    ),
    security(())
)]
async fn post_login_options(call: Call) -> Answer {
    login_options(&call)
}

/// Finish a passkey login
#[utoipa::path(
    post,
    path = "/auth/login",
    tag = "auth",
    request_body(content = schema::LoginBody),
    responses(
        (status = 200, description = "Logged in: the session cookie and the CSRF cookie are set", body = schema::WebSession),
        (status = 400, description = "The body is not an assertion response", body = schema::Error),
        (status = 403, description = "The challenge, the credential or its signature did not verify", body = schema::Error),
        (status = 404, description = "The web app is off: this overlordd serves the JSON API alone", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "Too many attempts from this address", body = schema::Error),
        (status = 503, description = "The session or passkey store is unreadable", body = schema::Error)
    ),
    security(())
)]
async fn post_login(call: Call, RawBody(body): RawBody) -> Answer {
    login(&call, &body)
}

/// Log out every session of the subject
#[utoipa::path(
    post,
    path = "/auth/logout",
    tag = "auth",
    responses(
        (status = 200, description = "Every session of the subject is revoked and the cookies are cleared", body = schema::Done),
        (status = 401, description = "No session", body = schema::Error),
        (status = 403, description = "Origin mismatch, or a missing or wrong x-overlord-csrf", body = schema::Error),
        (status = 404, description = "The web app is off: this overlordd serves the JSON API alone", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "Too many actions from this address or session", body = schema::Error)
    ),
    security(())
)]
async fn post_logout(call: Call) -> Answer {
    logout(&call)
}

/// List the passkeys a session may see
#[utoipa::path(
    get,
    path = "/auth/passkeys",
    tag = "auth",
    responses(
        (status = 200, description = "The subject's passkeys", body = schema::Passkeys),
        (status = 401, description = "No session", body = schema::Error),
        (status = 404, description = "The web app is off: this overlordd serves the JSON API alone", body = schema::Error),
        (status = 503, description = "The session or passkey store is unreadable", body = schema::Error)
    ),
    security(())
)]
async fn get_passkeys(call: Call) -> Answer {
    list_passkeys(&call)
}

/// Revoke a passkey, never the last one
#[utoipa::path(
    post,
    path = "/auth/passkeys",
    tag = "auth",
    request_body(content = schema::RevokeBody),
    responses(
        (status = 200, description = "The passkey is revoked", body = schema::Done),
        (status = 400, description = "The body names no credential", body = schema::Error),
        (status = 401, description = "No session", body = schema::Error),
        (status = 403, description = "Origin mismatch, a missing or wrong x-overlord-csrf, or a login older than five minutes", body = schema::Error),
        (status = 404, description = "No such credential", body = schema::Error),
        (status = 409, description = "The last passkey: add another before revoking this one", body = schema::Error),
        (status = 413, description = "The body is larger than this route's cap", body = schema::Error),
        (status = 429, description = "Too many actions from this address or session", body = schema::Error),
        (status = 503, description = "The session or passkey store is unreadable", body = schema::Error)
    ),
    security(())
)]
async fn post_passkeys(call: Call, RawBody(body): RawBody) -> Answer {
    revoke(&call, &body)
}

/// Who the session cookie names
#[utoipa::path(
    get,
    path = "/auth/me",
    tag = "auth",
    responses(
        (status = 200, description = "The session's subject and CSRF token", body = schema::WebSession),
        (status = 401, description = "No session", body = schema::Error),
        (status = 404, description = "The web app is off: this overlordd serves the JSON API alone", body = schema::Error),
        (status = 503, description = "The session or passkey store is unreadable", body = schema::Error)
    ),
    security(())
)]
async fn get_me(call: Call) -> Answer {
    me(&call)
}

/// Whether this Overlord waits for its first passkey
#[utoipa::path(
    get,
    path = "/auth/enrollment",
    tag = "auth",
    responses(
        (status = 200, description = "`open`: no passkey was ever enrolled here, or an upgrade cleared them; the first is made with the enrollment token", body = schema::Enrollment),
        (status = 404, description = "The web app is off: this overlordd serves the JSON API alone", body = schema::Error),
        (status = 503, description = "The session or passkey store is unreadable", body = schema::Error)
    ),
    security(())
)]
async fn get_enrollment(call: Call) -> Answer {
    enrollment(&call)
}
