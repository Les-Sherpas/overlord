//! The usage bar's one contract: Mimic's `Status`, the fields its status line reads, plus `usage.accounts` for the
//! details, cut from Mimic's own `/status` (`mimic/reads.rs`: its control API on this host, else its gateway). Mimic is
//! the only source of subscription usage, limits and 429 evidence: when it does not answer, there is no status.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use overlord_core::Env;
use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};
use tokio::sync::Mutex;
use utoipa::PartialSchema;
use utoipa::ToSchema;
use utoipa::openapi::RefOr;
use utoipa::openapi::schema::Schema;

/// The agent's `TIMEOUT_MS` for the same read; the watcher's read of Mimic's `/status` too.
pub const MIMIC_TIMEOUT: Duration = Duration::from_secs(2);
/// The agent's `POLL_MS`: how long one answer is held, however many tabs ask.
const STATUS_TTL_MS: f64 = 15_000.0;

/// A boxed future of the status reads.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// How a key of Mimic's `Status` is read: what a mismatch is, what an absent key is. A mismatch anywhere is no status.
mod key {
    use serde::{Deserialize, Deserializer};

    /// A key that must be there (`z.nullable()` accepts `null`, never an absent key).
    pub fn required<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
        deserializer: D,
    ) -> Result<Option<T>, D::Error> {
        Option::<T>::deserialize(deserializer)
    }

    /// `.optional()`: absent is fine (by serde's default), `null` is not.
    pub fn optional<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
        deserializer: D,
    ) -> Result<Option<T>, D::Error> {
        T::deserialize(deserializer).map(Some)
    }

    /// `.nullish()`: absent (by serde's default, `None`), `null` (`Some(None)`) or a value (`Some(Some)`).
    #[allow(
        clippy::option_option,
        reason = "a key is absent, `null` or a value: three states"
    )]
    pub fn nullish<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
        deserializer: D,
    ) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(deserializer).map(Some)
    }
}

/// A JSON number as Mimic sent it: an integer leaves as the integer it came in, a float as the float it was. Its
/// schema is a number.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Num(pub Number);

impl PartialSchema for Num {
    fn schema() -> RefOr<Schema> {
        <f64 as PartialSchema>::schema()
    }
}

impl ToSchema for Num {}

/// Mimic's `Status` (`mimic-status.ts`), plus `usage.accounts`: cut to `statusSchema`'s keys, in its order; a type
/// mismatch anywhere is no status.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(
    clippy::option_option,
    reason = "a key is absent, `null` or a value: three states"
)]
pub struct Status {
    pub proxy_running: bool,
    #[serde(
        default,
        deserialize_with = "key::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub restoring: Option<bool>,
    #[serde(
        default,
        deserialize_with = "key::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub pool_locked: Option<bool>,
    #[serde(
        default,
        deserialize_with = "key::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub fallback_ready: Option<bool>,
    #[serde(
        default,
        deserialize_with = "key::nullish",
        skip_serializing_if = "Option::is_none"
    )]
    pub usage: Option<Option<Usage>>,
    /// Every account of the pool, switched off ones included, in Mimic's order: what the account routes name
    /// (`mimic::accounts`). Absent from a Mimic that does not send it.
    #[serde(
        default,
        deserialize_with = "key::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub accounts: Option<Vec<PoolAccount>>,
}

/// One account of Mimic's pool, as its account routes name it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PoolAccount {
    pub id: String,
    pub label: String,
    /// Off: listed with its credential, but Mimic routes nothing to it and reads no usage of it, so it has no row in
    /// `usage.accounts`. A Mimic older than the switch sends none: every account is on.
    #[serde(default = "on")]
    #[schema(required = true)]
    pub enabled: bool,
}

fn on() -> bool {
    true
}

impl Status {
    /// `statusSchema.safeParse`: the cut `Status`, every key the schema does not name dropped, optional keys absent when
    /// absent, `usage.accounts` defaulting to `[]`; a type mismatch anywhere is no status.
    pub fn parse(v: &Value) -> Option<Status> {
        Status::deserialize(v).ok()
    }

    /// The cut value, as it prints.
    #[cfg(test)]
    pub fn json(&self) -> Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

/// The subscription usage block.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(
    clippy::option_option,
    reason = "a key is absent, `null` or a value: three states"
)]
pub struct Usage {
    pub pool: Pool,
    pub projection: Projection,
    pub pace: Pace,
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub lockout: Option<Lockout>,
    #[serde(
        default,
        deserialize_with = "key::nullish",
        skip_serializing_if = "Option::is_none"
    )]
    pub prediction: Option<Option<Prediction>>,
    /// A proxyd older than its per-account usage still has a status line worth relaying: no accounts then.
    #[serde(default)]
    pub accounts: Vec<Account>,
}

/// The pool's use, a percentage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Pool {
    pub used_pct: Num,
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub next_reset_at: Option<Num>,
    pub approx: bool,
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub stale_since: Option<Num>,
}

/// Where the forecast stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ProjectionState {
    Ready,
    Waiting,
    Stale,
    Collecting,
    NoReset,
}

/// What the pool reads at its next reset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Projection {
    pub state: ProjectionState,
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub used_pct_at_reset: Option<Num>,
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub at: Option<Num>,
}

/// How fast the pool is used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[allow(
    clippy::option_option,
    reason = "a key is absent, `null` or a value: three states"
)]
pub struct Pace {
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub short: Option<Num>,
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub sustainable: Option<Num>,
    /// The pace over the whole history, × the weekly pace; absent from a Mimic that does not send it.
    #[serde(
        default,
        deserialize_with = "key::nullish",
        skip_serializing_if = "Option::is_none"
    )]
    pub long: Option<Option<Num>>,
}

/// When the pool locks out, and when it comes back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Lockout {
    pub at: Num,
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub back: Option<Num>,
}

/// Whether the lockout forecast has learned enough.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum PredictionState {
    Learning,
    Ready,
}

/// The lockout forecast.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Prediction {
    pub state: PredictionState,
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub p_lockout: Option<Num>,
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub at_p10: Option<Num>,
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub at_p50: Option<Num>,
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub at_p90: Option<Num>,
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub for_hours_p50: Option<Num>,
}

/// One account's usage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[allow(
    clippy::option_option,
    reason = "a key is absent, `null` or a value: three states"
)]
pub struct Account {
    /// Mimic's key of the account: `acct-<id>`, the id of its entry in `accounts`. Absent from a Mimic that does not
    /// send it.
    #[serde(
        default,
        deserialize_with = "key::optional",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(nullable = false)]
    pub key: Option<String>,
    #[serde(
        default,
        deserialize_with = "key::nullish",
        skip_serializing_if = "Option::is_none"
    )]
    pub label: Option<Option<String>>,
    /// The plan's weekly allowance in Pro units (Pro 1, Max 5x 5, Ultra 10); `null` while the plan is unknown, absent
    /// from a Mimic older than its usage forecast.
    #[serde(
        default,
        deserialize_with = "key::nullish",
        skip_serializing_if = "Option::is_none"
    )]
    pub weight: Option<Option<Num>>,
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub seven_day: Option<Window>,
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub five_hour: Option<Window>,
    pub stale: bool,
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub last_error: Option<LastError>,
}

/// One rate-limit window of an account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Window {
    pub used_pct: Num,
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub resets_at: Option<Num>,
}

/// The last error an account's provider answered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LastError {
    #[serde(deserialize_with = "key::required")]
    #[schema(required = true)]
    pub status: Option<Num>,
    pub at: Num,
    pub retry_at: Num,
}

/// One status read: Mimic's cut `Status`, or `None` when Mimic does not answer, and when it was read.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct UsageStatus {
    /// When it was read, epoch ms.
    pub at: f64,
    #[schema(required = true)]
    pub status: Option<Status>,
}

#[cfg(test)]
impl UsageStatus {
    /// `{at, status}`.
    pub fn json(&self) -> Value {
        serde_json::to_value(self).unwrap_or_default()
    }
}

/// Mimic's `/status`, cut to `Status`: on its control API with the control token when `control.json` is on this host, else
/// on its gateway at `mimic.url` with the gateway key. `None` when Mimic does not answer: neither configured, a port of 0
/// or no token in `control.json`, a refused or slow connection, a non-200 (a Mimic older than 1.7.0 answers 404 on its
/// gateway), or a body that is not a `Status`.
pub async fn read_mimic(env: &Env) -> Option<Status> {
    let reads = crate::mimic::Reads::of(env).ok()?;
    let body = reads.get_json("/status", MIMIC_TIMEOUT).await.ok()?;
    Status::parse(&body)
}

/// What the status read asks of Mimic: its `Status`, or `None` when it does not answer.
pub trait MimicRead: Send + Sync + fmt::Debug {
    fn read(&self) -> BoxFuture<'_, Option<Status>>;
}

/// Mimic as overlordd reaches it: [`read_mimic`] in `env`, `control.json` and the gateway settings read afresh each time
/// (a Mimic restart's new port and token apply at once).
#[derive(Debug, Clone)]
pub struct MimicApi {
    pub env: Env,
}

impl MimicRead for MimicApi {
    fn read(&self) -> BoxFuture<'_, Option<Status>> {
        Box::pin(read_mimic(&self.env))
    }
}

struct Held {
    at: f64,
    answer: UsageStatus,
}

/// `statusReader`: one status read per poll, held `STATUS_TTL_MS`: one Mimic read per poll period, however many tabs
/// ask. The held answer is locked across the read, so callers that ask while it is stale wait for the one read.
pub struct StatusReader {
    mimic: Arc<dyn MimicRead>,
    held: Mutex<Option<Held>>,
}

impl fmt::Debug for StatusReader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StatusReader").finish_non_exhaustive()
    }
}

impl StatusReader {
    pub fn new(mimic: Arc<dyn MimicRead>) -> Self {
        StatusReader {
            mimic,
            held: Mutex::new(None),
        }
    }

    /// One status read: Mimic's `Status`, or no status when it does not answer.
    pub async fn read(&self, at_ms: f64) -> UsageStatus {
        let mut held = self.held.lock().await;
        if let Some(held) = held.as_ref()
            && at_ms - held.at < STATUS_TTL_MS
            && at_ms >= held.at
        {
            return held.answer.clone();
        }
        self.ask(&mut held, at_ms).await
    }

    /// The status read afresh, as after a change to Mimic's accounts, whatever is held. The lock is held across the
    /// read: asking after dropping the held answer would let the 15 s poll or the stream refill it in between, and the
    /// answer would then predate the change that asked for it.
    pub async fn read_fresh(&self, at_ms: f64) -> UsageStatus {
        let mut held = self.held.lock().await;
        self.ask(&mut held, at_ms).await
    }

    /// Asks Mimic and holds the answer; the caller holds the lock.
    async fn ask(&self, held: &mut Option<Held>, at_ms: f64) -> UsageStatus {
        let answer = UsageStatus {
            at: at_ms,
            status: self.mimic.read().await,
        };
        *held = Some(Held {
            at: at_ms,
            answer: answer.clone(),
        });
        answer
    }
}
