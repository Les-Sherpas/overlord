//! Wall-clock time as overlord prints and reads it: epoch seconds (the [`crate::clock::Clock::now`] scale) to
//! `HH:MM` on the workspace's clock, to ISO-8601, and ISO-8601 back to epoch seconds. Each follows the JavaScript
//! `Date` it is compatible with: same truncation, same field roll-over, same text for a time no `Date` holds.

use std::sync::LazyLock;

use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use regex::Regex;

use crate::Error;
use crate::clock::{
    DAY_SECONDS, HOUR_SECONDS, MICROS_PER_SECOND, MILLIS_PER_SECOND, MINUTE_SECONDS, to_ms,
};

/// The workspace's one timezone: schedules fire, and the panel draws wall clocks, in it whatever the host's `TZ` says.
pub const TZ: &str = "Europe/Paris";

/// `Europe/Paris` from the tz database; UTC on a host without one (jiff bundles no tzdb on macOS or Linux).
fn workspace_tz() -> TimeZone {
    TimeZone::get(TZ).unwrap_or(TimeZone::UTC)
}

/// The timestamp `seconds` after the epoch, `None` outside jiff's range (or NaN).
pub fn timestamp(seconds: f64) -> Option<Timestamp> {
    SignedDuration::try_from_secs_f64(seconds)
        .and_then(Timestamp::from_duration)
        .ok()
}

/// `HH:MM` of an epoch second on the workspace's wall clock (`TZ`): how every line to the main session names a time. JS
/// truncates the millisecond toward zero; a timestamp no `Date` holds (NaN) is `Invalid Date`, where `Intl` throws.
pub fn hhmm(ts: f64) -> String {
    timestamp(to_ms(ts).trunc() / MILLIS_PER_SECOND).map_or_else(
        || "Invalid Date".to_owned(),
        |stamp| {
            stamp
                .to_zoned_datetime(workspace_tz())
                .strftime("%H:%M")
                .to_string()
        },
    )
}

/// Epoch seconds → `YYYY-MM-DDTHH:MM:SSZ`, fraction dropped (floored); `None` stays `None`, and so does a timestamp
/// no `Date` holds (where `toISOString` throws).
pub fn iso(ts: Option<f64>) -> Option<String> {
    let stamp = timestamp(ts?.floor())?;
    Some(stamp.strftime("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// `new Date(ts * 1000).toISOString()`: `YYYY-MM-DDTHH:MM:SS.mmmZ`, the millisecond truncated (`Date`'s `TimeClip`); a
/// timestamp no `Date` holds is `Invalid time value`, where `toISOString` throws. The whole milliseconds become an
/// integer through a duration of that many seconds (exact, with no float cast): dividing them back by 1000 as a float
/// would land a hair under the millisecond and print the one before.
pub fn iso_millis(ts: f64) -> Result<String, Error> {
    SignedDuration::try_from_secs_f64(to_ms(ts).trunc())
        .ok()
        .and_then(|millis| Timestamp::from_millisecond(millis.as_secs()).ok())
        .map(|t| t.strftime("%Y-%m-%dT%H:%M:%S%.3fZ").to_string())
        .ok_or_else(|| Error::internal(format!("Invalid time value: {ts}")))
}

static ISO_TS: LazyLock<Regex> = LazyLock::new(|| {
    #[expect(
        clippy::expect_used,
        reason = "a constant pattern: the parse_ts tests compile it, so a bad edit fails them, never a user"
    )]
    Regex::new(
        r"^(?<year>[0-9]{4})-(?<month>[0-9]{2})-(?<day>[0-9]{2})[T ](?<hour>[0-9]{2}):(?<minute>[0-9]{2})(?::(?<second>[0-9]{2})(?:\.(?<frac>[0-9]+))?)?(?<zone>Z|[+-][0-9]{2}:?[0-9]{2})?$",
    )
    .expect("ISO_TS compiles")
});

/// ISO-8601 timestamp (`2026-11-20T16:24:53.792753Z`, maybe `+00:00`) → epoch seconds. Parsed by hand with `Date`'s
/// field arithmetic: a two-digit year (`0050`) is 19xx and out-of-range fields roll over (month `13` is next
/// January). No zone means local time (the system zone), as Python's naive `timestamp()`.
pub fn parse_ts(s: &str) -> Result<f64, Error> {
    let invalid = || Error::Internal(format!("Invalid isoformat string: '{s}'"));
    let captures = ISO_TS.captures(s).ok_or_else(invalid)?;
    let field = |name: &str| -> f64 {
        captures
            .name(name)
            .and_then(|m| m.as_str().parse::<f64>().ok())
            .unwrap_or(0.0)
    };
    let micros = captures.name("frac").map_or(0.0, |frac| {
        let six: String = frac
            .as_str()
            .chars()
            .chain(std::iter::repeat('0'))
            .take(6)
            .collect();
        six.parse::<f64>().unwrap_or(0.0) / MICROS_PER_SECOND
    });
    let wall = date_utc(
        field("year"),
        field("month") - 1.0,
        field("day"),
        field("hour"),
        field("minute"),
        field("second"),
    );
    let Some(zone) = captures.name("zone").map(|m| m.as_str()) else {
        let civil = timestamp(wall)
            .ok_or_else(invalid)?
            .to_zoned_datetime(TimeZone::UTC)
            .datetime();
        let local = TimeZone::system()
            .to_ambiguous_zoned_datetime(civil)
            .compatible()
            .map_err(|_| invalid())?;
        return Ok(local.timestamp().as_duration().as_secs_f64() + micros);
    };
    let utc = wall + micros;
    if zone == "Z" {
        return Ok(utc);
    }
    let sign = if zone.starts_with('-') { -1.0 } else { 1.0 };
    let digits: String = zone.chars().skip(1).filter(|c| *c != ':').collect();
    let (hours, minutes) = digits.split_at(2.min(digits.len()));
    let number = |text: &str| text.parse::<f64>().unwrap_or(0.0);
    Ok(utc - sign * (number(hours) * HOUR_SECONDS + number(minutes) * MINUTE_SECONDS))
}

/// `Date.UTC(year, month, day, hour, minute, second) / 1000`: ECMAScript's MakeDay/MakeTime, in f64 like JS, with a
/// year 0..=99 read as 1900 + year and every field allowed to roll over.
fn date_utc(year: f64, month: f64, day: f64, hour: f64, minute: f64, second: f64) -> f64 {
    let year = if (0.0..=99.0).contains(&year) {
        1900.0 + year
    } else {
        year
    };
    let year = year + (month / 12.0).floor();
    let month = month.rem_euclid(12.0) + 1.0;
    let days = days_from_civil(year, month, 1.0) + day - 1.0;
    days * DAY_SECONDS + hour * HOUR_SECONDS + minute * MINUTE_SECONDS + second
}

/// Days since 1970-01-01 of a proleptic Gregorian date (`month` 1..=12), Howard Hinnant's algorithm.
fn days_from_civil(year: f64, month: f64, day: f64) -> f64 {
    let year = if month <= 2.0 { year - 1.0 } else { year };
    let era = (year / 400.0).floor();
    let yoe = year - era * 400.0;
    let mp = (month + 9.0) % 12.0;
    let doy = ((153.0 * mp + 2.0) / 5.0).floor() + day - 1.0;
    let doe = yoe * 365.0 + (yoe / 4.0).floor() - (yoe / 100.0).floor() + doy;
    era * 146_097.0 + doe - 719_468.0
}

/// `iso`, `iso_millis` and `parse_ts` against what `Date` computes for the same input (each expectation produced by
/// `bun`), and `hhmm` on the Paris wall clock across a DST change.
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{hhmm, iso, iso_millis, parse_ts};
    use crate::Error;

    #[test]
    fn iso_drops_the_fraction_and_keeps_null() {
        assert_eq!(
            iso(Some(1_800_000_000.9)).as_deref(),
            Some("2027-01-15T08:00:00Z")
        );
        assert_eq!(iso(None), None);
        assert_eq!(iso(Some(f64::NAN)), None);
    }

    #[test]
    fn iso_millis_truncates_to_the_millisecond_and_refuses_nan() {
        assert_eq!(
            iso_millis(1_800_000_000.123_9).unwrap(),
            "2027-01-15T08:00:00.123Z"
        );
        assert_eq!(
            iso_millis(1_800_000_000.0).unwrap(),
            "2027-01-15T08:00:00.000Z"
        );
        assert_eq!(
            iso_millis(f64::NAN),
            Err(Error::Internal("Invalid time value: NaN".to_owned()))
        );
    }

    #[test]
    #[allow(clippy::float_cmp)]
    fn parse_ts_reads_the_z_and_offset_forms_with_6_digit_fractions() {
        assert_eq!(parse_ts("2027-01-15T08:00:00Z").unwrap(), 1_800_000_000.0);
        assert_eq!(
            parse_ts("2027-01-15T08:00:00.500000Z").unwrap(),
            1_800_000_000.5
        );
        assert_eq!(parse_ts("2027-01-15T08:01:00.5Z").unwrap(), 1_800_000_060.5);
        assert_eq!(
            parse_ts("2027-01-15T09:00:00+01:00").unwrap(),
            1_800_000_000.0
        );
        let close = parse_ts("2026-11-20T16:24:53.792753+00:00").unwrap();
        assert!((close - 1_795_191_893.792_753).abs() < 5e-7, "{close}");
        assert_eq!(
            parse_ts("yesterday"),
            Err(Error::Internal(
                "Invalid isoformat string: 'yesterday'".to_owned()
            ))
        );
    }

    #[test]
    #[allow(clippy::float_cmp)]
    fn parse_ts_rolls_fields_over_as_date_does() {
        // bun: Date.UTC(50, 0, 1) / 1000, Date.UTC(2027, 12, 32, 25, 61, 61) / 1000.
        assert_eq!(parse_ts("0050-01-01T00:00:00Z").unwrap(), -631_152_000.0);
        assert_eq!(parse_ts("2027-13-32T25:61:61Z").unwrap(), 1_833_069_721.0);
        assert_eq!(parse_ts("2027-01-15 07:00-0100").unwrap(), 1_800_000_000.0);
        assert!(parse_ts("2027-01-15T08:00:00").is_ok());
    }

    #[test]
    fn hhmm_is_the_paris_wall_clock() {
        assert_eq!(hhmm(1_800_000_000.0), "09:00");
        assert_eq!(hhmm(1_800_000_000.0 + 6.0 * 30.0 * 86_400.0), "10:00");
    }
}
