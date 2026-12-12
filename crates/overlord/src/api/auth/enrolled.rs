//! Whether a passkey ever stood here. It outlives the rows on purpose: deleting the last
//! credential must not reopen enrolment.

use overlord_core::Error;
use overlord_db::Db;
use rusqlite::OptionalExtension as _;

/// True once a passkey has been registered, whatever stands in `web_passkeys` now.
pub fn enrolled_before(db: &Db) -> Result<bool, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT value FROM web_meta WHERE key = 'enrolled'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .is_some())
}

/// Record the enrollment for good.
pub fn mark_enrolled(db: &Db) -> Result<(), Error> {
    db.conn().execute(
        "INSERT OR REPLACE INTO web_meta (key, value) VALUES ('enrolled', '1')",
        [],
    )?;
    Ok(())
}
