//! Whether a button has been where it is long enough to be read. Anything that comes, goes or grows above it moves it, and a
//! click that was meant for one button must not land on another.

use std::collections::HashMap;
use std::time::Duration;

use look::motion;
use rune::{El, Tx};
use types::tracker::Content;

use crate::{ProjectsHost, steady};

/// How long it is said that a click didn't count, in seconds.
const SAYS: f64 = 3.0;

const SOON: f64 = motion::TOO_SOON.as_secs_f64();

#[derive(Default)]
pub struct Settled {
    /// When each button came to its place in the window, on the window's clock, and how long it has to stand there until a click
    /// counts. By its key.
    moved: HashMap<String, (f64, f64)>,
    /// Which button stood last for each task, by its key.
    was: HashMap<String, String>,
    /// The revision of each task, and when it got another one.
    revisions: HashMap<String, (u64, Option<f64>)>,
    /// The button under the pointer. It stays there while things above it come and go, so that it can be clicked at all.
    pointed: Option<String>,
    /// The last click that came too soon, by the note or task that it was about, and when.
    missed: Option<(String, f64)>,
}

/// Follows where `button` stands. Its key is `key`.
pub fn follow<H: ProjectsHost>(button: El, key: String) -> El {
    follows::<H>(button, key, None)
}

/// The same for one of the buttons that take each other's place in the row of the task `of`. It counts only after twice the
/// time then: "Stop" where "Start" was does the opposite.
pub fn follow_as<H: ProjectsHost>(button: El, key: String, of: &str) -> El {
    follows::<H>(button, key, Some(of.to_owned()))
}

fn follows<H: ProjectsHost>(button: El, key: String, of: Option<String>) -> El {
    let hovered = key.clone();
    let button = button.on_hover_change(move |s: &mut H, over, tx: &mut Tx| {
        let pointed = &mut s.projects_mut().settled.pointed;
        if over {
            *pointed = Some(hovered.clone());
        } else if pointed.as_ref() == Some(&hovered) {
            *pointed = None;
        }
        tx.live_only();
    });
    // It hears of the first place, and of each other one.
    button.on_layout_tx(move |s: &mut H, _, tx: &mut Tx| {
        let clock = s.clock();
        let Settled { moved, was, .. } = &mut s.projects_mut().settled;
        let other = of.as_ref().and_then(|of| was.insert(of.clone(), key.clone())).is_some_and(|was| was != key);
        moved.retain(|_, (at, needs)| clock - *at < *needs);
        // One that only moves on while it is new needs as long as before.
        let before = moved.get(&key).map(|(_, needs)| *needs);
        let needs = if other { 2.0 * SOON } else { before.unwrap_or(SOON) };
        moved.insert(key.clone(), (clock, needs));
        // Nothing is drawn differently for it.
        tx.live_only();
    })
}

/// Looks before each frame at what the tasks say. Returns whether something is drawn differently now.
pub fn poll<H: ProjectsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let clock = s.clock();
    let before = &s.projects().settled.revisions;
    let now = s.store().records.iter().filter(|record| matches!(record.content, Content::Task(_))).map(|record| {
        let since = match before.get(&record.id) {
            Some((revision, since)) if *revision == record.revision => *since,
            _ => Some(clock),
        };
        (record.id.clone(), (record.revision, since))
    });
    let now = now.collect();
    let settled = &mut s.projects_mut().settled;
    settled.revisions = now;
    if let Some(pointed) = &settled.pointed {
        tx.keep_on_screen(pointed.clone());
    }
    let Some((_, at)) = settled.missed else { return false };
    let left = at + SAYS - clock;
    if left > 0.0 {
        tx.wake_after(Duration::from_secs_f64(left));
        return false;
    }
    settled.missed = None;
    true
}

/// Whether the button with this key, which [`follow`] follows, has stood where it is for a moment.
pub fn settled<H: ProjectsHost>(s: &H, button: &str) -> bool {
    s.projects().settled.moved.get(button).is_none_or(|(at, needs)| s.clock() - at >= *needs)
}

/// Whether what the task `id` says has been there for a moment. For a button that agrees to it.
pub fn read<H: ProjectsHost>(s: &H, id: &str) -> bool {
    let since = s.projects().settled.revisions.get(id).and_then(|(_, since)| *since);
    since.is_none_or(|since| s.clock() - since >= SOON)
}

/// A click on `button`, which belongs to `of`, a note or a task, came too soon to be meant for it. It is said there. Whoever
/// clicks many times in a row doesn't get through with a later one either.
pub fn miss<H: ProjectsHost>(s: &mut H, of: &str, button: &str) {
    let clock = s.clock();
    let settled = &mut s.projects_mut().settled;
    settled.missed = Some((of.to_owned(), clock));
    let needs = settled.moved.get(button).map_or(SOON, |(_, needs)| *needs);
    settled.moved.insert(button.to_owned(), (clock, needs));
    steady::free(s, of);
}

/// What to say beside the buttons of `of` when a click on one didn't count.
pub fn missed<H: ProjectsHost>(s: &H, of: &str) -> Option<&'static str> {
    let missed = s.projects().settled.missed.as_ref();
    missed.filter(|(about, _)| about == of).map(|_| "it had just changed, click again")
}
