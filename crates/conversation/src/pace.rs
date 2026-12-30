//! How the words of an answer appear while it is written: softly, one after the other, as long as they keep up. Rune begins
//! at most one word each 5.5 ms and never catches up, so a fast model would soon write far below an empty area.

/// How late a word may begin to appear, in seconds. With [`WORD`] it is there within a third of a second.
const LATEST: f64 = 0.15;
/// How long a new word takes to appear, in seconds.
const WORD: f32 = 0.18;
/// After too much came at once, everything is shown at once for this long. Changing between the two all the time would flicker.
const CALM: f64 = 0.5;
/// Seconds between one word and the next when none waits and when [`MANY`] do, as Rune has them.
const APART: [f64; 2] = [0.02, 0.0055];
const MANY: f64 = 24.0;

/// The answer that is written now.
#[derive(Debug, Default)]
pub(crate) struct Pace {
    message: String,
    /// When the last of its words begins to appear.
    last: f64,
    /// Until when everything is shown at once.
    hurries: f64,
}

impl Pace {
    /// `text` was added to `message`.
    pub fn comes(&mut self, message: &str, text: &str, now: f64) {
        if self.message != message {
            *self = Pace { message: message.to_owned(), ..Pace::default() };
        }
        let queued = (self.last - now).max(0.0);
        let words = text.split_whitespace().count() as f64;
        let share = ((queued / APART[1] + words) / MANY).min(1.0);
        let late = queued + words * (APART[0] + (APART[1] - APART[0]) * share);
        if late > LATEST {
            (self.last, self.hurries) = (now, now + CALM);
        } else {
            self.last = now + late;
        }
    }

    /// How long each new word of `message` takes to appear, in seconds. Zero also shows at once what still waits. `None`: it
    /// isn't the answer that was written last, so nothing of it waits. `live`: it goes on.
    pub fn fade(&self, message: &str, live: bool, now: f64) -> Option<f32> {
        let is_last = self.message == message;
        match live {
            true => Some(if is_last && now < self.hurries { 0.0 } else { WORD }),
            false => is_last.then_some(0.0),
        }
    }
}
