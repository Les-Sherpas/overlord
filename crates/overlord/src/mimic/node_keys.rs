//! Each node's own Mimic hub key (docs/design/distributed-overlord, decision N6): the central mints a hub instance for a
//! node when it enrolls ([`enroll`]) and removes it when the node is revoked ([`revoke_key`]), through its Mimic's
//! instance admin ([`super::hub::HubAdmin`]). The instance is named after the node's id, which is never reused. The key
//! goes to the node in its enrollment reply and nowhere else: the central keeps the instance's name, never its key.

use std::sync::{Mutex, MutexGuard, PoisonError};

use overlord_core::{Env, Error};
use overlord_db::Db;
use overlord_node_proto::enroll::{EnrollReply, MimicGrant, NodePublicKey};

use super::config::{self, URL_ROW};
use super::error::MimicError;
use super::hub::{HubAdmin, Removal};
use crate::node::enroll;
use crate::node::registry::{self, Revoked};

/// One enrollment at a time in this overlordd: an instance is cleared, minted and recorded before the next one starts.
static ENROLLING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn lock(db: &Mutex<Db>) -> MutexGuard<'_, Db> {
    db.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Redeem `code` with `public_key` and give the node its own Mimic hub key: the code is checked, the hub instance named
/// after the node minted (any leftover of that name, from an enrollment cut short, removed first), then the code
/// redeemed. A refused code is refused before the hub is asked; a hub that cannot mint the key leaves the code
/// redeemable ([`Error::Unavailable`]); a redeem refused after the mint removes the instance again.
pub async fn enroll(
    db: &Mutex<Db>,
    env: &Env,
    code: &str,
    public_key: &NodePublicKey,
    now: f64,
) -> Result<EnrollReply, Error> {
    let _one = ENROLLING.lock().await;
    let pending = enroll::pending(&lock(db), code, public_key, now)?;
    let unavailable = |e: MimicError| {
        Error::Unavailable(format!(
            "the central cannot give node {} its Mimic hub key: {e}; its code still redeems once that is fixed",
            pending.name
        ))
    };
    let url = config::node_url(env)
        .map_err(|e| unavailable(MimicError::Config(e.message().to_owned())))?
        .ok_or_else(|| unavailable(MimicError::NotConfigured { missing: URL_ROW }))?;
    let hub = HubAdmin::of(env).map_err(unavailable)?;
    let instance = pending.id.0.clone();
    hub.remove(&instance).await.map_err(unavailable)?;
    let key = hub.add(&instance).await.map_err(unavailable)?;
    let redeemed = enroll::redeem(&lock(db), code, public_key, &instance, now);
    match redeemed {
        Ok(node) => Ok(EnrollReply {
            node,
            mimic: Some(MimicGrant { url, key }),
            // The route adds the central's own key (`node::http`), which the uplinks hold.
            central_key: None,
        }),
        Err(refused) => {
            if let Err(e) = hub.remove(&instance).await {
                tracing::warn!(
                    "node enrollment refused, but its Mimic hub instance {instance} stays: {e}"
                );
            }
            Err(refused)
        }
    }
}

/// Remove the Mimic hub instance of the node [`registry::revoke`] just revoked, so its key stops working, and forget it
/// on the node's row; the instance's name when one was removed. Only an instance this central minted (named after the
/// node's id) is removed: a name a user gave before nodes got their own key may be shared, so it is forgotten only. A
/// hub that cannot remove it is [`Error::Unavailable`], naming the retry: the node stays revoked and its row keeps the
/// instance's name.
pub async fn revoke_key(
    db: &Mutex<Db>,
    env: &Env,
    name: &str,
    revoked: &Revoked,
) -> Result<Option<String>, Error> {
    let Some(instance) = &revoked.mimic_instance else {
        return Ok(None);
    };
    if *instance != revoked.id.0 {
        registry::forget_mimic_instance(&lock(db), &revoked.id)?;
        return Ok(None);
    }
    let removed = match HubAdmin::of(env) {
        Ok(hub) => hub.remove(instance).await,
        Err(e) => Err(e),
    };
    match removed {
        Ok(Removal::Removed | Removal::Absent) => {
            registry::forget_mimic_instance(&lock(db), &revoked.id)?;
            Ok(Some(instance.clone()))
        }
        Err(e) => Err(Error::Unavailable(format!(
            "node {name} is revoked and its uplink cut, but its Mimic hub key (instance {instance}) still works: {e}; run `overlord node revoke {name}` again once Mimic answers"
        ))),
    }
}

#[cfg(test)]
mod tests;
