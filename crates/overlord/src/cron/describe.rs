//! A crontab expression in English words, for the common shapes a user schedule takes: every N minutes, hourly at
//! :MM, every N hours, daily, on weekdays, on given weekdays, monthly on a day. Anything else reads
//! `custom schedule: <expr>`. Deterministic: no model, no clock.

const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const DAY_NAMES: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

/// `schedule` in words; `custom schedule: <expr>` for a shape this describer does not name.
pub fn describe(schedule: &str) -> String {
    let expr = schedule.trim();
    shape(expr).unwrap_or_else(|| format!("custom schedule: {expr}"))
}

fn shape(expr: &str) -> Option<String> {
    let fields: Vec<&str> = expr.split_whitespace().collect();
    let [minute, hour, dom, month, dow] = fields.as_slice() else {
        return None;
    };
    if *month != "*" {
        return None;
    }
    if *dom == "*" && *dow == "*" {
        if *hour == "*" {
            if *minute == "*" {
                return Some("every minute".to_owned());
            }
            if let Some(n) = step(minute) {
                if n >= 60 || 60_u32.is_multiple_of(n) {
                    return Some(format!("every {n} minutes"));
                }
                let marks: Vec<String> = (0..60)
                    .step_by(usize::try_from(n).ok()?)
                    .map(|m| format!(":{m:02}"))
                    .collect();
                return Some(format!("every hour at {}", and_list(&marks)));
            }
            let m = number(minute, 59)?;
            return Some(format!("hourly at :{m:02}"));
        }
        let m = number(minute, 59)?;
        if let Some(n) = step(hour) {
            return Some(format!("every {n} hours at :{m:02}"));
        }
    }
    let at = format!("{:02}:{:02}", number(hour, 23)?, number(minute, 59)?);
    match (*dom, *dow) {
        ("*", "*") => Some(format!("every day at {at}")),
        ("*", dow) => {
            let days = weekdays(dow)?;
            Some(match days.as_slice() {
                [1, 2, 3, 4, 5] => format!("every weekday at {at}"),
                [0, 6] => format!("every weekend day at {at}"),
                _ => {
                    let names = days
                        .iter()
                        .map(|&d| DAYS.get(d).copied())
                        .collect::<Option<Vec<_>>>()?;
                    format!("every {} at {at}", and_list(&names))
                }
            })
        }
        (dom, "*") => Some(format!("monthly on day {} at {at}", number(dom, 31)?)),
        _ => None,
    }
}

/// `*/N`'s N.
fn step(field: &str) -> Option<u32> {
    field
        .strip_prefix("*/")?
        .parse()
        .ok()
        .filter(|n: &u32| *n > 0)
}

fn number(field: &str, max: u32) -> Option<u32> {
    field.parse().ok().filter(|n| *n <= max)
}

/// The day of week field as sorted weekday numbers (0 = Sunday): a list of days, names or `a-b` ranges.
fn weekdays(field: &str) -> Option<Vec<usize>> {
    let mut days = Vec::new();
    for part in field.split(',') {
        match part.split_once('-') {
            Some((a, b)) => {
                let (a, b) = (day(a)?, day(b)?);
                if a > b {
                    return None;
                }
                days.extend(a..=b);
            }
            None => days.push(day(part)?),
        }
    }
    let mut days: Vec<usize> = days.into_iter().map(|d| d % 7).collect();
    days.sort_unstable();
    days.dedup();
    Some(days)
}

fn day(text: &str) -> Option<usize> {
    let lower = text.to_ascii_lowercase();
    if let Some(at) = DAY_NAMES.iter().position(|n| *n == lower) {
        return Some(at);
    }
    lower.parse().ok().filter(|d| *d <= 7)
}

fn and_list<T: std::borrow::Borrow<str>>(items: &[T]) -> String {
    match items {
        [] => String::new(),
        [one] => one.borrow().to_owned(),
        [init @ .., last] => format!("{} and {}", init.join(", "), last.borrow()),
    }
}

#[cfg(test)]
mod tests {
    use super::describe;

    #[test]
    fn common_shapes_read_as_words_and_the_rest_as_custom() {
        for (expr, words) in [
            ("* * * * *", "every minute"),
            ("*/15 * * * *", "every 15 minutes"),
            ("*/45 * * * *", "every hour at :00 and :45"),
            ("*/22 * * * *", "every hour at :00, :22 and :44"),
            ("*/59 * * * *", "every hour at :00 and :59"),
            ("*/0 * * * *", "custom schedule: */0 * * * *"),
            ("5 * * * *", "hourly at :05"),
            ("30 */2 * * *", "every 2 hours at :30"),
            ("0 9 * * *", "every day at 09:00"),
            ("0 9 * * 1-5", "every weekday at 09:00"),
            ("0 8 * * mon", "every Monday at 08:00"),
            (
                "30 18 * * 1,3,5",
                "every Monday, Wednesday and Friday at 18:30",
            ),
            ("0 10 * * 6,0", "every weekend day at 10:00"),
            ("0 7 1 * *", "monthly on day 1 at 07:00"),
            ("0 9 1 1 *", "custom schedule: 0 9 1 1 *"),
            (
                "0 9 * * 1;0 10 * * 2",
                "custom schedule: 0 9 * * 1;0 10 * * 2",
            ),
        ] {
            assert_eq!(describe(expr), words, "{expr}");
        }
    }
}
