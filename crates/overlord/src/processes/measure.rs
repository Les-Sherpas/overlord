//! The host load the pass counted, as the heartbeat carries it to the panel ([`HostLoad`]), and the pool's rounding
//! helpers. overlordd measures nothing of the host: the pool counts declared loads.

use serde::{Deserialize, Serialize};

use super::pool::Res;

/// The CPU average's time constant: a step of `c` shows as `c·(1 − e^(−t/τ))` after `t`.
pub const CPU_TAU_MS: f64 = 20_000.0;

/// The load the pass counted, as the heartbeat carries it to the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "lowercase")]
pub enum HostLoad {
    /// What the host uses: millicores busy (smoothed) and MiB in use.
    Measured { cpu: u64, ram: u64 },
    /// Not measured: the pool counts declared loads.
    Declared,
    /// No sample (no fresh pass wrote one): the pool counts declared
    /// loads only. Also what a source this binary does not know reads as.
    #[default]
    #[serde(other)]
    Unsampled,
}

impl HostLoad {
    pub fn measured(self) -> Option<Res> {
        match self {
            HostLoad::Measured { cpu, ram } => Some(Res { cpu, ram }),
            HostLoad::Unsampled | HostLoad::Declared => None,
        }
    }

    pub fn source(self) -> LoadSource {
        match self {
            HostLoad::Unsampled => LoadSource::Unsampled,
            HostLoad::Declared => LoadSource::Declared,
            HostLoad::Measured { .. } => LoadSource::Measured,
        }
    }
}

/// Where the pool's numbers come from, as the panel says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum LoadSource {
    /// The host's measured load beside the declared ones.
    Measured,
    /// Declared loads only, by design.
    Declared,
    /// Declared loads only, because no sample was taken.
    Unsampled,
}

/// `n` rounded to a whole count, 0 when negative or not a number.
pub fn millis(n: f64) -> u64 {
    #[allow(
        clippy::as_conversions,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rounded, clamped at 0 and far below u64::MAX: millicores and MiB of one host"
    )]
    let whole = if n.is_finite() && n > 0.0 {
        n.round() as u64
    } else {
        0
    };
    whole
}

/// `n` as a float: exact for any host's millicores and MiB.
pub fn u64_f64(n: u64) -> f64 {
    #[allow(
        clippy::as_conversions,
        clippy::cast_precision_loss,
        reason = "millicores and MiB of one host: far below 2^52"
    )]
    let f = n as f64;
    f
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn the_heartbeat_form_names_its_source() {
        let m = HostLoad::Measured { cpu: 1, ram: 2 };
        assert_eq!(
            serde_json::to_value(m).unwrap(),
            serde_json::json!({ "source": "measured", "cpu": 1, "ram": 2 })
        );
        assert_eq!(
            serde_json::to_value(HostLoad::Declared).unwrap(),
            serde_json::json!({ "source": "declared" })
        );
        // A source a later overlordd writes reads as unsampled here, not as an unreadable heartbeat.
        let later: HostLoad =
            serde_json::from_value(serde_json::json!({ "source": "estimated", "cpu": 1 })).unwrap();
        assert_eq!(later, HostLoad::Unsampled);
    }
}
