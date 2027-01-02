//! The user shares a terminal with the agent of its conversation, which can then read it (`canvas_read` of the display's plugin).
//!
//! The plugin says what is shared. Until it has answered, the line above the terminal says that it is on its way, and never that the
//! terminal is private while the agent may be able to read it. The plugin forgets it when no window says for half a minute that it
//! is still so ([`AGAIN`]), and only the window in which the user shared it says that: after a restart every terminal is private
//! again.

use std::collections::HashMap;
use std::time::Duration;

use look::{Look, space, text};
use rune::{El, Tx, row};
use types::agents::DisplayRefusal;
use types::{Item, Ticket, Time};

use crate::canvas::{Ask, How};
use crate::{DisplayHost, term, terminals, wake_at};

/// How often the plugin is told that a terminal is still shared.
const AGAIN: Time = 10_000;
/// How long it stays shared there without that (`LEASE_MS` in `team/config/canvas/shares.ts`).
const LEASE: Time = 30_000;

const SHARE: &str = "Share with the agent";
/// What that means, under the pointer and for a screen reader. All of it is in `docs/window.md`.
const GETS: &str = "It can read all of this terminal, also passwords";
/// How wide [`SHARE`] is. "Stop sharing" is as wide, so that it is wherever that was clicked.
const WIDTH: f32 = 180.0;
/// With little room it gives some of that to the words that say that the terminal is shared.
const LEAST: f32 = 118.0;

/// The session and the terminal's id.
type Key = (String, String);

/// What the user shared in this window, or stopped sharing.
#[derive(Default)]
pub struct Sharing {
    mine: HashMap<Key, Mine>,
    /// What the plugin was told and hasn't answered, but for [`How::Keep`].
    told: HashMap<Ticket, (Key, How)>,
    /// The terminal in front on each side, and whether its button ends the sharing.
    front: Vec<Option<(String, bool)>>,
    /// When a button came on screen, moved, got another meaning or was pressed, on the window's clock.
    changed: Option<f64>,
}

struct Mine {
    /// The user shares it, or ends that.
    wants: bool,
    /// When the plugin was told last that it is still shared.
    told: Time,
    /// The plugin said that it is shared. When it no longer does, that is over.
    begun: bool,
    /// How often the agent wanted this one while another one was in use.
    wanted: u64,
    /// The plugin may still share it after it was told to stop: a start that waits for its turn there isn't stopped by that.
    doubt: bool,
    /// The plugin couldn't be told to stop. Until then it ends by itself.
    ends: Option<Time>,
    /// The connection broke before the plugin answered, and the user hasn't heard of that.
    lost: bool,
}

/// How a terminal stands, as far as this window can tell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    Private,
    /// The plugin hasn't answered yet. The agent may be able to read it.
    Begins,
    Shared,
    /// The same.
    Ends,
}

impl Sharing {
    /// The connection was lost, and with it each answer that was on its way. The plugin hears at once what still holds.
    pub fn gap(&mut self) {
        self.told.clear();
        for mine in self.mine.values_mut() {
            mine.told = Time::MIN;
            if !mine.wants || !mine.begun {
                mine.lost |= mine.wants;
                (mine.wants, mine.doubt, mine.ends) = (false, true, None);
            }
        }
    }

    fn waits(&self, key: &Key, how: How) -> bool {
        self.told.values().any(|(of, told)| of == key && *told == how)
    }
}

pub fn stands<H: DisplayHost>(s: &H, session: &str, id: &str) -> Stands {
    let shared = s.display().canvases.shared(session, id).is_some();
    match s.display().sharing.mine.get(&(session.to_owned(), id.to_owned())) {
        Some(mine) if !mine.wants => Stands::Ends,
        _ if shared => Stands::Shared,
        Some(mine) if !mine.begun => Stands::Begins,
        _ => Stands::Private,
    }
}

fn tell<H: DisplayHost>(s: &mut H, (session, id): &Key, how: How) {
    let ticket = crate::ask(s, session, Ask::Share { terminal: id.clone(), how });
    if how != How::Keep {
        s.display_mut().sharing.told.insert(ticket, ((session.clone(), id.clone()), how));
    }
}

/// The user shares the terminal.
pub fn start<H: DisplayHost>(s: &mut H, key: &Key) {
    let told = s.now();
    let mine = Mine { wants: true, told, begun: false, wanted: 0, doubt: false, ends: None, lost: false };
    s.display_mut().sharing.mine.insert(key.clone(), mine);
    tell(s, key, How::Start);
}

fn stop<H: DisplayHost>(s: &mut H, key: &Key) {
    let told = s.now();
    let sharing = &mut s.display_mut().sharing;
    let begins = sharing.waits(key, How::Start);
    let new = Mine { wants: false, told, begun: true, wanted: 0, doubt: false, ends: None, lost: false };
    let mine = sharing.mine.entry(key.clone()).or_insert(new);
    // Only one that is sent after the start is through settles it, in whatever order the answers come.
    mine.doubt = begins && !mine.begun;
    (mine.wants, mine.ends) = (false, None);
    tell(s, key, How::Stop);
}

/// The window closes.
pub fn quit<H: DisplayHost>(s: &mut H) {
    let mine: Vec<_> = s.display().sharing.mine.keys().cloned().collect();
    mine.iter().for_each(|key| stop(s, key));
}

/// The plugin answered, or couldn't be asked. `None`: this was about something else, or went well. Otherwise what the user hears,
/// if there is something.
pub fn answered<H: DisplayHost>(
    s: &mut H,
    ticket: Ticket,
    answer: Result<(), &DisplayRefusal>,
) -> Option<Option<String>> {
    let now = s.now();
    let sharing = &mut s.display_mut().sharing;
    let (key, how) = sharing.told.remove(&ticket)?;
    let Err(why) = answer else { return None };
    // An event said already how it went.
    let Some(mine) = sharing.mine.get_mut(&key) else { return Some(None) };
    let says = match why {
        DisplayRefusal::NoPlugin => "It works when you open the app from its icon.",
        DisplayRefusal::Refused(why) | DisplayRefusal::Failed(why) => why,
    };
    if how == How::Start {
        if !mine.wants || mine.begun {
            return Some(None);
        }
        let says = format!("The terminal couldn't be shared. {says}");
        if matches!(why, DisplayRefusal::Failed(_)) {
            // Only the answer may be lost.
            (mine.wants, mine.doubt) = (false, true);
        } else {
            sharing.mine.remove(&key);
        }
        return Some(Some(says));
    }
    if mine.wants {
        return Some(None);
    }
    if *why == DisplayRefusal::NoPlugin {
        // Without it no agent can read one.
        sharing.mine.remove(&key);
        return Some(None);
    }
    mine.ends = Some(now.saturating_add(LEASE));
    Some(Some(format!(
        "The agent may be able to read the terminal for half a minute more, because stopping failed. {says}"
    )))
}

/// A button can get another meaning where it stands. When the sharing ends by itself, a click on "Stop sharing" must not share it.
fn notice<H: DisplayHost>(s: &mut H) {
    let here = s.here();
    let canvas = here.as_ref().and_then(|session| s.display().canvases.get(session));
    let front = canvas.iter().flat_map(|canvas| &canvas.sides).map(|side| {
        let session = here.as_deref().unwrap_or_default();
        let terminal = match &side.front().item {
            Item::Terminal { name, id } => terminals::find(s, session, name, id.as_deref()).ok(),
            _ => None,
        };
        terminal.map(|one| (one.id.clone(), stands(s, session, &one.id) != Stands::Private))
    });
    let front = front.collect();
    if s.display().sharing.front != front {
        let clock = s.clock();
        let sharing = &mut s.display_mut().sharing;
        (sharing.front, sharing.changed) = (front, Some(clock));
    }
}

/// Runs before each frame.
pub fn poll<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    if s.store().offline.is_none() {
        let mine: Vec<Key> = s.display().sharing.mine.keys().cloned().collect();
        mine.iter().for_each(|key| follow(s, key, tx));
    }
    notice(s);
}

/// Brings together what the user wants for this terminal and what the plugin says.
fn follow<H: DisplayHost>(s: &mut H, key: &Key, tx: &mut Tx) {
    let now = s.now();
    let (session, id) = key;
    let shared = s.display().canvases.shared(session, id);
    let is_current = s.display().canvases.is_current(session);
    let runs = |talk: &types::Talk| talk.terminals.iter().any(|one| one.id == *id && one.runs);
    let runs = s.store().talk(session).is_some_and(runs);
    let sharing = &mut s.display_mut().sharing;
    let waits = sharing.waits(key, How::Start) || sharing.waits(key, How::Stop);
    let mine = sharing.mine.get_mut(key).expect("nobody else takes one out");
    if std::mem::take(&mut mine.lost) {
        s.say("The terminal couldn't be shared. The connection broke.".to_owned());
        return follow(s, key, tx);
    }
    if !mine.wants {
        if let Some(ends) = mine.ends {
            if now < ends {
                return wake_at(now, ends, tx);
            }
            sharing.mine.remove(key);
        } else if is_current && !waits && mine.doubt {
            stop(s, key);
        } else if is_current && !waits {
            // When it is still shared, another window did that.
            sharing.mine.remove(key);
        }
        return;
    }
    let Some(wanted) = shared else {
        // Somebody ended it, or it never began.
        if mine.begun || (is_current && !waits) {
            sharing.mine.remove(key);
        }
        return;
    };
    // Its program ended, or somebody ended it.
    if !runs {
        return stop(s, key);
    }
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
        tell(s, key, How::Keep);
    }
}

/// That it is shared, or on its way there or back, for the line above the terminal.
pub fn mark<H: DisplayHost>(s: &H, session: &str, id: &str) -> Option<El> {
    let look: &Look = s.look();
    let words = match stands(s, session, id) {
        Stands::Private => None,
        Stands::Begins => Some("Sharing\u{2026}"),
        Stands::Shared => Some("Shared with the agent"),
        Stands::Ends => Some("Stopping\u{2026}"),
    };
    words.map(|words| {
        let eye = rune::icon(&rune_theme_opencode::icons::EYE, look::size::SIGN).color(look.waits);
        let says = rune::text(words).font(text::SMALL).color(look.waits).truncate().shrink_by(1.0).min_w(0.0);
        // The button that ends it needs its room first.
        let mark = row().key("terminal-shared").role("status").items_center().gap(space::XS).shrink_by(1.0).min_w(0.0);
        mark.child(eye.shrink_by(0.0)).child(says)
    })
}

/// The button that shares the terminal with one click, and ends that in the same place.
pub fn button<H: DisplayHost>(s: &H, session: &str, id: &str) -> El {
    let look: &Look = s.look();
    let shared = stands(s, session, id) != Stands::Private;
    let words = if shared { "Stop sharing" } else { SHARE };
    let (session, id) = (session.to_owned(), id.to_owned());
    let button = look::button(look, "terminal-share", words).h(look.icon);
    let button = if shared { button.w(WIDTH).min_w(LEAST).shrink_by(1000.0).center() } else { button.min_w(WIDTH) };
    // The keyboard stays in the terminal, so what is typed there next presses nothing here.
    let button = button.preserve_focus_on_press(true).on_press(move |s: &mut H, _: &mut Tx| press(s, &session, &id));
    // It hears of the first place, and of each other one.
    let button = button.on_layout_tx(|s: &mut H, _, tx: &mut Tx| {
        let clock = s.clock();
        s.display_mut().sharing.changed = Some(clock);
        // Nothing is drawn differently for it.
        tx.live_only();
    });
    if shared { button } else { button.label(format!("{SHARE}. {GETS}")).help(GETS) }
}

/// Does what the button says. The second click of a double click is no answer to what the first one did, and a click right after
/// the button came under the pointer was meant for what stood there before.
fn press<H: DisplayHost>(s: &mut H, session: &str, id: &str) {
    let now = s.clock();
    if let Some(since) = &mut s.display_mut().sharing.changed {
        let stood = Duration::from_secs_f64((now - *since).max(0.0));
        if !look::motion::press_counts(since, now, stood) {
            return;
        }
    }
    s.display_mut().sharing.changed = Some(now);
    let key = (session.to_owned(), id.to_owned());
    if stands(s, session, id) == Stands::Private { start(s, &key) } else { stop(s, &key) }
}
