//! Times and durations in words.

use rune::LocalTime;
use types::Time;

pub(crate) const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// Such as "14:02".
pub(crate) fn clock(at: Time, offset: i32) -> String {
    let at = LocalTime::at_offset(at, offset);
    format!("{:02}:{:02}", at.hour, at.minute)
}

/// Such as "Today" or "December 28, 2026".
pub(crate) fn day(at: Time, now: Time, offset: i32) -> String {
    let number = |at: Time| (at + i64::from(offset) * 1000).div_euclid(DAY);
    match number(now) - number(at) {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => {
            const MONTHS: [&str; 12] = [
                "January",
                "February",
                "March",
                "April",
                "May",
                "June",
                "July",
                "August",
                "September",
                "October",
                "November",
                "December",
            ];
            let at = LocalTime::at_offset(at, offset);
            format!("{} {}, {}", MONTHS[at.month as usize - 1], at.day, at.year)
        }
    }
}

/// Such as "48 s" or "2 m 14 s".
pub(crate) fn took(ms: i64) -> String {
    let seconds = (ms + 500) / 1000;
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, 0) => "a moment".into(),
        (0, 0, seconds) => format!("{seconds} s"),
        (0, minutes, 0) => format!("{minutes} m"),
        (0, minutes, seconds) => format!("{minutes} m {seconds} s"),
        (hours, minutes, _) => format!("{hours} h {minutes} m"),
    }
}

/// The times that a reminder offers.
pub(crate) fn later(now: Time, offset: i32) -> [(&'static str, Time); 5] {
    let ahead = i64::from(offset) * 1000;
    let today = (now + ahead).div_euclid(DAY);
    let nine = |day: i64| day * DAY + 9 * HOUR - ahead;
    // Day 0, the first of January 1970, was a Thursday.
    let monday = today + 7 - (today + 3).rem_euclid(7);
    [
        ("In 20 minutes", now + 20 * MINUTE),
        ("In 1 hour", now + HOUR),
        ("In 3 hours", now + 3 * HOUR),
        ("Tomorrow at 9:00", nine(today + 1)),
        ("Next Monday at 9:00", nine(monday)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Monday, December 28, 2026, at 23:30 in Warsaw.
    const LATE: Time = 1_798_497_000_000;
    const WARSAW: i32 = 3600;

    #[test]
    fn days_change_at_the_users_midnight() {
        assert_eq!(clock(LATE, WARSAW), "23:30");
        assert_eq!(day(LATE, LATE + 20 * MINUTE, WARSAW), "Today");
        assert_eq!(day(LATE, LATE + 40 * MINUTE, WARSAW), "Yesterday");
        assert_eq!(day(LATE, LATE + 2 * DAY, WARSAW), "December 28, 2026");
    }

    #[test]
    fn reminders_come_at_nine_and_always_later() {
        let times = later(LATE, WARSAW);
        assert!(times.iter().all(|(_, at)| *at > LATE));
        assert_eq!((clock(times[3].1, WARSAW), day(LATE, times[3].1, WARSAW)), ("09:00".into(), "Yesterday".into()));
        assert_eq!(day(times[4].1, 0, WARSAW), "January 4, 2027", "the Monday after this one");
    }

    #[test]
    fn durations_are_short() {
        let all =
            [(200, "a moment"), (48_000, "48 s"), (134_000, "2 m 14 s"), (120_000, "2 m"), (3_900_000, "1 h 5 m")];
        all.into_iter().for_each(|(ms, words)| assert_eq!(took(ms), words));
    }
}
