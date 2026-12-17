//! The Actions page's outside reads: the open pull requests waiting on the user's review or assigned to them
//! ([`github`]), and the legacy list `a-toi.md`, each line marked probably done once the pull request or issue it links
//! to is merged or closed ([`legacy`]). Both come from one read kept between refreshes ([`cache`]). The page merges them
//! with what overlordd already holds (pins, published Lavish pages, sessions' asks) and orders the lot
//! (`packages/core/src/actions`). Read-only: nothing is written to GitHub or to the file.

pub mod cache;
pub mod github;
pub mod legacy;

use serde::Serialize;
use utoipa::ToSchema;

use github::DuePr;
use legacy::LegacyLine;

/// What `GET /actions-due` answers: the last read and whether one runs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, ToSchema)]
pub struct ActionsDueView {
    /// When the last good read ended, epoch seconds; null before the first.
    #[schema(required = true)]
    pub read_ts: Option<f64>,
    pub reading: bool,
    /// Why the last read failed; null when it did not. The previous read stays on show.
    #[schema(required = true)]
    pub error: Option<String>,
    pub prs: Vec<DuePr>,
    pub legacy: Vec<LegacyLine>,
    /// The legacy list's path; null when it is absent (nothing to import).
    #[schema(required = true)]
    pub legacy_file: Option<String>,
}
