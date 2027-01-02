//! The user shares a terminal with the agent of its conversation, which can then read it (`canvas_read` of the display's plugin).
//!
//! The plugin says what is shared, and only that is shown. It forgets it when no window says for half a minute that it is still so
//! ([`AGAIN`]), and only the window in which the user shared it says that: after a restart every terminal is private again.

use std::collections::HashMap;
use std::time::Duration;

use look::{Look, space, text};
use rune::{El, Tx, row};
use types::Time;

use crate::canvas::{Ask, How};
use crate::{DisplayHost, term, wake_at};

/// How often the plugin is told that a terminal is still shared. Its `LEASE_MS` is three times as long.
const AGAIN: Time = 10_000;

const SHARE: &str = "Share with the agent";
/// What that means, under the pointer and for a screen reader. All of it is in `docs/window.md`.
const GETS: &str = "It can read all of this terminal, also passwords";
/// How wide [`SHARE`] is. "Stop sharing" is as wide, so that it is wherever that was clicked.
const WIDTH: f32 = 180.0;
/// With little room it gives some of that to the words that say that the terminal is shared.
const LEAST: f32 = 118.0;

/// What the user shared in this window.
#[derive(Default)]
pub struct Sharing {
    /// By the session and the terminal's id.
    mine: HashMap<(String, String), Mine>,
    /// Those of the conversation on screen that are shared, as the button says it.
    shown: Vec<String>,
    /// When that changed, or the button was pressed, on the window's clock.
    changed: Option<f64>,
}

struct Mine {
    /// When the plugin was told last.
    told: Time,
    /// The plugin said that it is shared. When it no longer does, that is over.
    begun: bool,
    /// How often the agent wanted this one while another one was in use.
    wanted: u64,
}

impl Sharing {
    /// The connection was lost. The plugin hears at once that a terminal is still shared.
    pub fn gap(&mut self) {
        self.mine.values_mut().for_each(|mine| mine.told = Time::MIN);
    }
}

pub fn is_shared<H: DisplayHost>(s: &H, session: &str, id: &str) -> bool {
    s.display().canvases.shared(session, id).is_some()
}

fn tell<H: DisplayHost>(s: &mut H, session: &str, id: &str, how: How) {
    crate::ask(s, session, Ask::Share { terminal: id.to_owned(), how });
}

/// The user shares the terminal.
fn start<H: DisplayHost>(s: &mut H, session: &str, id: &str) {
    let mine = Mine { told: s.now(), begun: false, wanted: 0 };
    let sharing = &mut s.display_mut().sharing;
    sharing.mine.insert((session.to_owned(), id.to_owned()), mine);
    tell(s, session, id, How::Start);
}

fn stop<H: DisplayHost>(s: &mut H, session: &str, id: &str) {
    s.display_mut().sharing.mine.remove(&(session.to_owned(), id.to_owned()));
    tell(s, session, id, How::Stop);
}

/// The window closes.
pub fn quit<H: DisplayHost>(s: &mut H) {
    let mine: Vec<_> = s.display().sharing.mine.keys().cloned().collect();
    mine.iter().for_each(|(session, id)| stop(s, session, id));
}

/// Runs before each frame.
pub fn poll<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    let canvas = s.here().and_then(|session| s.display().canvases.get(&session));
    let shown: Vec<String> = canvas.iter().flat_map(|canvas| &canvas.shared).map(|one| one.terminal.clone()).collect();
    if s.display().sharing.shown != shown {
        let clock = s.clock();
        let sharing = &mut s.display_mut().sharing;
        (sharing.shown, sharing.changed) = (shown, Some(clock));
    }
    if s.store().offline.is_some() {
        return;
    }
    let now = s.now();
    let mine: Vec<_> = s.display().sharing.mine.keys().cloned().collect();
    for key in mine {
        let (session, id) = (&key.0, &key.1);
        let shared = s.display().canvases.shared(session, id);
        let runs = |talk: &types::Talk| talk.terminals.iter().any(|one| one.id == *id && one.runs);
        // Its program ended, or somebody ended it.
        if shared.is_some() && !s.store().talk(session).is_some_and(runs) {
            stop(s, session, id);
            continue;
        }
        let mine = s.display_mut().sharing.mine.get_mut(&key).expect("nobody else takes one out");
        let Some(wanted) = shared else {
            if mine.begun {
                s.display_mut().sharing.mine.remove(&key);
            }
            continue;
        };
        mine.begun = true;
        let uses = wanted > mine.wanted;
        mine.wanted = wanted;
        let due = now >= mine.told.saturating_add(AGAIN);
        if due {
            mine.told = now;
        }
        wake_at(now, mine.told + AGAIN, tx);
        if uses {
            term::uses(s, id);
        }
        if due {
            tell(s, session, id, How::Keep);
        }
    }
}

/// That it is shared, for the line above the terminal.
pub fn mark<H: DisplayHost>(s: &H, session: &str, id: &str) -> Option<El> {
    let look: &Look = s.look();
    is_shared(s, session, id).then(|| {
        let eye = rune::icon(&rune_theme_opencode::icons::EYE, look::size::SIGN).color(look.waits);
        let says = rune::text("Shared with the agent")
            .font(text::SMALL)
            .color(look.waits)
            .truncate()
            .shrink_by(1.0)
            .min_w(0.0);
        // The button that ends it needs its room first.
        let mark = row().key("terminal-shared").role("status").items_center().gap(space::XS).shrink_by(1.0).min_w(0.0);
        mark.child(eye.shrink_by(0.0)).child(says)
    })
}

/// The button that shares the terminal with one click, and ends that in the same place.
pub fn button<H: DisplayHost>(s: &H, session: &str, id: &str) -> El {
    let look: &Look = s.look();
    let shared = is_shared(s, session, id);
    let words = if shared { "Stop sharing" } else { SHARE };
    let (session, id) = (session.to_owned(), id.to_owned());
    let button = look::button(look, "terminal-share", words).h(look.icon);
    let button = if shared { button.w(WIDTH).min_w(LEAST).shrink_by(1000.0).center() } else { button.min_w(WIDTH) };
    // The keyboard stays in the terminal, so what is typed there next presses nothing here.
    let button = button.preserve_focus_on_press(true).on_press(move |s: &mut H, _: &mut Tx| press(s, &session, &id));
    if shared { button } else { button.label(format!("{SHARE}. {GETS}")).help(GETS) }
}

/// Does what the button says. The second click of a double click is no answer to what the first one did.
fn press<H: DisplayHost>(s: &mut H, session: &str, id: &str) {
    let now = s.clock();
    if let Some(since) = &mut s.display_mut().sharing.changed {
        let stood = Duration::from_secs_f64((now - *since).max(0.0));
        if !look::motion::press_counts(since, now, stood) {
            return;
        }
    }
    s.display_mut().sharing.changed = Some(now);
    if is_shared(s, session, id) { stop(s, session, id) } else { start(s, session, id) }
}
