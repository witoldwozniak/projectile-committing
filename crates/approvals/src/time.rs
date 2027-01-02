//! When something happens, in the words of a person's own day and time zone.

use rune_core::time::LocalTime;
use types::Time;

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const DAY: Time = 24 * 60 * 60 * 1000;

/// Such as "today at 14:10" or "on Jan 3 at 14:10".
pub fn moment(at: Time, now: Time) -> String {
    words(LocalTime::at(at), LocalTime::at(now), LocalTime::at(now + DAY))
}

/// The time of day, such as "14:10".
pub fn clock(at: Time) -> String {
    let at = LocalTime::at(at);
    format!("{:02}:{:02}", at.hour, at.minute)
}

/// Such as "Jan 3".
pub fn day(at: Time) -> String {
    date(LocalTime::at(at))
}

fn date(at: LocalTime) -> String {
    format!("{} {}", MONTHS[at.month as usize - 1], at.day)
}

fn words(at: LocalTime, now: LocalTime, tomorrow: LocalTime) -> String {
    let same = |other: LocalTime| (at.year, at.month, at.day) == (other.year, other.month, other.day);
    let day = if same(now) {
        "today".to_owned()
    } else if same(tomorrow) {
        "tomorrow".to_owned()
    } else {
        format!("on {}", date(at))
    };
    format!("{day} at {:02}:{:02}", at.hour, at.minute)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_is_told_by_its_day() {
        let hour = DAY / 24;
        // 2026-12-28 at 22:05 in Warsaw.
        let now = 1_798_491_900_000;
        let told = |at: Time| {
            let there = |at| LocalTime::at_offset(at, 3600);
            words(there(at), there(now), there(now + DAY))
        };
        assert_eq!(told(now + hour), "today at 23:05");
        assert_eq!(told(now + 2 * hour), "tomorrow at 00:05");
        assert_eq!(told(now + 4 * DAY), "on Jan 1 at 22:05");
    }
}
