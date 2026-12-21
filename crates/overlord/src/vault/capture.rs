//! Values a session captured for a create (`capture_secret`, ticket `vault-write-tool`): a script of the session reads
//! a value where it shows (a page in the node's browser) and hands it to the central on the verb's stdin; the central
//! keeps it here, in memory only, under a handle (`cap_<hex>`) the session's agent sees instead of the value. Only
//! `create_credential` of the same caller turns a handle back into its value, to send it to the vault node.
//!
//! A handle is never an omp secret placeholder: omp fills a placeholder back into a tool's arguments and into bash,
//! which would put the value in a transcript; a handle means nothing outside this store. Each value joins the
//! [`Cleaner`] when captured, so no verb output or audit row can carry it.

use std::collections::BTreeMap;
use std::sync::Mutex;

use overlord_core::clean::Cleaner;

/// How long a captured value is kept, in seconds: fifteen minutes.
pub const CAPTURE_TTL_S: f64 = 15.0 * 60.0;
/// The most values one caller holds at once.
pub const CAPTURES_MAX: usize = 16;
/// The longest value captured, in bytes (the node's own bound on a field).
pub const CAPTURE_MAX_BYTES: usize = 64 * 1024;
/// What every handle starts with.
pub const HANDLE_PREFIX: &str = "cap_";
/// How many random bytes a handle carries, as lowercase hex after [`HANDLE_PREFIX`].
const HANDLE_BYTES: usize = 12;

/// Whether `text` has a handle's exact shape: [`HANDLE_PREFIX`] then 24 lowercase hex digits. Anything else is never
/// looked up nor quoted (it may be a value typed where a handle belongs).
pub fn is_handle(text: &str) -> bool {
    text.strip_prefix(HANDLE_PREFIX).is_some_and(|hex| {
        hex.len() == HANDLE_BYTES * 2
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    })
}

/// One captured value: who captured it, where it came from as they said, when it lapses. Its `Debug` never shows the
/// value.
struct Captured {
    owner: String,
    source: String,
    value: String,
    expires_ts: f64,
}

/// A handle handed out: its id, where the value came from, when it lapses.
#[derive(Debug, Clone, PartialEq)]
pub struct Handle {
    pub handle: String,
    pub source: String,
    pub expires_ts: f64,
}

/// The captured values, by handle.
#[derive(Default)]
pub struct Captures {
    held: Mutex<BTreeMap<String, Captured>>,
}

impl std::fmt::Debug for Captures {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Captures")
            .field("held", &crate::locks::lock(&self.held).len())
            .finish()
    }
}

impl Captures {
    /// Keep `value` for `owner` (a session, or `user`), `source` saying where it came from: its handle. Refused for an
    /// empty or oversized value, and when `owner` holds [`CAPTURES_MAX`] live ones. The value joins `cleaner` first.
    pub fn capture(
        &self,
        cleaner: &Cleaner,
        owner: &str,
        source: &str,
        value: String,
        now: f64,
    ) -> Result<Handle, String> {
        if value.is_empty() || value.len() > CAPTURE_MAX_BYTES {
            return Err(format!(
                "the value is empty or over {CAPTURE_MAX_BYTES} bytes: nothing was captured"
            ));
        }
        cleaner.add(&value);
        let id = crate::digest::random_bytes(HANDLE_BYTES)
            .map(|bytes| format!("{HANDLE_PREFIX}{}", crate::digest::hex(&bytes)))
            .map_err(|e| e.message().to_owned())?;
        let mut held = crate::locks::lock(&self.held);
        held.retain(|_, c| c.expires_ts > now);
        if held.values().filter(|c| c.owner == owner).count() >= CAPTURES_MAX {
            return Err(format!(
                "{owner} holds {CAPTURES_MAX} captured values already: use them with create_credential, or wait for them to lapse ({} minutes)",
                CAPTURE_TTL_S / 60.0
            ));
        }
        let expires_ts = now + CAPTURE_TTL_S;
        held.insert(
            id.clone(),
            Captured {
                owner: owner.to_owned(),
                source: source.to_owned(),
                value,
                expires_ts,
            },
        );
        Ok(Handle {
            handle: id,
            source: source.to_owned(),
            expires_ts,
        })
    }

    /// The value of `handle`, for `owner` alone: refused for a handle that lapsed, was used, or is another caller's
    /// (worded alike, so a handle's owner is never told).
    pub fn value(&self, handle: &str, owner: &str, now: f64) -> Result<String, String> {
        let held = crate::locks::lock(&self.held);
        match held.get(handle) {
            Some(c) if c.owner == owner && c.expires_ts > now => Ok(c.value.clone()),
            _ => Err(format!(
                "{handle} names no value {owner} captured in the last {} minutes: capture it again with capture_secret",
                CAPTURE_TTL_S / 60.0
            )),
        }
    }

    /// Where `handle`'s value came from, when it is `owner`'s.
    pub fn source(&self, handle: &str, owner: &str) -> Option<String> {
        crate::locks::lock(&self.held)
            .get(handle)
            .filter(|c| c.owner == owner)
            .map(|c| c.source.clone())
    }

    /// Drop `handles`: their item was created.
    pub fn used(&self, handles: &[String]) {
        let mut held = crate::locks::lock(&self.held);
        for handle in handles {
            held.remove(handle);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use overlord_core::clean::Cleaner;

    use super::{CAPTURE_TTL_S, CAPTURES_MAX, Captures};

    #[test]
    fn a_handle_gives_its_value_to_its_owner_alone_until_it_lapses_or_is_used() {
        let captures = Captures::default();
        let cleaner = Cleaner::default();
        let got = captures
            .capture(
                &cleaner,
                "Ann",
                "console",
                "s3cret-value-1".to_owned(),
                100.0,
            )
            .unwrap();
        assert!(super::is_handle(&got.handle), "{got:?}");
        assert!(!super::is_handle("cap_sk-live-not-a-handle"));
        assert!(!super::is_handle(&got.handle.to_uppercase()));
        assert!(!got.handle.contains("s3cret"));
        assert_eq!(
            cleaner.clean("leaked s3cret-value-1"),
            "leaked [secret]",
            "the value joins the cleaner"
        );
        assert_eq!(
            captures.value(&got.handle, "Ann", 101.0).unwrap(),
            "s3cret-value-1"
        );
        let other = captures.value(&got.handle, "Rex", 101.0).unwrap_err();
        assert!(other.contains("names no value Rex captured"), "{other}");
        assert!(
            captures
                .value(&got.handle, "Ann", 100.0 + CAPTURE_TTL_S)
                .is_err()
        );
        captures.used(std::slice::from_ref(&got.handle));
        assert!(captures.value(&got.handle, "Ann", 101.0).is_err());
    }

    #[test]
    fn an_empty_value_and_one_capture_too_many_are_refused() {
        let captures = Captures::default();
        let cleaner = Cleaner::default();
        assert!(
            captures
                .capture(&cleaner, "Ann", "x", String::new(), 0.0)
                .is_err()
        );
        for n in 0..CAPTURES_MAX {
            captures
                .capture(&cleaner, "Ann", "x", format!("value-{n}"), 0.0)
                .unwrap();
        }
        assert!(
            captures
                .capture(&cleaner, "Ann", "x", "one more".to_owned(), 0.0)
                .is_err()
        );
        assert!(
            captures
                .capture(
                    &cleaner,
                    "Ann",
                    "x",
                    "later".to_owned(),
                    CAPTURE_TTL_S + 1.0
                )
                .is_ok(),
            "lapsed ones make room"
        );
    }
}
