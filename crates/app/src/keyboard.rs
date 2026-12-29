//! Where the keyboard goes when what had it is gone.
//!
//! Only this decides it. Rune would hand the keyboard to whatever stands next to that, often a button, which the next
//! space presses: the view turns that off (`no_focus_rescue`). What the person does, such as opening a conversation or a
//! menu, moves the keyboard where that is done.
//!
//! In a chat it goes to what waits there, or back to where the person typed or read before they answered, or to the text
//! box. On a page without a chat, and in a dialog, nothing has it then: a space presses nothing, and Tab goes on from
//! where it was.

use std::cell::Cell;
use std::time::Duration;

use rune::{El, Key, KeyEvent, Tx};

use crate::app::{App, Page};
use crate::parts::approvals;
use crate::view::foot_key;

/// A question that moves to another chat is drawn there within so many frames.
const MOVES: u8 = 6;

#[derive(Default)]
pub struct Keyboard {
    /// Where somebody types or reads, until they do something else than answer what waits.
    place: Option<Place>,
    /// The chat that gets the keyboard when the place that it was just given back to is gone.
    given_back: Option<String>,
    /// What had the keyboard is gone, and nothing has it.
    lost: bool,
    /// What had it in the last frame, as Rune's path, and whether that is a place where one types or reads.
    last: Option<(String, bool)>,
    /// The last that they did was a click: whether that was under the messages of a chat.
    clicked: Option<bool>,
    /// They pressed a button, and it is gone. The first letter goes into the message of this chat, and nothing else does.
    waits_for_a_letter: Option<String>,
    /// So many frames the field of an answer was looked for since then.
    looked: u8,
    /// The person pressed something since the window was drawn last. When nothing has the keyboard then, they let go of it,
    /// with Escape or a click on nothing. What goes by itself goes while the window is drawn.
    acts: Cell<bool>,
    /// They wrote something since the last frame.
    writes: bool,
}

/// The place in the window where somebody types or reads, as Rune's path of what has the keyboard.
struct Place {
    path: String,
    /// They went to a card since, to answer it.
    answers: bool,
}

/// The whole `window`, in which this hears what the person does and whether anything has the keyboard.
pub fn heard(window: El) -> El {
    window
        .on_any_press(|s: &mut App, _, _, tx: &mut Tx| {
            s.keyboard.acts.set(true);
            s.keyboard.waits_for_a_letter = None;
            let in_foot = s.chats().iter().any(|chat| tx.is_hovered(&foot_key(chat)));
            s.keyboard.clicked = Some(in_foot);
        })
        .on_key_preview(|s: &mut App, pressed, _: &mut Tx| {
            s.keyboard.acts.set(true);
            s.keyboard.clicked = None;
            s.keyboard.writes |= matches!(pressed.key, Key::Text(_) | Key::Backspace | Key::Delete | Key::Enter);
            false
        })
        .on_focus_within_change(|s: &mut App, has, _: &mut Tx| {
            s.keyboard.lost = !has && !s.keyboard.acts.get();
            if has {
                s.keyboard.waits_for_a_letter = None;
            }
        })
}

impl Keyboard {
    /// The window is about to be drawn.
    pub fn draws(&self) {
        self.acts.set(false);
    }

    /// The person writes in a chat although the keyboard is on its card, so they are there now.
    pub fn writes_in_chat(&mut self) {
        self.place = None;
    }
}

/// Something in the chat of `session` on the display has the keyboard now, or nothing there. Whoever was there stays there
/// when only the thing is gone, or something lies over it.
pub fn in_chat_beside(s: &mut App, session: &str, within: bool, tx: &Tx) {
    if within {
        s.display.keyboard = Some(session.to_owned());
        return;
    }
    let gone = tx.focused_path().is_none() && !s.keyboard.acts.get();
    if s.display.keyboard.as_deref() == Some(session) && !gone && !covered(s) {
        s.display.keyboard = None;
    }
}

/// Whether a dialog, the palette or a menu lies over the window, so that nobody reads what waits, or means to press it.
pub fn covered(s: &App) -> bool {
    let menu = s.right_click.is_some() || ::conversation::covers(s) || ::projects::is_open(s);
    let dialog = s.display.state.has_dialog() || ::duel::layer(s).is_some() || crate::closing::layer(s).is_some();
    menu || dialog
}

/// Runs before each frame. In the chats `swapped` something came or went that stands in the text box's place.
/// Returns whether the keyboard goes somewhere.
pub fn poll(s: &mut App, swapped: &[String], tx: &mut Tx) -> bool {
    unseen(s, tx);
    follow(s, tx);
    hold(s, tx);
    let lost = std::mem::take(&mut s.keyboard.lost) && tx.focused_path().is_none();
    let last = s.keyboard.last.clone();
    if let Some(path) = tx.focused_path() {
        s.keyboard.last = Some((path.to_owned(), is_place(path, tx)));
    }
    if s.page != Page::Talk || covered(s) || !lost && (swapped.is_empty() || stays(swapped, tx)) {
        return false;
    }
    // Where the person is, unless a narrow window doesn't draw that chat.
    let (here, chats) = (s.talks_in().to_owned(), s.chats());
    let chat = if chats.contains(&here) { Some(here) } else { chats.into_iter().next() };
    // They let go of the keyboard, and nothing changed where they would type.
    let idle = tx.focused_path().is_none() && !lost;
    let chat = chat.filter(|chat| !idle || swapped.contains(chat));
    if let Some(chat) = chat.as_ref().filter(|_| lost && was_a_button(s, last.as_ref())) {
        s.keyboard.place = None;
        if !to_card(s, chat, tx) {
            s.keyboard.waits_for_a_letter = Some(chat.clone());
        }
        return true;
    }
    let goes = chat.is_some();
    chat.into_iter().for_each(|chat| hand_over(s, chat, tx));
    goes
}

/// Whether they pressed a button that is gone now, and `last` had the keyboard before. Whoever did may press Enter again: for a
/// question in its place, or by mistake. In the text box that would send what stands there, and nobody can take that back.
/// What is on a card gives the keyboard back to where they were.
fn was_a_button(s: &App, last: Option<&(String, bool)>) -> bool {
    match s.keyboard.clicked {
        Some(in_foot) => !in_foot,
        None => last.is_some_and(|(path, is_place)| !is_place && !::approvals::is_card(path)),
    }
}

/// The first letter after a button that is gone: they write in the chat again.
fn wakes(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let is_letter = matches!(&ev.key, Key::Text(words) if !words.trim().is_empty());
    let Some(chat) = s.keyboard.waits_for_a_letter.take_if(|_| is_letter) else { return false };
    let writes = s.writes_in(&chat) && approvals::writes_on(s, &chat, ev);
    if writes {
        to_text_box(s, &chat, tx);
    }
    writes
}

/// A key that nothing took. Of what is gone since the last look here, a word may still be on its way: it goes on in the
/// message that it was meant for.
pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.page == Page::Talk && !covered(s) && wakes(s, ev, tx) {
        return true;
    }
    if !s.keyboard.lost || s.page != Page::Talk || covered(s) {
        return false;
    }
    if let Some(place) = s.keyboard.place.as_ref().filter(|place| !place.answers)
        && ::approvals::answer_field(&place.path).is_some()
    {
        let path = place.path.clone();
        return approvals::types_words(ev) && ::approvals::write_on(s, &path, ev);
    }
    let chat = match &s.keyboard.place {
        // Of a thread that has no text box any more, too: its words are kept.
        Some(place) if !place.answers => s.text_box.state.drafts().map(|draft| draft.session.clone()).find(|chat| {
            let foot = foot_key(chat);
            !::approvals::is_card(&place.path) && place.path.split('/').any(|part| part == foot)
        }),
        _ => Some(s.talks_in().to_owned()).filter(|chat| s.writes_in(chat)),
    };
    chat.is_some_and(|chat| approvals::writes_on(s, &chat, ev))
}

/// A chat that isn't drawn gets no keyboard while something else has it. It would take it as soon as it is drawn.
fn unseen(s: &mut App, tx: &Tx) {
    if tx.focused_path().is_none() || covered(s) {
        return;
    }
    let mut chats = s.chats();
    // The person just went there from the display, and it is drawn next.
    chats.extend((!s.projects.canvas_first).then(|| s.here().to_owned()));
    let drafts = s.text_box.state.drafts().filter(|draft| draft.edit.focused && !chats.contains(&draft.session));
    let gone: Vec<String> = drafts.map(|draft| draft.session.clone()).collect();
    for chat in gone {
        s.text_box.state.draft_mut(&chat).expect("it has a draft").edit.focused = false;
    }
}

/// Agents leave alone what the person types in on the display.
fn hold(s: &mut App, tx: &mut Tx) {
    let path = tx.focused_path().map(str::to_owned);
    let writes = std::mem::take(&mut s.keyboard.writes)
        && path.as_ref().is_some_and(|path| {
            // Words that are written on a card go into the chat's message.
            is_place(path, tx) || ::approvals::is_card(path)
        });
    // Those of an answer count too, as long as the keyboard is there.
    let answers = tx.text_focused() && path.as_ref().is_some_and(|path| ::approvals::is_card(path));
    let unsent = move |s: &App, chat: &str| {
        answers || s.text_box.state.draft(chat).is_some_and(|draft| !draft.edit.text.trim().is_empty())
    };
    ::display::hold(s, path.as_deref(), writes, unsent, tx);
}

/// Whether the keyboard stays where it is although something came or went in the chats `swapped`: where one types or reads,
/// or on a card, and not on a button elsewhere.
fn stays(swapped: &[String], tx: &Tx) -> bool {
    let Some(path) = tx.focused_path() else { return false };
    let changed = swapped.iter().any(|chat| tx.focus_within(&foot_key(chat)));
    !changed && (is_place(path, tx) || ::approvals::is_card(path))
}

/// Whether somebody types in what has the keyboard, at Rune's path `path`, or reads it and goes on in it with the keys.
fn is_place(path: &str, tx: &Tx) -> bool {
    tx.text_focused() || ::display::takes_words(path) || ::pdf::leads_to_pages(path)
}

/// Gives the keyboard to what waits in `chat`, or else to where the person typed or read before they answered, or else to
/// the text box.
fn hand_over(s: &mut App, chat: String, tx: &mut Tx) {
    if to_answer(s, tx) {
        return;
    }
    if to_card(s, &chat, tx) {
        return;
    }
    match s.keyboard.place.take_if(|place| place.answers) {
        Some(Place { path, .. }) => {
            give_back(&path, tx);
            s.keyboard.given_back = Some(chat);
        }
        None => to_text_box(s, &chat, tx),
    }
}

/// The question that the person was answering in their own words may stand in another chat now. Their words went along, so
/// they go on there.
fn to_answer(s: &mut App, tx: &mut Tx) -> bool {
    let Some(place) = s.keyboard.place.as_ref().filter(|place| !place.answers) else { return false };
    let Some(field) = ::approvals::answer_field(&place.path) else { return false };
    let asks =
        |chat: &String| approvals::card(s, chat).is_some_and(|card| place.path.split('/').any(|part| part == card));
    // For a frame it counts for both chats.
    let Some(chat) = s.chats().into_iter().find(asks) else { return false };
    if s.keyboard.looked == MOVES {
        return false;
    }
    tx.focus_in(foot_key(&chat), field, false);
    tx.wake_after(Duration::from_millis(16));
    (s.keyboard.lost, s.keyboard.looked) = (true, s.keyboard.looked + 1);
    true
}

/// The text box takes the keyboard back, and a thread has none.
fn to_text_box(s: &mut App, session: &str, tx: &mut Tx) {
    let has_one = s.writes_in(session);
    if !has_one {
        tx.blur();
    }
    s.text_box.state.draft_mut(session).into_iter().for_each(|draft| draft.edit.focused = has_one);
}

/// Whoever answered goes on where they typed or read before, at the same place.
fn give_back(path: &str, tx: &mut Tx) {
    let (within, last) = path.rsplit_once('/').unwrap_or(("", path));
    // Rune writes a key like this in a path when it has a slash, such as the name of a file.
    let key = last.strip_prefix("#!").map(|key| key.replace("%2F", "/").replace("%25", "%"));
    tx.focus_in_path(within, key.unwrap_or_else(|| last.to_owned()), false);
}

/// Notes where somebody types or reads, and whether they went from there to a card.
fn follow(s: &mut App, tx: &mut Tx) {
    if let Some(chat) = s.keyboard.given_back.take()
        && tx.focused_path().is_none()
    {
        to_text_box(s, &chat, tx);
    }
    if tx.focused_path().is_some() {
        s.keyboard.looked = 0;
    }
    let Some(path) = tx.focused_path() else {
        // A quick click on an answer isn't seen on the card: all that shows is that nothing has the keyboard.
        if !s.keyboard.lost {
            s.keyboard.place.take_if(|place| !place.answers);
        }
        return;
    };
    let foot = s.chats().iter().map(|chat| foot_key(chat)).find(|foot| tx.focus_within(foot));
    let is_place = is_place(path, tx);
    let place = &mut s.keyboard.place;
    if ::approvals::is_card(path) && !is_place {
        // The text box that the card stands for is no other place, and neither is a field on the card.
        place.take_if(|place| place.path.split('/').any(|part| Some(part) == foot.as_deref()));
        place.iter_mut().for_each(|place| place.answers = true);
    } else {
        *place = is_place.then(|| Place { path: path.to_owned(), answers: false });
    }
}

/// Gives the keyboard to what waits in the chat of `session`, if something does. It goes to the card and not to a button, so
/// that a key that was meant for the text box presses nothing.
pub fn to_card(s: &mut App, session: &str, tx: &mut Tx) -> bool {
    let card = approvals::card(s, session);
    if let Some(card) = &card {
        s.text_box.state.draft_mut(session).into_iter().for_each(|draft| draft.edit.focused = false);
        // The same request can stand in both chats.
        tx.focus_in(foot_key(session), card.clone(), false);
    }
    card.is_some()
}
