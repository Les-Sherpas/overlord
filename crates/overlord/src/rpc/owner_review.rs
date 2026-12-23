//! The host's admission fence for native OMP review receipts.

use std::fmt::{self, Write as _};
use std::sync::{Arc, Mutex};

use overlord_core::Error;
use overlord_db::Db;
use overlord_node_proto::session::{
    OwnerReviewMethod, OwnerReviewReceipt, OwnerReviewRequest, OwnerReviewVerdict,
};

use crate::merge::slots::{accept_review_receipt, owner_review_target};

/// Register local starts and deliver verified native completions.
#[derive(Clone)]
pub(crate) struct ReviewSink {
    receive: Arc<ReceiveReview>,
    admit: Option<Arc<AdmitReview>>,
}

type AdmitReview = dyn Fn(&str, &OwnerReviewRequest, &str, f64) -> Result<(), Error> + Send + Sync;
type ReceiveReview =
    dyn Fn(&str, &OwnerReviewRequest, &OwnerReviewReceipt, f64) -> Result<(), Error> + Send + Sync;

impl fmt::Debug for ReviewSink {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReviewSink").finish_non_exhaustive()
    }
}

impl ReviewSink {
    pub(crate) fn new(
        receive: impl Fn(&str, &OwnerReviewRequest, &OwnerReviewReceipt, f64) -> Result<(), Error>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            receive: Arc::new(receive),
            admit: None,
        }
    }

    pub(crate) fn with_admission(
        mut self,
        admit: impl Fn(&str, &OwnerReviewRequest, &str, f64) -> Result<(), Error>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.admit = Some(Arc::new(admit));
        self
    }

    pub(super) fn admit(
        &self,
        owner: &str,
        request: &OwnerReviewRequest,
        run_id: &str,
        now: f64,
    ) -> Result<(), Error> {
        let admit = self.admit.as_ref().ok_or_else(|| {
            Error::refused(format!("rpc {owner}: local owner reviews are unavailable"))
        })?;
        admit(owner, request, run_id, now)
    }

    pub(super) fn receive(
        &self,
        owner: &str,
        request: &OwnerReviewRequest,
        receipt: &OwnerReviewReceipt,
        now: f64,
    ) -> Result<(), Error> {
        (self.receive)(owner, request, receipt, now)
    }
}

/// OCR's current delegate does not isolate excluded paths before reading the diff.
pub(crate) fn validate_review_method(method: OwnerReviewMethod) -> Result<(), Error> {
    match method {
        OwnerReviewMethod::OmpReview => Ok(()),
        OwnerReviewMethod::OcrDelegate => Err(Error::refused(
            "managed OCR delegate is unavailable: use `omp-review` in `merge_review_start`",
        )),
    }
}

/// Only the host chooses the run's `UUIDv4`, from the system random generator.
pub(crate) fn new_run_id() -> Result<String, Error> {
    let mut bytes = [0; 16];
    aws_lc_rs::rand::fill(&mut bytes).map_err(|_| Error::internal("no random bytes"))?;
    let [_, _, _, _, _, _, version, _, variant, ..] = &mut bytes;
    *version = (*version & 0x0f) | 0x40;
    *variant = (*variant & 0x3f) | 0x80;
    let mut id = String::with_capacity(36);
    for (position, byte) in bytes.into_iter().enumerate() {
        if matches!(position, 4 | 6 | 8 | 10) {
            id.push('-');
        }
        write!(id, "{byte:02x}").map_err(Error::internal)?;
    }
    Ok(id)
}

pub(crate) fn matches_target(request: &OwnerReviewRequest, receipt: &OwnerReviewReceipt) -> bool {
    receipt.version == 1
        && receipt.repository == request.repository
        && receipt.pull_request == request.pull_request
        && receipt.head == request.head
        && receipt.merge_base == request.merge_base
        && receipt.method == request.method
        && !receipt.summary.trim().is_empty()
        && match receipt.verdict {
            OwnerReviewVerdict::Clean => receipt.open_findings == 0,
            OwnerReviewVerdict::Findings => receipt.open_findings > 0,
        }
}

/// The uplink must be able to read a stop ACK even when a receipt write cannot get either database lock.
pub(crate) fn try_save_node(
    db: &Mutex<Db>,
    owner: &str,
    request: &OwnerReviewRequest,
    receipt: &OwnerReviewReceipt,
    now: f64,
) -> Result<(), Error> {
    let mut db = db
        .try_lock()
        .map_err(|_| Error::internal("owner review receipt store unavailable"))?;
    db.without_busy_wait(|db| {
        save(db, owner, request, receipt, now)?;
        crate::daemon::events::publish(db, crate::daemon::events::DaemonEvent::SlotMoved);
        Ok(())
    })
}

pub(crate) fn save(
    db: &Db,
    owner: &str,
    request: &OwnerReviewRequest,
    receipt: &OwnerReviewReceipt,
    now: f64,
) -> Result<(), Error> {
    validate_review_method(request.method)?;
    if !matches_target(request, receipt) {
        return Err(Error::refused(
            "owner review receipt does not match the admitted target",
        ));
    }
    db.atomically(|| {
        let current = owner_review_target(
            db,
            &request.workspace,
            owner,
            &request.repository,
            request.pull_request,
        )?;
        if current.slot_no != request.slot_no
            || current.head != request.head
            || current.merge_base != request.merge_base
            || current.incarnation != request.incarnation
            || current.epoch != request.epoch
        {
            return Err(Error::refused("owner review admission no longer holds"));
        }
        accept_review_receipt(db, &request.workspace, owner, receipt, now)
    })
}
