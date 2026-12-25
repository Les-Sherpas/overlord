//! The merge execution boundary. Slot policy stays with its owners; only verified lane authority can turn a
//! policy-approved operation into a protected send. Compatibility transport is not authority or receipt evidence.

pub mod authority;
pub mod contract;
pub(super) mod legacy;
mod store;

use overlord_core::Error;
use overlord_db::Db;

use super::slots::Slot;
use authority::{ExistingProvider, LaneStatus, LegacyRoute, Phase};
use contract::Owner;
use legacy::LegacyPermit;

/// The daemon uses integral scheduling seconds. A bad or backward clock cannot create an authority grant.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "Rust's saturating float-to-integer cast; scheduling only, not identity or authorization"
)]
pub(super) fn schedule_seconds(now: f64) -> u64 {
    now as u64
}

pub(super) fn run_recovery(db: &Db, now: f64) -> Result<(), Error> {
    authority::recover_due(
        db,
        schedule_seconds(now),
        &[
            &ExistingProvider(Owner::Native),
            &ExistingProvider(Owner::GitHub),
        ],
    )?;
    authority::publish_blockers(db, now)
}

/// The permit an Overlord-native write to `slot` needs: its repository's lane must hold the native compatibility route,
/// unchanged since it was observed. Compatibility keeps that route open; it is no strict grant ([`LegacyPermit`]).
pub(super) fn native_permit(
    db: &Db,
    key: &str,
    slot: &Slot,
    now: f64,
) -> Result<LegacyPermit, Error> {
    let Some(lane) = authority::legacy_key(db, key, slot.slot_no, &slot.base)? else {
        return Err(Error::Unavailable(
            "merge execution blocked: missing immutable destination repository identity".to_owned(),
        ));
    };
    let status =
        authority::compatibility(db, &lane, Ok(LegacyRoute::Native), schedule_seconds(now))?;
    if matches!(status.phase, Phase::Compatibility { .. }) {
        return Ok(LegacyPermit::Compatibility {
            lane,
            revision: status.revision,
        });
    }
    Err(Error::Unavailable(format!(
        "{}: {}",
        slot.repo,
        status.description()
    )))
}

pub(super) fn status_for_slot(db: &Db, slot: &Slot) -> Result<Option<LaneStatus>, Error> {
    let Some(key) = authority::legacy_key(db, &slot.workspace, slot.slot_no, &slot.base)? else {
        return Ok(None);
    };
    authority::status(db, &key)
}
