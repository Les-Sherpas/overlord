//! The cron trigger over croner: the Europe/Paris transitions (a fixed-time schedule fires at 03:00+02:00 on the
//! spring-forward day and once on the fall-back day; an interval one fires on both passes of the repeated hour),
//! `;`-separated schedules as the earliest of their parts, day of month AND day of week, `L` and `#`, a schedule with
//! no fire time, the refusals, and `format_paris_iso` on both sides of each transition.

use crate::cron::trigger::{format_paris_iso, trigger};
use jiff::Timestamp;
use jiff::civil::date;
use jiff::tz::TimeZone;
use overlord_core::Error;

const T0: f64 = 1_800_000_000.0;

/// `Date.UTC(y, m - 1, d, h, mi) / 1000`.
fn utc(year: i16, month: i8, day: i8, hour: i8, minute: i8) -> f64 {
    let s = date(year, month, day)
        .at(hour, minute, 0, 0)
        .to_zoned_datetime(TimeZone::UTC)
        .unwrap()
        .timestamp()
        .as_second();
    i32::try_from(s).map(f64::from).unwrap()
}

/// An RFC 3339 instant as epoch seconds.
fn at(text: &str) -> f64 {
    let s = text.parse::<Timestamp>().unwrap().as_second();
    i32::try_from(s).map(f64::from).unwrap()
}

/// Epoch seconds as `Date#toISOString`.
fn iso(epoch: Option<f64>) -> String {
    let epoch = epoch.expect("a fire time");
    assert_eq!(epoch.fract(), 0.0);
    let s: i64 = format!("{epoch:.0}").parse().unwrap();
    Timestamp::from_second(s)
        .unwrap()
        .strftime("%Y-%m-%dT%H:%M:%S.000Z")
        .to_string()
}

fn next(schedule: &str, now: f64, previous: Option<f64>) -> Option<f64> {
    trigger(schedule).unwrap().next_epoch(now, previous)
}

#[test]
fn a_fixed_time_fires_at_three_on_the_spring_forward_day_and_once_on_the_fall_back_day() {
    // 2026-03-29: Paris jumps from 02:00 to 03:00; 02:30 does not happen, so it fires as the clock reaches 03:00.
    let spring = next("30 2 * * *", utc(2026, 3, 28, 12, 0), None);
    assert_eq!(
        format_paris_iso(spring.unwrap()),
        "2026-03-29T03:00:00+02:00"
    );
    // 2026-10-25: 02:00-02:59 runs twice; a fixed time fires on the first pass only.
    let t = trigger("30 2 * * *").unwrap();
    let first = t.next_epoch(utc(2026, 10, 25, 0, 0), None);
    let second = t.next_epoch(first.unwrap(), first);
    assert_eq!(iso(first), "2026-10-25T00:30:00.000Z");
    assert_eq!(iso(second), "2026-10-26T01:30:00.000Z");
}

#[test]
fn an_interval_fires_on_both_passes_of_the_repeated_hour() {
    let t = trigger("7 * * * *").unwrap();
    let first = t.next_epoch(utc(2026, 10, 25, 0, 0), None);
    let second = t.next_epoch(first.unwrap(), first);
    let third = t.next_epoch(second.unwrap(), second);
    assert_eq!(iso(first), "2026-10-25T00:07:00.000Z");
    assert_eq!(iso(second), "2026-10-25T01:07:00.000Z");
    assert_eq!(iso(third), "2026-10-25T02:07:00.000Z");
}

#[test]
fn schedule_union_in_paris_time() {
    let t = trigger("0 8-21 * * *; 0 0,3,6 * * *").unwrap();
    assert_eq!(
        t.next_epoch(at("2026-11-20T22:30:00+01:00"), None),
        Some(at("2026-11-21T00:00:00+01:00"))
    );
    assert_eq!(
        t.next_epoch(at("2026-11-21T06:30:00+01:00"), None),
        Some(at("2026-11-21T08:00:00+01:00"))
    );
}

#[test]
fn day_of_month_and_day_of_week_both_hold() {
    // 2027-01-15T08:00Z (T0): the next Friday the 13th is in August.
    assert_eq!(
        format_paris_iso(next("0 0 13 * fri", T0, None).unwrap()),
        "2027-08-13T00:00:00+02:00"
    );
    // The next Monday 29 February is 2044.
    assert_eq!(
        format_paris_iso(next("0 0 29 2 mon", T0, None).unwrap()),
        "2044-02-29T00:00:00+01:00"
    );
}

#[test]
fn a_day_that_never_happens_in_its_months_has_no_fire_time() {
    assert_eq!(next("0 0 31 2 *", T0, None), None);
    assert_eq!(next("0 0 31 4 *", T0, None), None);
}

#[test]
fn last_days_nth_weekdays_and_names() {
    // T0: the last day of January, its last Monday, the first Monday of February.
    assert_eq!(iso(next("0 0 L * *", T0, None)), "2027-01-30T23:00:00.000Z");
    assert_eq!(
        iso(next("0 9 * * MON#L", T0, None)),
        "2027-01-25T08:00:00.000Z"
    );
    assert_eq!(
        iso(next("0 9 * FEB Mon#1", T0, None)),
        "2027-02-01T08:00:00.000Z"
    );
    // Weekdays are POSIX: 0 and 7 are Sunday; T0 is a Friday.
    assert_eq!(iso(next("0 9 * * 0", T0, None)), "2027-01-17T08:00:00.000Z");
    assert_eq!(iso(next("0 9 * * 7", T0, None)), "2027-01-17T08:00:00.000Z");
    assert_eq!(
        iso(next("0 9 * * 1-7/2", T0, None)),
        "2027-01-15T08:00:00.000Z"
    );
}

fn refusal(schedule: &str) -> String {
    match trigger(schedule) {
        Err(Error::Refused { message, exit_code }) => {
            assert_eq!(exit_code, 1);
            message
        }
        other => panic!("{schedule:?}: {other:?}"),
    }
}

#[test]
fn bad_schedules_are_refused_naming_the_schedule() {
    assert_eq!(refusal(""), "empty schedule");
    assert_eq!(refusal(" ; ;"), "empty schedule");
    for schedule in [
        "not a cron",
        "1 2 3 4; 0 * * * *",
        "0 0 0 * * *",
        "*/0 * * * *",
        "0 25 * * *",
        "0 * 0 * *",
        "0 0 * * 8",
        "0 0 * foo *",
        "0 0 * * mon-Xyz",
        "0 mon * * *",
    ] {
        let said = refusal(schedule);
        assert!(
            said.starts_with(&format!("schedule '{schedule}': ")),
            "{schedule:?}: {said}"
        );
    }
}

#[test]
fn format_paris_iso_on_both_sides_of_each_transition() {
    let spring = utc(2026, 3, 29, 1, 0);
    assert_eq!(format_paris_iso(spring - 1.0), "2026-03-29T01:59:59+01:00");
    assert_eq!(format_paris_iso(spring), "2026-03-29T03:00:00+02:00");
    let fall = utc(2026, 10, 25, 1, 0);
    assert_eq!(format_paris_iso(fall - 1800.0), "2026-10-25T02:30:00+02:00");
    assert_eq!(format_paris_iso(fall + 1800.0), "2026-10-25T02:30:00+01:00");
    // The epoch is floored.
    assert_eq!(format_paris_iso(spring - 0.5), "2026-03-29T01:59:59+01:00");
}
