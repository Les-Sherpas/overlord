//! Where a request's repository's analysis stands, for the Processes page: why its load
//! came from where it did.

use overlord_core::Error;
use overlord_db::Db;
use serde::Serialize;

use super::store::{RepoStatus, repo_row};

/// An analysis's state as the page reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum FootprintState {
    Pending,
    Ready,
    Failed,
}

/// `{error, status}`, in TS's key order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct FootprintStatus {
    /// The last failure's; `""` unless failed.
    pub error: String,
    pub status: FootprintState,
}

/// `root`'s analysis: pending before the first and while one runs, failed after a failure (older ranks may still price
/// the request), ready otherwise. `None` when the request's directory is no checkout: there is nothing to analyse.
pub fn footprint_status(
    db: &Db,
    root: Option<&str>,
    running: &dyn Fn(&str) -> bool,
) -> Result<Option<FootprintStatus>, Error> {
    let Some(root) = root else {
        return Ok(None);
    };
    let row = repo_row(db, root)?;
    let status = match row {
        Some(r) if !running(root) && r.status == RepoStatus::Failed => FootprintStatus {
            error: r.error,
            status: FootprintState::Failed,
        },
        Some(r) if !running(root) && r.status == RepoStatus::Ready => FootprintStatus {
            error: String::new(),
            status: FootprintState::Ready,
        },
        _ => FootprintStatus {
            error: String::new(),
            status: FootprintState::Pending,
        },
    };
    Ok(Some(status))
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use overlord_db::testdb;

    use super::{FootprintState, FootprintStatus, footprint_status};
    use crate::footprint::store::{record_failed, record_ready};

    const T0: f64 = 1_800_000_000.0;

    fn idle(_: &str) -> bool {
        false
    }
    fn busy(_: &str) -> bool {
        true
    }
    fn is(status: FootprintState, error: &str) -> FootprintStatus {
        FootprintStatus {
            error: error.into(),
            status,
        }
    }

    #[test]
    fn none_outside_a_checkout_pending_before_the_first_analysis_and_while_one_runs() {
        let db = testdb();
        assert_eq!(footprint_status(&db, None, &idle).unwrap(), None);
        assert_eq!(
            footprint_status(&db, Some("/r"), &idle).unwrap(),
            Some(is(FootprintState::Pending, ""))
        );
        record_ready(&db, "/r", "fp", "m", Some(&[]), T0).unwrap();
        assert_eq!(
            footprint_status(&db, Some("/r"), &busy).unwrap(),
            Some(is(FootprintState::Pending, ""))
        );
    }

    #[test]
    fn ready_after_a_success_and_failed_with_its_error_after_a_failure() {
        let db = testdb();
        record_ready(&db, "/r", "fp", "m", Some(&[]), T0).unwrap();
        assert_eq!(
            footprint_status(&db, Some("/r"), &idle).unwrap(),
            Some(is(FootprintState::Ready, ""))
        );
        record_failed(&db, "/r", "fp2", "402 Payment Required", T0 + 1.0).unwrap();
        assert_eq!(
            footprint_status(&db, Some("/r"), &idle).unwrap(),
            Some(is(FootprintState::Failed, "402 Payment Required"))
        );
    }
}
