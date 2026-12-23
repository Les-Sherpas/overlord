//! Écluse reads Overlord's local review decision with its own bearer; no session credentials apply.

use std::fs::File;
use std::io::Read as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse as _, Response};
use overlord_core::state::StateDir;
use rustix::fs::{Mode, OFlags};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::api::auth::sessions::same_token;
use crate::api::{ApiError, Shared, schema};
use crate::merge::review_eligibility::{TestedTarget, eligible};
use crate::store::tokens::has_client_token_prefix;

pub(crate) const FULL_PATH: &str = "/api/internal/ecluse/v1/review-eligibility";
const TOKEN_FILE_LIMIT: u16 = 4096;

pub(super) fn router() -> OpenApiRouter<Shared> {
    OpenApiRouter::new().routes(routes!(review_eligibility))
}

#[derive(Deserialize, IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
struct EligibilityQuery {
    repository: String,
    pull_request: i64,
    head: String,
    merge_base: String,
    /// The tested short GitHub base branch name, for example `main`.
    base_ref: String,
    base_tip: String,
}

#[derive(Serialize, ToSchema)]
struct Eligibility {
    eligible: bool,
}

fn unavailable() -> ApiError {
    ApiError::http(
        StatusCode::SERVICE_UNAVAILABLE,
        "review eligibility unavailable",
    )
}

fn unauthorized() -> ApiError {
    ApiError::http(
        StatusCode::UNAUTHORIZED,
        "missing or wrong Écluse bearer token",
    )
}

fn malformed() -> ApiError {
    ApiError::http(
        StatusCode::BAD_REQUEST,
        "malformed review eligibility target",
    )
}

fn read_token(path: &Path) -> Result<String, ApiError> {
    let fd = rustix::fs::open(
        path,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .map_err(|_| unavailable())?;
    let file = File::from(fd);
    let meta = file.metadata().map_err(|_| unavailable())?;
    if !meta.is_file()
        || meta.uid() != rustix::process::geteuid().as_raw()
        || meta.mode() & 0o077 != 0
    {
        return Err(unavailable());
    }
    let mut text = String::new();
    file.take(u64::from(TOKEN_FILE_LIMIT) + 1)
        .read_to_string(&mut text)
        .map_err(|_| unavailable())?;
    if text.len() > usize::from(TOKEN_FILE_LIMIT)
        || text.trim().is_empty()
        || !text.trim().bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(unavailable());
    }
    Ok(text)
}

#[utoipa::path(
    get,
    path = "/internal/ecluse/v1/review-eligibility",
    tag = "internal",
    params(EligibilityQuery),
    security(("ecluseReviewEligibility" = [])),
    responses(
        (status = 200, description = "Whether the exact tested target currently passes Overlord's local review and approval checks. The caller still pins and verifies the target when landing.", body = Eligibility),
        (status = 400, description = "Malformed review eligibility target", body = schema::Error),
        (status = 401, description = "Missing or wrong dedicated Écluse bearer", body = schema::Error),
        (status = 503, description = "Verifier credential or local state unavailable", body = schema::Error),
    )
)]
async fn review_eligibility(
    State(deps): State<Shared>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Response, ApiError> {
    let result = tokio::task::spawn_blocking(move || -> Result<Eligibility, ApiError> {
        let authorization = headers.get_all(header::AUTHORIZATION);
        let mut values = authorization.iter();
        let given = values
            .next()
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))
            .filter(|value| !value.is_empty())
            .ok_or_else(unauthorized)?;
        if values.next().is_some()
            || has_client_token_prefix(given)
            || same_token(given, &deps.token)
        {
            return Err(unauthorized());
        }
        let dir = StateDir::resolve(&deps.env).map_err(|_| unavailable())?;
        let expected = read_token(&dir.ecluse_review_eligibility_token_file())?;
        if !same_token(given, expected.trim()) {
            return Err(unauthorized());
        }
        let db = deps.db();
        let Query(query) =
            Query::<EligibilityQuery>::try_from_uri(&uri).map_err(|_| malformed())?;
        let target = TestedTarget::new(
            &query.repository,
            query.pull_request,
            &query.head,
            &query.merge_base,
            &query.base_ref,
            &query.base_tip,
        )
        .ok_or_else(malformed)?;
        Ok(Eligibility {
            eligible: eligible(&db, &target).map_err(|_| unavailable())?,
        })
    })
    .await
    .map_err(|_| unavailable())??;
    Ok(([(header::CACHE_CONTROL, "no-store")], axum::Json(result)).into_response())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;

    use axum::Router;
    use axum::http::Method;
    use overlord_core::Error;
    use rusqlite::params;
    use serde_json::json;

    use super::*;
    use crate::merge::policy::AUTO_MERGE;
    use crate::merge::slots::{
        NewSelfReview, ReviewTool, TEST_REVIEW_BASE, TEST_REVIEW_BASE_TIP, approve,
        record_self_review, slot_of_no, test_record_review, test_seed_review_receipt,
    };
    use crate::store::stored::store_value;
    use crate::store::tokens::{issue_session_token, retire_session_tokens};
    use crate::tests::api_support::{As, Fixture, KEY, T0, TOKEN, app, send, send_with, sign_in};

    const DEDICATED: &str = "synthetic-ecluse-review-eligibility";
    const HEAD: &str = "1111111111111111111111111111111111111111";
    const OTHER: &str = "2222222222222222222222222222222222222222";

    fn authorized() -> As {
        As::Header(format!("Bearer {DEDICATED}"))
    }

    fn path(repo: &str, pr: i64, head: &str, merge_base: &str, base_tip: &str) -> String {
        format!(
            "{FULL_PATH}?repository={repo}&pull_request={pr}&head={head}&merge_base={merge_base}&base_ref=main&base_tip={base_tip}"
        )
    }

    fn exact() -> String {
        path("o%2Fr", 2, HEAD, TEST_REVIEW_BASE, TEST_REVIEW_BASE_TIP)
    }

    fn provision(fixture: &Fixture, value: &str) -> Result<std::path::PathBuf, Error> {
        let path = StateDir::resolve(&fixture.env)?.ecluse_review_eligibility_token_file();
        fs::write(&path, value)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        Ok(path)
    }

    async fn assert_eligible(api: &Router, path: &str, want: bool) {
        let answer = send(api, Method::GET, path, &authorized(), None).await;
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.text);
        assert_eq!(answer.header("cache-control"), Some("no-store"));
        assert_eq!(answer.json(), json!({ "eligible": want }), "{path}");
    }

    #[tokio::test]
    async fn ecluse_review_eligibility_requires_only_its_restricted_bearer() -> Result<(), Error> {
        let fixture = Fixture::new();
        let db = fixture.open_db();
        let mut deps = fixture.deps();
        deps.web = Some(Fixture::web());
        let api = app(deps);
        let exact = exact();
        assert_eq!(
            send(&api, Method::GET, &exact, &authorized(), None)
                .await
                .status,
            StatusCode::SERVICE_UNAVAILABLE
        );
        let file = provision(&fixture, DEDICATED)?;
        let child = issue_session_token(&db, KEY, "Ann", T0)?;
        for other in [
            As::Nobody,
            As::Bearer,
            As::Header("Bearer wrong".into()),
            As::Header(format!("Bearer {child}")),
            As::Session(sign_in(&db, T0)),
        ] {
            assert_eq!(
                send(&api, Method::GET, &exact, &other, None).await.status,
                StatusCode::UNAUTHORIZED
            );
        }
        let repeated = send_with(
            &api,
            Method::GET,
            &exact,
            &authorized(),
            None,
            &[("authorization", "Bearer wrong")],
        )
        .await;
        assert_eq!(repeated.status, StatusCode::UNAUTHORIZED);
        assert_eq!(
            send(&api, Method::GET, "/api/restart", &authorized(), None)
                .await
                .status,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            send(&api, Method::HEAD, &exact, &authorized(), None)
                .await
                .status,
            StatusCode::METHOD_NOT_ALLOWED
        );
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
        assert_eq!(
            send(&api, Method::GET, &exact, &authorized(), None)
                .await
                .status,
            StatusCode::SERVICE_UNAVAILABLE
        );

        // A mistaken credential copy into the verifier's file cannot broaden its auth scope.
        provision(&fixture, TOKEN)?;
        assert_eq!(
            send(&api, Method::GET, &exact, &As::Bearer, None)
                .await
                .status,
            StatusCode::UNAUTHORIZED
        );
        let replacement = issue_session_token(&db, KEY, "Ann", T0 + 1.0)?;
        retire_session_tokens(&db, KEY, "Ann", &replacement, T0 + 1.0)?;
        for reserved in [
            child.as_str(),
            replacement.as_str(),
            "ovl_u_example",
            "ovl_c_example",
        ] {
            provision(&fixture, reserved)?;
            assert_eq!(
                send(
                    &api,
                    Method::GET,
                    &exact,
                    &As::Header(format!("Bearer {reserved}")),
                    None
                )
                .await
                .status,
                StatusCode::UNAUTHORIZED
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn ecluse_review_eligibility_requires_exact_current_ready_approved_receipt()
    -> Result<(), Error> {
        let fixture = Fixture::new();
        provision(&fixture, DEDICATED)?;
        let db = fixture.open_db();
        let api = app(fixture.deps());
        let exact = exact();
        assert_eligible(&api, &exact, false).await;

        for malformed in [
            FULL_PATH.to_owned(),
            format!("{exact}&head={HEAD}"),
            format!("{exact}&workspace=anything"),
            path("O%2Fr", 2, HEAD, TEST_REVIEW_BASE, TEST_REVIEW_BASE_TIP),
            path("o%2Fr", 0, HEAD, TEST_REVIEW_BASE, TEST_REVIEW_BASE_TIP),
            path("o%2Fr", 2, "short", TEST_REVIEW_BASE, TEST_REVIEW_BASE_TIP),
        ] {
            let answer = send(&api, Method::GET, &malformed, &authorized(), None).await;
            assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{malformed}");
        }

        let conn = db.conn();
        conn.execute(
            "INSERT INTO subjects (workspace, slug, session, created_ts) VALUES (?1, 'fix', 'Ann', ?2)",
            params![KEY, T0],
        )?;
        conn.execute(
            "INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha,
                                     state, ordered_ts, updated_ts)
             VALUES (?1, 1, 'o/r', 'main', 'fix', 'Ann', 2, ?2, 'preparing', ?3, ?3)",
            params![KEY, HEAD, T0],
        )?;
        #[expect(clippy::unwrap_used, reason = "the fixture just inserted slot 1")]
        let slot = slot_of_no(&db, KEY, 1)?.unwrap();
        let clean = NewSelfReview {
            sha: HEAD,
            tool: ReviewTool::OmpReview,
            findings: 0,
            summary: "reviewed the tested change",
            session: "Ann",
        };
        let ready = || {
            conn.execute(
                "UPDATE merge_slot SET state='ready', hold_reason=NULL WHERE workspace=?1 AND slot_no=1",
                [KEY],
            )
        };
        store_value(&db, KEY, AUTO_MERGE, "yes", T0)?;
        test_seed_review_receipt(&db, KEY, &slot, &clean, T0 + 1.0)?;
        ready()?;
        assert_eligible(&api, &exact, false).await; // Unrecorded clean receipt.
        record_self_review(&db, KEY, &slot, TEST_REVIEW_BASE, &clean, T0 + 2.0)?;
        assert_eligible(&api, &exact, true).await;

        for stale in [
            exact.replace("base_ref=main", "base_ref=release"),
            path("o%2Fs", 2, HEAD, TEST_REVIEW_BASE, TEST_REVIEW_BASE_TIP),
            path("o%2Fr", 3, HEAD, TEST_REVIEW_BASE, TEST_REVIEW_BASE_TIP),
            path("o%2Fr", 2, OTHER, TEST_REVIEW_BASE, TEST_REVIEW_BASE_TIP),
            path("o%2Fr", 2, HEAD, OTHER, TEST_REVIEW_BASE_TIP),
            path("o%2Fr", 2, HEAD, TEST_REVIEW_BASE, OTHER),
        ] {
            assert_eligible(&api, &stale, false).await;
        }

        conn.execute("UPDATE merge_slot SET state='preparing'", [])?;
        assert_eligible(&api, &exact, false).await;
        ready()?;
        conn.execute("UPDATE merge_slot SET hold_reason='owner hold'", [])?;
        assert_eligible(&api, &exact, false).await;
        ready()?;

        store_value(&db, KEY, AUTO_MERGE, "no", T0 + 3.0)?;
        assert_eligible(&api, &exact, false).await;
        store_value(&db, KEY, AUTO_MERGE, "ask", T0 + 4.0)?;
        assert_eligible(&api, &exact, false).await;
        approve(&db, KEY, 1, T0 + 5.0)?;
        assert_eligible(&api, &exact, true).await;

        let findings = NewSelfReview {
            findings: 1,
            ..clean
        };
        test_seed_review_receipt(&db, KEY, &slot, &findings, T0 + 6.0)?;
        ready()?;
        assert_eligible(&api, &exact, false).await; // A prior recorded clean cannot mask new findings.
        test_record_review(&db, KEY, &slot, &clean, T0 + 7.0)?;
        ready()?;
        assert_eligible(&api, &exact, true).await;

        conn.execute_batch(
            "INSERT INTO workspaces (key, created_ts, updated_ts) VALUES ('/other', 0, 0);
             INSERT INTO sessions (workspace, name, created_ts) VALUES ('/other', 'Bob', 0);
             INSERT INTO subjects (workspace, slug, session, created_ts) VALUES ('/other', 'other-fix', 'Bob', 0);
             INSERT INTO merge_slot (workspace, slot_no, repo, base, slug, session, pr, head_sha,
                                     state, ordered_ts, updated_ts)
             VALUES ('/other', 1, 'o/r', 'main', 'other-fix', 'Bob', 2, 'other head', 'preparing', 0, 0);",
        )?;
        assert_eligible(&api, &exact, false).await;
        conn.execute("DELETE FROM merge_slot WHERE workspace='/other'", [])?;
        assert_eligible(&api, &exact, true).await;

        conn.execute_batch(
            "UPDATE subjects SET session='Bob' WHERE slug='fix';
             UPDATE subjects SET session='Ann' WHERE slug='fix';",
        )?;
        assert_eligible(&api, &exact, false).await; // Same owner, different assignment epoch.
        Ok(())
    }
}
