//! What overlordd keeps of each owner's egress (migration step 129): its calls by host (`egress_hosts`: counts, bytes,
//! the last status, whether the user revoked the host) and its consents to send a secret to a host (`egress_secrets`).
//! A consent is asked once, on the user's approval card (`crate::approvals`, requester kind `lens` or `plugin`), and
//! holds until the user removes it; a denial holds the same way. Never a body, a URL's path or query, or a value.

use overlord_core::Error;
use overlord_core::state::iso;
use overlord_db::Db;
use rusqlite::{OptionalExtension as _, params};
use serde::Serialize;
use utoipa::ToSchema;

use super::Owner;
use crate::approvals::{OtherRequest, mark_used, record_other, state_of};

/// The approval card's verb for a secret's first use.
pub const VERB: &str = "egress secret";

/// Count one call of `owner` to `host` at `now`: its status (none when no answer came) and the bytes it answered.
pub fn record_call(
    db: &Db,
    key: &str,
    owner: &Owner,
    host: &str,
    status: Option<u16>,
    bytes: u64,
    now: f64,
) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO egress_hosts (workspace, owner, host, calls, bytes, last_status, last_ts)
         VALUES (?1, ?2, ?3, 1, ?4, ?5, ?6)
         ON CONFLICT (workspace, owner, host) DO UPDATE SET calls = calls + 1, bytes = bytes + excluded.bytes,
           last_status = excluded.last_status, last_ts = excluded.last_ts",
        params![
            key,
            owner.key(),
            host,
            i64::try_from(bytes).unwrap_or(i64::MAX),
            status,
            now
        ],
    )?;
    Ok(())
}

/// Whether the user revoked `host` for `owner`.
pub fn host_revoked(db: &Db, key: &str, owner: &Owner, host: &str) -> Result<bool, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT revoked FROM egress_hosts WHERE workspace = ?1 AND owner = ?2 AND host = ?3",
            params![key, owner.key(), host],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .is_some_and(|revoked| revoked == 1))
}

/// The user revokes `host` for `owner` (or allows it again): a revoked host's calls are refused before any request.
pub fn set_revoked(
    db: &Db,
    key: &str,
    owner: &Owner,
    host: &str,
    revoked: bool,
    now: f64,
) -> Result<(), Error> {
    db.conn().execute(
        "INSERT INTO egress_hosts (workspace, owner, host, last_ts, revoked) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (workspace, owner, host) DO UPDATE SET revoked = excluded.revoked",
        params![key, owner.key(), host.to_ascii_lowercase(), now, i64::from(revoked)],
    )?;
    Ok(())
}

/// Where a secret's use stands for an owner and a host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Consent {
    /// The user approved it: overlordd injects it.
    Granted,
    /// Its approval card, this number, waits for the user.
    Pending(i64),
    /// The user denied it: refused until they remove it from the owner's list.
    Denied,
}

type SecretRow = (String, Option<i64>);

fn secret_row(
    db: &Db,
    key: &str,
    owner: &str,
    reference: &str,
    host: &str,
) -> Result<Option<SecretRow>, Error> {
    Ok(db
        .conn()
        .query_row(
            "SELECT state, approval FROM egress_secrets WHERE workspace = ?1 AND owner = ?2 AND ref = ?3 AND host = ?4",
            params![key, owner, reference, host],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

/// Where `owner`'s use of `reference` for `host` stands at `now`. The first use records a pending consent and raises its
/// approval card; a pending one takes the card's answer (an approval is used up and holds for good); a card that lapsed
/// unanswered is raised again. `placement` is how the card says the value is sent.
pub fn consent(
    db: &Db,
    key: &str,
    owner: &Owner,
    reference: &str,
    host: &str,
    placement: &str,
    now: f64,
) -> Result<Consent, Error> {
    db.atomically(|| {
        let owner_key = owner.key();
        match secret_row(db, key, &owner_key, reference, host)? {
            Some((state, _)) if state == "granted" => Ok(Consent::Granted),
            Some((state, _)) if state == "denied" => Ok(Consent::Denied),
            Some((_, Some(id))) => match state_of(db, id, now)?.as_deref() {
                Some("approved" | "used") => {
                    mark_used(db, id, now)?;
                    settle(db, id, true, now)?;
                    Ok(Consent::Granted)
                }
                Some("denied") => {
                    settle(db, id, false, now)?;
                    Ok(Consent::Denied)
                }
                Some("pending") => Ok(Consent::Pending(id)),
                _ => ask(db, key, owner, reference, host, placement, now).map(Consent::Pending),
            },
            _ => ask(db, key, owner, reference, host, placement, now).map(Consent::Pending),
        }
    })
}

/// Raise the approval card for `owner`'s use of `reference` for `host`, recording the consent pending on it.
fn ask(
    db: &Db,
    key: &str,
    owner: &Owner,
    reference: &str,
    host: &str,
    placement: &str,
    now: f64,
) -> Result<i64, Error> {
    let argv: Vec<String> = [
        owner.kind(),
        owner.id(),
        "sends",
        reference,
        "to",
        host,
        "as",
        placement,
    ]
    .iter()
    .map(|w| (*w).to_owned())
    .collect();
    let why = format!(
        "a secret is yours: {} {} sends it to {host} in every call from now on, until you remove it from its Network list. Its value never reaches the {}: overlordd adds it to the request",
        owner.kind(),
        owner.id(),
        owner.kind()
    );
    let digest = crate::digest::sha256_hex(
        format!("{key}\n{}\n{reference}\n{host}", owner.key()).as_bytes(),
    );
    let id = record_other(
        db,
        &OtherRequest {
            workspace: key,
            requester_kind: owner.kind(),
            requester: owner.id(),
            verb: VERB,
            argv: &argv,
            why: &why,
            digest: &digest,
        },
        now,
    )?;
    db.conn().execute(
        "INSERT INTO egress_secrets (workspace, owner, ref, host, placement, state, approval, requested_ts)
         VALUES (?1, ?2, ?3, ?4, ?5, 'pending', ?6, ?7)
         ON CONFLICT (workspace, owner, ref, host) DO UPDATE SET placement = excluded.placement, state = 'pending',
           approval = excluded.approval, requested_ts = excluded.requested_ts, decided_ts = NULL",
        params![key, owner.key(), reference, host, placement, id, now],
    )?;
    Ok(id)
}

/// The user answered approval `id`: the consent pending on it is granted or denied at `now`, and an approval used up.
/// An approval no consent waits on changes nothing.
pub fn settle(db: &Db, id: i64, approved: bool, now: f64) -> Result<(), Error> {
    db.conn().execute(
        "UPDATE egress_secrets SET state = ?1, decided_ts = ?2 WHERE approval = ?3 AND state = 'pending'",
        params![if approved { "granted" } else { "denied" }, now, id],
    )?;
    if approved {
        mark_used(db, id, now)?;
    }
    Ok(())
}

/// The user removes `owner`'s consent for `reference` and `host`, granted, denied or pending: its next use asks again.
/// False when there was none.
pub fn forget_secret(
    db: &Db,
    key: &str,
    owner: &Owner,
    reference: &str,
    host: &str,
) -> Result<bool, Error> {
    Ok(db.conn().execute(
        "DELETE FROM egress_secrets WHERE workspace = ?1 AND owner = ?2 AND ref = ?3 AND host = ?4",
        params![key, owner.key(), reference, host],
    )? > 0)
}

/// Everything kept of `owner`: a removed lens leaves nothing a later lens of the same id would inherit.
pub fn forget_owner(db: &Db, key: &str, owner: &Owner) -> Result<(), Error> {
    db.conn().execute(
        "DELETE FROM egress_hosts WHERE workspace = ?1 AND owner = ?2",
        params![key, owner.key()],
    )?;
    db.conn().execute(
        "DELETE FROM egress_secrets WHERE workspace = ?1 AND owner = ?2",
        params![key, owner.key()],
    )?;
    Ok(())
}

/// A host an owner called.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct EgressHost {
    pub host: String,
    pub calls: i64,
    /// The bytes its answers carried.
    pub bytes: i64,
    /// The last call's status; none when it got no answer.
    #[schema(required = true)]
    pub last_status: Option<u16>,
    /// When the last call was made (ISO 8601).
    pub last: String,
    /// The user revoked it: calls to it are refused.
    pub revoked: bool,
}

/// Where a secret's consent stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum EgressSecretState {
    Pending,
    Granted,
    Denied,
}

/// A secret an owner holds, or asked for: by reference, never its value.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct EgressSecret {
    #[serde(rename = "ref")]
    #[schema(rename = "ref")]
    pub reference: String,
    pub host: String,
    /// `header <name>` or `query <name>`.
    pub placement: String,
    pub state: EgressSecretState,
    /// The approval card's number while it waits.
    #[schema(required = true)]
    pub approval: Option<i64>,
    /// When the user answered (ISO 8601).
    #[schema(required = true)]
    pub decided: Option<String>,
}

/// What an owner reached out to and holds: the panel's Network list.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct EgressAccess {
    /// Most recently called first.
    pub hosts: Vec<EgressHost>,
    pub secrets: Vec<EgressSecret>,
}

/// `owner`'s list at `now`, its pending consents brought up to the cards' answers first.
pub fn access(db: &Db, key: &str, owner: &Owner, now: f64) -> Result<EgressAccess, Error> {
    let owner_key = owner.key();
    let pending: Vec<i64> = db
        .conn()
        .prepare(
            "SELECT approval FROM egress_secrets WHERE workspace = ?1 AND owner = ?2 AND state = 'pending' AND approval IS NOT NULL",
        )?
        .query_map(params![key, owner_key], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in pending {
        match state_of(db, id, now)?.as_deref() {
            Some("approved" | "used") => settle(db, id, true, now)?,
            Some("denied") => settle(db, id, false, now)?,
            _ => {}
        }
    }
    let hosts = db
        .conn()
        .prepare(
            "SELECT host, calls, bytes, last_status, last_ts, revoked FROM egress_hosts
              WHERE workspace = ?1 AND owner = ?2 ORDER BY last_ts DESC, host",
        )?
        .query_map(params![key, owner_key], |r| {
            Ok(EgressHost {
                host: r.get(0)?,
                calls: r.get(1)?,
                bytes: r.get(2)?,
                last_status: r.get(3)?,
                last: iso(Some(r.get(4)?)).unwrap_or_default(),
                revoked: r.get::<_, i64>(5)? == 1,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let secrets = db
        .conn()
        .prepare(
            "SELECT ref, host, placement, state, approval, decided_ts FROM egress_secrets
              WHERE workspace = ?1 AND owner = ?2 ORDER BY host, ref",
        )?
        .query_map(params![key, owner_key], |r| {
            let state: String = r.get(3)?;
            let state = match state.as_str() {
                "granted" => EgressSecretState::Granted,
                "denied" => EgressSecretState::Denied,
                _ => EgressSecretState::Pending,
            };
            Ok(EgressSecret {
                reference: r.get(0)?,
                host: r.get(1)?,
                placement: r.get(2)?,
                approval: (state == EgressSecretState::Pending)
                    .then(|| r.get(4))
                    .transpose()?
                    .flatten(),
                state,
                decided: iso(r.get(5)?),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(EgressAccess { hosts, secrets })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]
mod tests {
    use overlord_db::{Db, testdb};

    use super::{
        Consent, EgressSecretState, access, consent, forget_owner, forget_secret, host_revoked,
        record_call, set_revoked,
    };
    use crate::approvals::{decide, list};
    use crate::egress::Owner;
    use crate::store::workspaces::{WorkspaceFields, init_workspace};

    const KEY: &str = "/t/ws";

    fn db() -> Db {
        let db = testdb();
        init_workspace(&db, KEY, "Lead", 0.0, &WorkspaceFields::default()).unwrap();
        db
    }

    fn weather() -> Owner {
        Owner::Lens("weather".into())
    }

    #[test]
    fn a_secret_asks_once_and_the_answer_holds_until_the_user_removes_it() {
        let db = db();
        let ask = |now| {
            consent(
                &db,
                KEY,
                &weather(),
                "secret:perso/K",
                "api.example.com",
                "query appid",
                now,
            )
            .unwrap()
        };
        let Consent::Pending(id) = ask(1.0) else {
            panic!("the first use asks")
        };
        assert_eq!(
            ask(2.0),
            Consent::Pending(id),
            "a second use waits on the same card"
        );
        let card = list(&db, 2.0)
            .unwrap()
            .into_iter()
            .find(|a| a.id == id)
            .unwrap();
        assert_eq!(
            (
                card.requester_kind.as_str(),
                card.requester.as_str(),
                card.verb.as_str()
            ),
            ("lens", "weather", "egress secret")
        );
        assert!(
            card.argv
                .join(" ")
                .contains("secret:perso/K to api.example.com as query appid")
        );
        decide(&db, id, true, 3.0).unwrap();
        assert_eq!(ask(4.0), Consent::Granted);
        assert_eq!(
            ask(10_000.0),
            Consent::Granted,
            "a yes holds past the approval's 30 minutes"
        );
        assert_eq!(
            list(&db, 4.0)
                .unwrap()
                .into_iter()
                .find(|a| a.id == id)
                .unwrap()
                .state,
            "used"
        );
        assert!(
            matches!(
                consent(
                    &db,
                    KEY,
                    &weather(),
                    "secret:perso/K",
                    "evil.example",
                    "query appid",
                    5.0
                )
                .unwrap(),
                Consent::Pending(_)
            ),
            "another host asks again"
        );
        assert!(forget_secret(&db, KEY, &weather(), "secret:perso/K", "api.example.com").unwrap());
        assert!(
            matches!(ask(6.0), Consent::Pending(other) if other != id),
            "removed, it asks again"
        );
    }

    #[test]
    fn a_denial_holds_and_shows_in_the_list() {
        let db = db();
        let ask = |now| {
            consent(
                &db,
                KEY,
                &weather(),
                "op://P/W/key",
                "api.example.com",
                "header authorization",
                now,
            )
            .unwrap()
        };
        let Consent::Pending(id) = ask(1.0) else {
            panic!()
        };
        decide(&db, id, false, 2.0).unwrap();
        let listed = access(&db, KEY, &weather(), 3.0).unwrap();
        assert_eq!(listed.secrets[0].state, EgressSecretState::Denied);
        assert_eq!(ask(4.0), Consent::Denied);
    }

    #[test]
    fn calls_are_counted_by_host_and_a_revoked_host_is_kept_revoked() {
        let db = db();
        record_call(&db, KEY, &weather(), "api.example.com", Some(200), 120, 1.0).unwrap();
        record_call(&db, KEY, &weather(), "api.example.com", None, 0, 2.0).unwrap();
        let listed = access(&db, KEY, &weather(), 3.0).unwrap();
        assert_eq!(listed.hosts.len(), 1);
        assert_eq!(
            (
                listed.hosts[0].calls,
                listed.hosts[0].bytes,
                listed.hosts[0].last_status
            ),
            (2, 120, None)
        );
        assert!(!host_revoked(&db, KEY, &weather(), "api.example.com").unwrap());
        set_revoked(&db, KEY, &weather(), "api.example.com", true, 4.0).unwrap();
        record_call(&db, KEY, &weather(), "api.example.com", Some(200), 1, 5.0).unwrap();
        assert!(host_revoked(&db, KEY, &weather(), "api.example.com").unwrap());
        assert!(
            !host_revoked(
                &db,
                KEY,
                &Owner::Plugin("weather".into()),
                "api.example.com"
            )
            .unwrap(),
            "per owner"
        );
        forget_owner(&db, KEY, &weather()).unwrap();
        assert_eq!(access(&db, KEY, &weather(), 6.0).unwrap().hosts, Vec::new());
    }
}
