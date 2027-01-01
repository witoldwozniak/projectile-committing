//! Small things that several views of this part draw or say the same way.

use look::{Look, Ringed, corner, motion, size, space, text};
use rune::{El, Icon, LocalTime, Tx, col, el, icon, row};
use types::Time;

pub const MINUTE: Time = 60_000;
pub const HOUR: Time = 60 * MINUTE;
pub const DAY: Time = 24 * HOUR;

macro_rules! icons {
    ($($name:ident $body:literal)*) => {
        $(pub static $name: Icon = Icon {
            name: stringify!($name),
            view: 16.0,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</g>"
            ),
        };)*
    };
}

// Drawn for this app.
icons! {
    HOME r#"<path d="M2.5 7.2L8 2.5L13.5 7.2V13.5H9.7V9.7H6.3V13.5H2.5Z"/>"#
    PLUS r#"<path d="M8 3V13M3 8H13"/>"#
    FOLDER r#"<path d="M2 12.5V4H6.2L7.8 5.7H14V12.5Z"/>"#
    SWAP r#"<path d="M3 5.5H13M10.3 2.8L13 5.5L10.3 8.2M13 10.5H3M5.7 7.8L3 10.5L5.7 13.2"/>"#
    SEARCH r#"<path d="M11.2 7A4.2 4.2 0 1 1 2.8 7A4.2 4.2 0 1 1 11.2 7M10.2 10.2L13.5 13.5"/>"#
    SETTINGS r#"<path d="M2.5 4.5H8.2M11.8 4.5H13.5M2.5 11.5H4.2M7.8 11.5H13.5M11.8 4.5A1.8 1.8 0 1 1 8.2 4.5A1.8 1.8 0 1 1 11.8 4.5M7.8 11.5A1.8 1.8 0 1 1 4.2 11.5A1.8 1.8 0 1 1 7.8 11.5"/>"#
    SOUND r#"<path d="M2.5 6H5L8.3 3.2V12.8L5 10H2.5ZM10.8 5.8Q12.3 8 10.8 10.2M12.6 4Q15.2 8 12.6 12"/>"#
    SILENT r#"<path d="M2.5 6H5L8.3 3.2V12.8L5 10H2.5ZM10.8 6.2L14.2 9.8M14.2 6.2L10.8 9.8"/>"#
    UP r#"<path d="M4.5 9.8L8 6.3L11.5 9.8"/>"#
    USAGE r#"<path d="M2.5 13.5V9.5M6.2 13.5V5.5M9.8 13.5V7.5M13.5 13.5V2.5"/>"#
    DOWN r#"<path d="M4.5 6.3L8 9.8L11.5 6.3"/>"#
    LEFT r#"<path d="M9.8 4.5L6.3 8L9.8 11.5"/>"#
    RIGHT r#"<path d="M6.3 4.5L9.8 8L6.3 11.5"/>"#
    BELL r#"<path d="M4 11.5V7.3A4 4 0 0 1 12 7.3V11.5L13 12.5H3ZM6.8 14.2H9.2"/>"#
    DONE r#"<path d="M3 8.4L6.4 11.8L13 4.6"/>"#
    ARCHIVE r#"<path d="M2.5 3H13.5V6.2H2.5ZM3.5 6.2V13H12.5V6.2M6.5 9H9.5"/>"#
    RESTORE r#"<path d="M6 3.5L3 6.5L6 9.5M3 6.5H9.5A3.2 3.2 0 0 1 9.5 12.9H6"/>"#
    DOTS r#"<path d="M3.5 8H3.51M8 8H8.01M12.5 8H12.51" stroke-width="2.2"/>"#
    CLOSE r#"<path d="M4 4L12 12M12 4L4 12"/>"#
    CHANNELS r#"<path d="M2.5 4H13.5M2.5 8H13.5M2.5 12H13.5"/>"#
    DISPLAY r#"<path d="M2.5 3H13.5V13H2.5ZM9 3V13"/>"#
}

/// A line of small, muted words.
/// Much of it is written by agents, so these two and what stands in a head keep it in its bounds.
pub fn note(look: &Look, words: impl Into<String>) -> El {
    rune::text(look::plain(&words.into())).font(text::SMALL).color(look.muted)
}

pub fn body(look: &Look, words: impl Into<String>) -> El {
    rune::text(look::plain(&words.into())).font(text::BODY).color(look.text)
}

/// The height of something lower than a row. A finger needs as much as for a row.
pub fn low(look: &Look, height: f32) -> f32 {
    if look.row >= size::TOUCH { look.row } else { height }
}

/// A row that can be pressed, with the keyboard too. Add `on_press`.
pub fn pressable(look: &Look, key: impl Into<String>, says: impl Into<String>) -> El {
    row()
        .key(key.into())
        .role("button")
        .label(says.into())
        .focusable(true)
        .items_center()
        .min_h(low(look, 0.0))
        .radius(corner::ROW)
        .hover(look.hover)
        .ring_inside(look)
}

/// The heading of a part of a page.
pub fn title(look: &Look, words: &str) -> El {
    rune::text(words.to_owned()).role("heading").font(text::TITLE).color(look.text)
}

/// The small heading above a group of rows.
pub fn group(look: &Look, words: impl Into<String>) -> El {
    row().h(look.row).items_center().px(space::S).child(note(look, words))
}

/// Switches something on and off. `says` stands beside it.
pub fn switch(look: &Look, key: &str, says: &str, on: bool) -> El {
    let knob = el().size(18.0, 18.0).radius(9.0).fill(look.on_fill);
    let track = row()
        .size(42.0, 24.0)
        .shrink_by(0.0)
        .radius(12.0)
        .items_center()
        .px(3.0)
        .fill(if on { look.accent } else { look.selected })
        .children(on.then(rune::spacer))
        .child(knob)
        .motion(motion::TOUCH);
    pressable(look, key, says).role("switch").checked(on).child(track)
}

/// One of several that stand beside each other, of which one is picked.
pub fn choice<S: 'static, T: Copy + PartialEq + 'static>(
    look: &Look,
    (key, says): (&str, &str),
    options: &[(T, &str)],
    picked: T,
    pick: impl Fn(&mut S, T, &mut Tx) + Copy + 'static,
) -> El {
    let options = options.iter().enumerate().map(|(at, (value, words))| {
        let value = *value;
        let option = look::choice(look, &format!("{key}-{at}"), words, value == picked);
        option.on_press(move |s: &mut S, tx: &mut Tx| pick(s, value, tx))
    });
    look::choices(look, key, says).children(options)
}

/// A button with a picture that fits into a row.
pub fn small(look: &Look, key: &str, says: &str, glyph: &'static Icon) -> El {
    look::icon_button(look, key, says, glyph).size(low(look, size::LOW), low(look, size::LOW))
}

/// A button with a picture that shows only while the row around it has the pointer or the keyboard.
pub fn aside(look: &Look, key: &str, says: &str, glyph: &'static Icon) -> El {
    small(look, key, says, glyph).group_opacity(0.0, 1.0)
}

/// A button of a row that is in sight only while the row has the pointer or the keyboard. It keeps its place, so nothing
/// moves when it comes. A finger can't hover, so there it always is. The row needs [`El::hover_group`].
pub fn quiet(look: &Look, button: El) -> El {
    if look.row >= size::TOUCH { button } else { button.group_opacity(0.0, 1.0) }
}

/// The first sentence of `words`, and whether that is all.
pub fn first_sentence(words: &str) -> (String, bool) {
    let words = flat(words);
    let ends =
        words.char_indices().find(|(at, letter)| matches!(letter, '.' | '!' | '?') && words[at + 1..].starts_with(' '));
    match ends {
        Some((at, _)) => (words[..=at].to_owned(), false),
        None => (words, true),
    }
}

pub fn glyph(look: &Look, which: &'static Icon, side: f32) -> El {
    icon(which, side).color(look.muted).shrink_by(0.0)
}

/// How far a list is scrolled, and how much of it is in sight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scrolled {
    pub top: f32,
    pub height: f32,
}

impl Scrolled {
    pub fn of(at: rune::ScrollPos) -> Scrolled {
        Scrolled { top: at.offset[1], height: at.viewport[1] }
    }

    /// The nearest of `waits` above what is in sight, and the nearest below. Each has its key and the middle of its row.
    pub fn beyond<'a>(&self, waits: &'a [(String, f32)]) -> (Option<&'a str>, Option<&'a str>) {
        let above = waits.iter().rfind(|(_, middle)| *middle < self.top);
        let below = waits.iter().find(|(_, middle)| *middle > self.top + self.height);
        (above.map(|(key, _)| key.as_str()), below.map(|(key, _)| key.as_str()))
    }
}

/// `list`, with a mark at its edge that points to what waits for the user further up or down, and leads there.
pub fn with_edges<S: 'static>(look: &Look, name: &str, list: El, at: Option<Scrolled>, waits: &[(String, f32)]) -> El {
    let (above, below) = at.map(|at| at.beyond(waits)).unwrap_or_default();
    let mark = |to: Option<&str>, up: bool| {
        let to = to?.to_owned();
        let (key, glyph) = if up { ("above", &UP) } else { ("below", &DOWN) };
        let says = if up { "Something needs you further up" } else { "Something needs you further down" };
        let pill = row()
            .size(32.0, 20.0)
            .center()
            .radius(10.0)
            .fill(look.waits)
            .child(icon(glyph, size::SMALL_SIGN).color(look.side));
        let mark =
            pressable(look, format!("{name}-{key}"), says).help(says).h(low(look, size::LOW)).px(space::S).child(pill);
        let mark = mark.on_press(move |_: &mut S, tx: &mut Tx| tx.scroll_into_view(to.clone()));
        let (top, bottom) = if up { (Some(0.0), None) } else { (None, Some(0.0)) };
        Some(row().pin(Some(0.0), top, Some(0.0), bottom).justify_center().child(mark))
    };
    let marks = [mark(above, true), mark(below, false)];
    col().w_full().grow(1.0).min_h(0.0).child(list).children(marks.into_iter().flatten())
}

/// The number of things that wait for the user, on the corner of an icon. `unsure`: there may be more of them.
pub fn badge(look: &Look, count: usize, unsure: bool) -> El {
    let words = match (count, unsure) {
        (0, true) => "?".to_owned(),
        (10.., _) => "9+".to_owned(),
        (_, true) => format!("{count}+"),
        (_, false) => count.to_string(),
    };
    let fill = if count > 0 { look.waits } else { look.muted };
    let words = rune::text(words).font(text::BADGE).color(look.side).nowrap();
    row().min_w(20.0).h(20.0).px(space::XS).center().radius(10.0).fill(fill).border(2.0, look.side).child(words)
}

/// Without line breaks, for a place that shows only the beginning of `words`.
pub fn flat(words: &str) -> String {
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How long ago `then` was.
pub fn ago(now: Time, then: Time) -> String {
    let past = (now - then).max(0);
    match past {
        ..MINUTE => "just now".to_owned(),
        MINUTE..HOUR => format!("{} min ago", past / MINUTE),
        HOUR..DAY => format!("{} h ago", past / HOUR),
        _ if past < 2 * DAY => "yesterday".to_owned(),
        _ => format!("{} days ago", past / DAY),
    }
}

/// The time of day on the user's clock.
pub fn clock(at: Time) -> String {
    let at = LocalTime::at(at);
    format!("{:02}:{:02}", at.hour, at.minute)
}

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

/// The date, short.
pub fn date(at: Time) -> String {
    let at = LocalTime::at(at);
    format!("{} {}", &MONTHS[at.month as usize - 1][..3], at.day)
}

/// The date with the whole name of the month.
pub fn long_date(at: Time) -> String {
    let at = LocalTime::at(at);
    format!("{} {}", MONTHS[at.month as usize - 1], at.day)
}

/// The time of day, with the date in front when it isn't today.
pub fn when(now: Time, at: Time) -> String {
    if date(now) == date(at) { clock(at) } else { format!("{} {}", date(at), clock(at)) }
}

const DAYS: [&str; 7] = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"];

/// The day of a moment to come: "" for today, "tomorrow", "on Thursday" within a week, and "on Jan 5" after that.
pub fn day(now: Time, at: Time) -> String {
    let days = |at: Time| (at + Time::from(LocalTime::at(at).offset) * 1000).div_euclid(DAY);
    match days(at) - days(now) {
        ..=0 => String::new(),
        1 => "tomorrow".to_owned(),
        // 1970 began on a Thursday.
        2..=6 => format!("on {}", DAYS[days(at).rem_euclid(7) as usize]),
        _ => format!("on {}", date(at)),
    }
}

/// Such as "at 07:00" for today, or "on Thursday at 07:00".
pub fn moment(now: Time, at: Time) -> String {
    [day(now, at), format!("at {}", clock(at))].join(" ").trim_start().to_owned()
}

/// "1 task" or "3 tasks".
pub fn count(n: usize, one: &str, more: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {more}") }
}

/// Whether each word of `query` stands somewhere in `text`, in any order and case.
pub fn matches(query: &str, text: &str) -> bool {
    let text = text.to_lowercase();
    query.to_lowercase().split_whitespace().all(|word| text.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_said_in_the_largest_fitting_unit() {
        assert_eq!(ago(HOUR, HOUR + 5_000), "just now", "the server's clock may be ahead");
        assert_eq!(ago(HOUR, 0), "1 h ago");
        assert_eq!(ago(HOUR - 1, 0), "59 min ago");
        assert_eq!(ago(DAY, 0), "yesterday");
        assert_eq!(ago(2 * DAY, 0), "2 days ago");
    }

    #[test]
    fn a_report_begins_with_its_first_sentence() {
        let first = |words: &str| first_sentence(words);
        assert_eq!(first("Two draw.\nOne waits. More."), ("Two draw.".to_owned(), false));
        assert_eq!(first("Is it v1.2? Yes."), ("Is it v1.2?".to_owned(), false));
        assert_eq!(first("Only this."), ("Only this.".to_owned(), true));
        assert_eq!(first("żółw! ok"), ("żółw!".to_owned(), false));
        assert_eq!(first(""), (String::new(), true));
    }

    #[test]
    fn words_are_found_in_any_order() {
        assert!(matches("room FIRST", "The first room"));
        assert!(!matches("first door", "The first room"));
        assert!(matches("", "anything"));
    }
}
