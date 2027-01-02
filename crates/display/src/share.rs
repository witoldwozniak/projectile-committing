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
    /// What the plugin was told and hasn't answered, but for [`How::Keep`]. Until it has, nothing more is done about that
    /// terminal, unless the user ends the sharing.
    told: HashMap<Ticket, (Key, How)>,
    /// The terminal in front on each side, as it was drawn last.
    front: Vec<Option<(String, Stands)>>,
    /// When a button came on screen, moved, got another meaning or was pressed, on the window's clock.
    changed: Option<f64>,
}

#[derive(Clone, Copy)]
enum Mine {
    /// The user shares it. `told`: when the plugin heard last that this is still so. `wanted`: how often the agent wanted this one
    /// while another one was in use.
    On { told: Time, wanted: u64 },
    /// The plugin was told to stop. `again`: it has to be told once more, because it may come to an earlier start after that.
    Ends { again: bool },
    /// It couldn't be told to stop, and ends the sharing by itself until then.
    Lapses { at: Time },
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

impl Stands {
    /// Whether the button ends the sharing.
    fn ends(self) -> bool {
        self != Stands::Private
    }
}

impl Sharing {
    fn waits(&self, key: &Key) -> bool {
        self.told.values().any(|(of, _)| of == key)
    }
}

/// The connection was lost, and with it each answer that was on its way. The plugin hears at once what still holds.
pub fn gap<H: DisplayHost>(s: &mut H) {
    for (key, mine) in s.display().sharing.mine.clone() {
        let next = match mine {
            Mine::On { .. } if stands(s, &key.0, &key.1) == Stands::Begins => {
                s.say("The terminal couldn't be shared. The connection broke.".to_owned());
                Mine::Ends { again: true }
            }
            Mine::On { wanted, .. } => Mine::On { told: Time::MIN, wanted },
            Mine::Ends { .. } | Mine::Lapses { .. } => Mine::Ends { again: true },
        };
        s.display_mut().sharing.mine.insert(key, next);
    }
    s.display_mut().sharing.told.clear();
}

pub fn stands<H: DisplayHost>(s: &H, session: &str, id: &str) -> Stands {
    let sharing = &s.display().sharing;
    let key = (session.to_owned(), id.to_owned());
    match sharing.mine.get(&key) {
        Some(Mine::Ends { .. } | Mine::Lapses { .. }) => Stands::Ends,
        _ if s.display().canvases.shared(session, id).is_some() => Stands::Shared,
        Some(Mine::On { .. }) if sharing.waits(&key) => Stands::Begins,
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
    s.display_mut().sharing.mine.insert(key.clone(), Mine::On { told, wanted: 0 });
    tell(s, key, How::Start);
}

fn stop<H: DisplayHost>(s: &mut H, key: &Key) {
    let sharing = &mut s.display_mut().sharing;
    // What is on its way is a start.
    let again = sharing.waits(key);
    sharing.mine.insert(key.clone(), Mine::Ends { again });
    tell(s, key, How::Stop);
}

/// The window closes. It calls this until everything is saved, and the plugin hears each thing once.
pub fn quit<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    for (key, mine) in s.display().sharing.mine.clone() {
        if let Mine::On { .. } = mine { stop(s, &key) } else { follow(s, &key, tx) }
    }
}

/// The plugin answered, or couldn't be asked. `None`: this was about something else, or went well. Otherwise what the user hears,
/// if there is something.
pub fn answered<H: DisplayHost>(
    s: &mut H,
    ticket: Ticket,
    answer: Result<(), &DisplayRefusal>,
) -> Option<Option<String>> {
    let at = s.now().saturating_add(LEASE);
    let (key, how) = s.display_mut().sharing.told.remove(&ticket)?;
    let Err(why) = answer else { return None };
    let shared = s.display().canvases.shared(&key.0, &key.1).is_some();
    let says = match why {
        DisplayRefusal::NoPlugin => "It works when you open the app from its icon.",
        DisplayRefusal::Refused(why) | DisplayRefusal::Failed(why) => why,
    };
    let mine = &mut s.display_mut().sharing.mine;
    let (next, says) = match (how, mine.get(&key)) {
        // An event said already that it is shared.
        (How::Start, Some(Mine::On { .. })) if !shared => {
            // When it failed, only the answer may be lost.
            let next = matches!(why, DisplayRefusal::Failed(_)).then_some(Mine::Ends { again: true });
            (next, Some(format!("The terminal couldn't be shared. {says}")))
        }
        // Without the plugin no agent can read one.
        (How::Stop, Some(Mine::Ends { .. })) if *why == DisplayRefusal::NoPlugin => (None, None),
        (How::Stop, Some(Mine::Ends { again: false })) => {
            let words = "The agent may be able to read the terminal for half a minute more, because stopping failed.";
            (Some(Mine::Lapses { at }), Some(format!("{words} {says}")))
        }
        _ => return Some(None),
    };
    match next {
        Some(next) => mine.insert(key, next),
        None => mine.remove(&key),
    };
    Some(says)
}

/// Returns whether the line above a terminal in front says something else now. Its button can get another meaning where it stands:
/// when the sharing ends by itself, a click on "Stop sharing" must not share it.
fn notice<H: DisplayHost>(s: &mut H) -> bool {
    let here = s.here();
    let canvas = here.as_ref().and_then(|session| s.display().canvases.get(session));
    let front = canvas.iter().flat_map(|canvas| &canvas.sides).map(|side| {
        let session = here.as_deref().unwrap_or_default();
        let terminal = match &side.front().item {
            Item::Terminal { name, id } => terminals::find(s, session, name, id.as_deref()).ok(),
            _ => None,
        };
        terminal.map(|one| (one.id.clone(), stands(s, session, &one.id)))
    });
    let front: Vec<_> = front.collect();
    let clock = s.clock();
    let sharing = &mut s.display_mut().sharing;
    let means = |side: &Option<(String, Stands)>| side.as_ref().map(|(id, stands)| (id.clone(), stands.ends()));
    if !front.iter().map(means).eq(sharing.front.iter().map(means)) {
        sharing.changed = Some(clock);
    }
    let changed = sharing.front != front;
    sharing.front = front;
    changed
}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: DisplayHost>(s: &mut H, tx: &mut Tx) -> bool {
    if s.store().offline.is_none() {
        let mine: Vec<Key> = s.display().sharing.mine.keys().cloned().collect();
        mine.iter().for_each(|key| follow(s, key, tx));
    }
    notice(s)
}

/// Brings together what the user wants for this terminal and what the plugin says.
fn follow<H: DisplayHost>(s: &mut H, key: &Key, tx: &mut Tx) {
    let now = s.now();
    let (session, id) = key;
    if s.display().sharing.waits(key) {
        return;
    }
    let shared = s.display().canvases.shared(session, id);
    let runs = |talk: &types::Talk| talk.terminals.iter().any(|one| one.id == *id && one.runs);
    let runs = s.store().talk(session).is_some_and(runs);
    let mine = &mut s.display_mut().sharing.mine;
    match (mine.get_mut(key), shared) {
        (Some(Mine::Lapses { at }), _) if now < *at => wake_at(now, *at, tx),
        (Some(Mine::Ends { again: true }), _) => stop(s, key),
        // Its program ended.
        (Some(Mine::On { .. }), Some(_)) if !runs => stop(s, key),
        (Some(Mine::On { told, wanted }), Some(wants)) => {
            let uses = wants > *wanted;
            *wanted = wants;
            let due = now >= told.saturating_add(AGAIN);
            if due {
                *told = now;
            }
            wake_at(now, *told + AGAIN, tx);
            if uses {
                term::uses(s, id);
            }
            if due {
                tell(s, key, How::Keep);
            }
        }
        // It is over. When it is still shared, another window did that.
        _ => _ = mine.remove(key),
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
    let ends = stands(s, session, id).ends();
    let words = if ends { "Stop sharing" } else { SHARE };
    let (session, id) = (session.to_owned(), id.to_owned());
    let button = look::button(look, "terminal-share", words).h(look.icon);
    let button = if ends { button.w(WIDTH).min_w(LEAST).shrink_by(1000.0).center() } else { button.min_w(WIDTH) };
    // The keyboard stays in the terminal, so what is typed there next presses nothing here.
    let button =
        button.preserve_focus_on_press(true).on_press(move |s: &mut H, _: &mut Tx| press(s, &session, &id, ends));
    // It hears of the first place, and of each other one.
    let button = button.on_layout_tx(|s: &mut H, _, tx: &mut Tx| {
        let clock = s.clock();
        s.display_mut().sharing.changed = Some(clock);
        // Nothing is drawn differently for it.
        tx.live_only();
    });
    if ends { button } else { button.label(format!("{SHARE}. {GETS}")).help(GETS) }
}

/// Does what the button said when it was drawn (`ends`), or nothing when that is over. The second click of a double
/// click is no answer to what the first one did, and a click right after the button came under the pointer was meant for what stood
/// there before.
fn press<H: DisplayHost>(s: &mut H, session: &str, id: &str, ends: bool) {
    let stands = stands(s, session, id);
    if stands.ends() != ends {
        return;
    }
    let now = s.clock();
    if let Some(since) = &mut s.display_mut().sharing.changed {
        let stood = Duration::from_secs_f64((now - *since).max(0.0));
        if !look::motion::press_counts(since, now, stood) {
            return;
        }
    }
    s.display_mut().sharing.changed = Some(now);
    let key = (session.to_owned(), id.to_owned());
    match stands {
        Stands::Private => start(s, &key),
        Stands::Begins | Stands::Shared => stop(s, &key),
        // It is on its way.
        Stands::Ends => {}
    }
}
