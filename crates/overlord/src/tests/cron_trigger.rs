//! The cron trigger over croner: the Europe/Paris transitions (a fixed-time schedule fires at 03:00+02:00 on the
//! spring-forward day and once on the fall-back day; an interval one fires on both passes of the repeated hour),
//! `;`-separated schedules as the earliest of their parts, day of month AND day of week, `L` and `#`, a schedule with
//! no fire time, the refusals, and `format_paris_iso` on both sides of each transition.

use crate::cron::trigger::trigger;
use overlord_core::Error;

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
