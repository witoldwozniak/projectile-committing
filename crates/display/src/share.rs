//! The user shares a terminal with the agent of its conversation, which can then read it (`canvas_read` of the display's plugin).
//!
//! The plugin says what is shared, and only that is shown. It forgets it when no window says for half a minute that it is still so
//! ([`AGAIN`]), and only the window in which the user shared it says that: after a restart every terminal is private again.

use std::collections::HashMap;

use look::{Look, space, text};
use rune::{El, Tx, col, row};
use types::Time;

use crate::canvas::{Ask, How};
use crate::{DisplayHost, term, wake_at};

/// How often the plugin is told that a terminal is still shared. Its `LEASE_MS` is three times as long.
const AGAIN: Time = 10_000;

/// What the user shared in this window, and what they are asked about.
#[derive(Default)]
pub struct Sharing {
    /// By the session and the terminal's id.
    mine: HashMap<(String, String), Mine>,
    /// The terminal of which the user reads what sharing it means, by its id.
    asks: Option<String>,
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
    sharing.asks = None;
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

/// The button that shares the terminal, and ends that.
pub fn button<H: DisplayHost>(s: &H, session: &str, id: &str) -> El {
    let look: &Look = s.look();
    let shared = is_shared(s, session, id);
    let words = if shared { "Stop sharing" } else { "Share with the agent" };
    let (session, id) = (session.to_owned(), id.to_owned());
    look::button(look, "terminal-share", words).h(look.icon).on_press(move |s: &mut H, _: &mut Tx| {
        if is_shared(s, &session, &id) {
            return stop(s, &session, &id);
        }
        if s.display().sharing.asks.as_ref() == Some(&id) {
            s.display_mut().sharing.asks = None;
        } else {
            ask_first(s, &id);
        }
    })
}

/// Has the user read what the agent gets.
pub fn ask_first<H: DisplayHost>(s: &mut H, id: &str) {
    s.display_mut().sharing.asks = Some(id.to_owned());
}

/// What the agent gets, before the user shares it.
pub fn question<H: DisplayHost>(s: &H, session: &str, id: &str) -> Option<El> {
    let look: &Look = s.look();
    let asks = s.display().sharing.asks.as_deref() == Some(id) && !is_shared(s, session, id);
    asks.then(|| {
        let says = "The agent of this conversation can then read what this terminal shows now, all that you can scroll \
                    back to, and what comes until you stop sharing. That can include passwords and keys. What it reads \
                    goes to its AI provider and stays in the conversation.";
        let says = rune::text(says).font(text::BODY).color(look.text).wrap().w_full();
        let no = look::button(look, "share-no", "Cancel").h(look.icon);
        let no = no.on_press(|s: &mut H, _: &mut Tx| s.display_mut().sharing.asks = None);
        let (session, id) = (session.to_owned(), id.to_owned());
        let yes = look::button(look, "share-yes", "Share").h(look.icon).fill(look.selected);
        let yes = yes.on_press(move |s: &mut H, _: &mut Tx| start(s, &session, &id));
        let answers = row().w_full().gap(space::S).child(rune::spacer()).child(no).child(yes);
        let asks = col().key("terminal-share-asks").role("alert").w_full().shrink_by(0.0);
        asks.gap(space::S).px(space::M).py(space::S).fill(look.raised).child(says).child(answers)
    })
}
