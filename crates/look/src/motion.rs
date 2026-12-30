//! How things move, as in "How the window moves" in docs/plan.md: the springs, times and distances. No part has its own.
//!
//! Rune's springs can be caught and turned around at any moment, and clicks work while something moves. When less motion
//! is asked for, by the system or by the setting `less_motion`, Rune itself puts
//! things in their place at once or lets them fade, and holds the loops still, so a part does nothing for it.
//!
//! `cargo run -p gallery -- look/motion` shows each of them, and README.md in `crates/` says how to draw one as a row of
//! pictures.

use std::time::Duration;

use rune::{Beat, El, LoopSpec, Sequence, Spring, SpringPair, Stagger, Transition};

// What the user clicks has to be what they saw.

/// A click this soon after something appeared or moved was meant for what stood there before it.
pub const TOO_SOON: Duration = Duration::from_millis(500);

/// Whether a click or a key at `now` counts on something that has been there `since` then, which is `stood` ago. One that comes
/// too soon begins that time anew. Otherwise somebody who goes on clicking while one thing takes the place of another would
/// soon hit one that they haven't read. Any clock will do.
pub fn press_counts<T>(since: &mut T, now: T, stood: Duration) -> bool {
    let counts = stood >= TOO_SOON;
    if !counts {
        *since = now;
    }
    counts
}

// What the user touches gives way. It happens all the time, so it is short and quiet.

/// How far something shrinks while it is pressed, for `El::press_scale`.
pub const PRESSED: f32 = 0.96;
/// Hover, selection and other small changes in place.
pub const TOUCH: Spring = Spring::new(0.2, 0.0);

// Things turn into each other.

/// A card grows into its tab, a thread opens out of its message, a menu out of its button. For `El::matched_motion` on
/// two elements with the same `El::matched`.
pub const TURN: Spring = Spring::new(0.3, 0.12);
/// Something large glides to another place, such as when chat and display swap.
pub const GLIDE: Spring = Spring::new(0.38, 0.0);
/// A sent message flies from the text box to its place. For `El::matched_motion`.
pub const SEND: Spring = Spring::new(0.34, 0.1);

// Things come, grow and go.

/// A new row, a note or a menu without a button to come out of: see [`arrive`].
pub const ARRIVE: SpringPair = SpringPair::new(Spring::new(0.28, 0.0), Spring::new(0.2, 0.0));
/// How far below its place it starts.
pub const ARRIVE_FROM: f32 = 10.0;
/// A streamed answer makes room for its next words.
pub const GROW: Spring = Spring::new(0.4, 0.0);
/// A finished turn folds into its line, and a reply thread opens. For `El::animated_height_auto`.
pub const FOLD: Spring = Spring::new(0.3, 0.0);
/// The others move aside for an icon or a tab that is dragged, or close the gap.
pub const ASIDE: Spring = Spring::new(0.25, 0.0);
/// After so many seconds most of the way of [`ASIDE`] is done.
const MAKES_ROOM: f32 = 0.12;
/// Between one row and the next when several come at once: see [`delay`].
const NEXT: f32 = 0.03;
/// No row waits longer than this, however many there are.
const LAST: f32 = 0.18;

// The window shows something else.

/// Another page or conversation comes into sight: see [`comes`]. It happens often, so it is short, and it never overshoots.
pub const COME: Spring = Spring::new(0.26, 0.0);
/// How far from its place it starts. Far enough to say from which side, and no page is drawn outside of the window for it.
pub const COME_FROM: f32 = 28.0;
/// How much of it is seen at once. From nothing, the window would blink: what was there is gone by then.
const COME_SEEN: f32 = 0.35;

/// The side that something comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum From {
    Above,
    Below,
    Left,
    Right,
}

/// Lets `page` glide into its place from the side `from`, or only appear. What was there before goes at once, so clicks and
/// keys reach the new one from its first frame, and only that is drawn. It needs a key of its own.
pub fn comes(page: El, from: Option<From>) -> El {
    let (x, y) = match from {
        None => (0.0, 0.0),
        Some(From::Above) => (0.0, -COME_FROM),
        Some(From::Below) => (0.0, COME_FROM),
        Some(From::Left) => (-COME_FROM, 0.0),
        Some(From::Right) => (COME_FROM, 0.0),
    };
    let mut comes = Transition::offset(x, y).combined(Transition::opacity());
    comes.insertion.opacity = COME_SEEN;
    page.transition(at_once(comes)).enter_in_instant()
}

/// Lets something glide to its place from where it was before, `far` further down, when the window shows something else.
pub fn moves(it: El, far: f32) -> El {
    it.transition(at_once(Transition::offset(0.0, far))).enter_in_instant()
}

fn at_once(comes: Transition) -> Transition {
    Transition::asymmetric(comes, Transition::none()).springs(SpringPair::new(COME, COME))
}

// What is rare may be bigger.

/// A reaction appears: see [`pop`].
pub const POP: SpringPair = SpringPair::new(Spring::new(0.28, 0.35), Spring::new(0.18, 0.0));
/// The size it starts from.
pub const POP_FROM: f32 = 0.6;

// Agents look present. Each draws only while the agent does it, so a window in which nobody works is still.

/// The agent thinks: it breathes.
pub const THINKS: LoopSpec = LoopSpec::scale(1.8, 0.0, 0.86, 1.0);
/// The agent runs a tool: three dots in turn. Give each its place, from 0 to 2.
pub fn runs(dot: u8) -> LoopSpec {
    LoopSpec::opacity(0.9, f64::from(dot) * 0.15, 0.3, 1.0)
}
/// The agent begins to wait for the user: it nods twice and is still from then on, because it can wait for hours. For
/// `El::sequence`. A new key plays it again.
pub fn waits() -> Sequence {
    const NODS: &[Beat] = &[
        Beat::new(0.0),
        Beat::new(0.12).translate(0.0, -3.0),
        Beat::new(0.24),
        Beat::new(0.36).translate(0.0, -3.0),
        Beat::new(0.48),
    ];
    Sequence::new(NODS)
}
/// A merged change or a finished task: its mark swells and settles, once. For `El::sequence`.
pub fn celebrate() -> Sequence {
    const CHEER: &[Beat] = &[
        Beat::new(0.0).scale(0.4).opacity(0.0),
        Beat::new(0.18).scale(1.35).rotate(-0.2),
        Beat::new(0.36).scale(0.92).rotate(0.12),
        Beat::new(0.6),
    ];
    Sequence::new(CHEER)
}

/// How something new comes and goes: up from a little below, and it fades.
pub fn arrive() -> Transition {
    Transition::offset(0.0, ARRIVE_FROM).combined(Transition::opacity()).springs(ARRIVE)
}

/// The same for a row of a list that folds. What stands below glides, and would do that through the rows: so they are gone
/// at once, and come a moment later.
pub fn unfolds(row: El) -> El {
    let unfold = Transition::asymmetric(arrive(), Transition::none());
    row.transition(unfold.springs(SpringPair::new(ARRIVE.enter, Spring::NONE))).enter_delay(MAKES_ROOM)
}

/// How a reaction comes and goes.
pub fn pop() -> Transition {
    Transition::scale(POP_FROM).allow_small_scale().combined(Transition::opacity()).springs(POP)
}

/// How long the row at `index` of `count` waits before it comes, for `El::enter_delay`.
pub fn delay(index: usize, count: usize) -> f32 {
    let gap = NEXT.min(LAST / count.saturating_sub(1).max(1) as f32);
    Stagger::new(gap).delay(index, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn many_rows_come_no_later_than_a_few() {
        assert_eq!(delay(0, 1), 0.0);
        assert!((delay(1, 3) - NEXT).abs() < 1e-6);
        for count in [2, 7, 50, 1000] {
            assert!(delay(count - 1, count) <= LAST + 1e-4, "{count} rows");
        }
    }
}
