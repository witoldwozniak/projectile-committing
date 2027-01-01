//! Where the keyboard goes when what had it is gone.
//!
//! Only this decides it. Rune would hand the keyboard to whatever stands next to that, often a button, which the next
//! space presses: the view turns that off (`no_focus_rescue`). What the person does, such as opening a conversation or a
//! menu, moves the keyboard where that is done.
//!
//! In a chat it goes to what waits there, or back to where the person typed or read before they answered, or to the text
//! box. On a page without a chat, and in a dialog, nothing has it then: a space presses nothing, and Tab begins
//! again. After a button that is gone, Tab goes on in what it stood in.

use std::cell::Cell;
use std::time::Duration;

use rune::{El, Key, KeyEvent, Tx};

use crate::app::{App, Page};
use crate::parts::approvals;
use crate::view::{beside_key, foot_key};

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
    /// Something else was just given the keyboard, and gets it with the next frame.
    on_its_way: bool,
    /// What had it in the last frame, as Rune's path, and whether that is a place where one types or reads.
    last: Option<(String, bool)>,
    /// The last that they did was a click: whether that was under the messages of a chat.
    clicked: Option<bool>,
    /// They wrote in the message of this chat when they clicked last.
    wrote_in: Option<String>,
    /// What they could write in on the display then.
    saw: Vec<::display::Writable>,
    /// They closed a tab from within a message. Until then, what comes to the front is there because of that.
    closed: Option<f64>,
    /// The parts of the window in which they clicked last, by their keys, the smallest one last.
    clicked_in: Vec<String>,
    /// They pressed a button, and it is gone. The first letter goes into the message of this chat, and nothing else does.
    waits_for_a_letter: Option<String>,
    /// What had the keyboard on a page without a chat is gone, a button or a field. No letter has a message to go to there.
    is_gone: bool,
    /// They wrote in this thread, which works again, so its text box is gone and nothing has the keyboard. The rest goes there, too:
    /// its chat shows what it keeps for the next time that the thread asks.
    writes_on: Option<String>,
    /// A field, a page or a terminal on the display had the keyboard and is gone. What they type on was meant for that, so it
    /// goes nowhere until they give the keyboard to something themselves.
    was_on_display: bool,
    /// The conversation that opens now is instead of a deleted one, beside which they were in something on the display. So it
    /// doesn't get the keyboard.
    pub instead: bool,
    /// The user just went to a conversation. In so many looks at where the keyboard is, it may still be where they were.
    went: u8,
    /// Nobody asked for the conversation that opens now.
    pub by_itself: bool,
    /// A letter of theirs went nowhere, so the window says so.
    told: bool,
    /// What they typed before the page was there is lost, and until then the window says so. In a field for a password nobody
    /// sees that letters are missing.
    missed: Option<f64>,
    /// They typed something before the page is there that they opened.
    too_early: bool,
    /// The line about that came or went, and isn't drawn yet.
    says_other: bool,
    /// Something that they opened is on its way to the keyboard.
    opens: bool,
    /// So many frames the field of an answer was looked for since then.
    looked: u8,
    /// The person pressed something since the window was drawn last. When nothing has the keyboard then, they let go of it,
    /// with Escape or a click on nothing. What goes by itself goes while the window is drawn.
    acts: Cell<bool>,
    /// What they typed in went away by itself, and the text box got the keyboard: when that was, or when they typed last since
    /// then.
    moved: Option<f64>,
    /// The last key was an Enter or pressed a button: what had the keyboard then, as Rune's path, and when. Empty for a
    /// menu or a dialog that is gone.
    presses: Option<(String, f64)>,
    /// Something lay over the window in the last frame. The keys that are pressed there aren't heard here.
    covered: bool,
    /// That gave the keyboard to a text box, such as the one that a menu lay over: when that was.
    pressed: Option<f64>,
    /// They look for the next button with Tab, and the last one is gone: the keys of what it stood in, the nearest one last, and
    /// whether they go backward.
    looks: Option<(Vec<String>, bool)>,
    /// What they type next has nothing to do with what stands in the message that gets it, so it begins on a line of its own.
    begins_a_line: bool,
    /// They wrote a message on a card since the last frame.
    on_card: bool,
    /// They wrote something since the last frame.
    writes: bool,
    /// The link that they went to with the keys: Rune's path of its text, and where it leads.
    link: Option<(String, String)>,
}

/// The place in the window where somebody types or reads, as Rune's path of what has the keyboard.
struct Place {
    path: String,
    /// They went to a card since, to answer it.
    answers: bool,
    /// It is a card, on which they wrote their message.
    written: bool,
}

/// Whoever stopped typing for so many seconds has seen where the cursor is.
const NOTICES: f64 = 0.5;

/// The whole `window`, in which this hears what the person does and whether anything has the keyboard.
pub fn heard(window: El) -> El {
    window
        .on_any_press(|s: &mut App, _, ev, tx: &mut Tx| {
            s.keyboard.acts.set(true);
            ::display::let_go(s);
            // What a finger does is seen by the conversation itself, because it also scrolls.
            if !ev.touch() {
                ::conversation::unmark(s);
            }
            let in_foot = s.chats().iter().any(|chat| tx.is_hovered(&foot_key(chat)));
            (s.keyboard.clicked, s.keyboard.presses, s.keyboard.looks) = (Some(in_foot), None, None);
            (s.keyboard.saw, s.keyboard.closed) = (::display::writable(s), None);
            // Also when they click through several tabs.
            let waits = s.keyboard.waits_for_a_letter.take();
            s.keyboard.wrote_in = s.keyboard.place.as_ref().and_then(message_of).or(waits);
            // What had the keyboard before says nothing about where they are now. A quick click is over before the next look.
            s.keyboard.last = None;
            s.keyboard.begins_a_line = false;
            s.keyboard.clicked_in = parts(s).into_iter().filter(|part| tx.is_hovered(part)).collect();
            (s.keyboard.moved, s.keyboard.pressed, s.keyboard.waits_for_a_letter) = (None, None, None);
            (s.keyboard.is_gone, s.keyboard.writes_on, s.keyboard.was_on_display) = (false, None, false);
            (s.keyboard.told, s.keyboard.missed) = (false, None);
        })
        .on_key_preview(|s: &mut App, pressed, tx: &mut Tx| {
            s.keyboard.acts.set(true);
            if crate::keys::everywhere(s, pressed, tx) {
                return true;
            }
            if !covered(s) && ::display::press(s, pressed, tx) {
                too_early(s, pressed);
                return true;
            }
            s.keyboard.told = false;
            (s.keyboard.clicked, s.keyboard.looks, s.keyboard.wrote_in) = (None, None, None);
            if hits_enter_again(s, pressed, tx) || hits_enter_unaware(s, pressed, tx) {
                return true;
            }
            if begins_line(s, pressed, tx) || crate::back::from_empty_box(s, pressed, tx) {
                return true;
            }
            if pressed.key == Key::Tab {
                // They leave the button on which they clicked, and with it the message before.
                s.keyboard.waits_for_a_letter = None;
                // To see where the keyboard is then, for the ring of a link.
                tx.wake_after(Duration::from_millis(16));
            }
            s.keyboard.presses =
                tx.focused_path().filter(|_| presses(pressed, tx)).map(|path| (path.to_owned(), tx.clock()));
            if approvals::types_words(pressed) {
                s.keyboard.writes = true;
                ::conversation::unmark(s);
            }
            false
        })
        .on_focus_within_change(|s: &mut App, has, _: &mut Tx| {
            s.keyboard.lost = !has && !s.keyboard.acts.get();
            if has {
                (s.keyboard.waits_for_a_letter, s.keyboard.writes_on) = (None, None);
                (s.keyboard.is_gone, s.keyboard.was_on_display, s.keyboard.told) = (false, false, false);
            }
        })
}

/// Notes which link has the keyboard. Returns whether that is another one now, or the window has something else to say.
pub fn link(s: &mut App, tx: &Tx) -> bool {
    let own = |path: &str| path.rsplit('/').next().map(key_of);
    let link = tx.focused_path().zip(tx.focused()).filter(|(path, key)| {
        // For anything else, both name the same.
        tx.focus_visible() && own(path).as_deref() != Some(key)
    });
    let link = link.map(|(path, to)| (path.to_owned(), to.to_owned()));
    let changed = s.keyboard.link != link || std::mem::take(&mut s.keyboard.says_other);
    s.keyboard.link = link;
    changed
}

impl Keyboard {
    pub fn link(&self) -> Option<(&str, &str)> {
        self.link.as_ref().map(|(path, to)| (&**path, &**to))
    }
    /// The window is about to be drawn.
    pub fn draws(&self) {
        self.acts.set(false);
    }

    /// What the window says about where the letters go. `opens_page`: a page is on its way, and gets none that come before it.
    pub fn says_nowhere(&self, opens_page: bool) -> Option<&'static str> {
        if self.missed.is_some() {
            return Some(MISSED);
        }
        let opening = "The page is still opening. What you type goes nowhere until it is there.";
        let words = match (self.was_on_display, opens_page, self.opens) {
            (false, true, _) => opening,
            // A terminal and an editor get what is typed for them once they are there.
            (false, _, true) => return None,
            _ => NOWHERE,
        };
        self.told.then_some(words)
    }

    /// Nothing took a letter that they typed.
    pub fn loses_letter(&mut self) {
        self.told = true;
    }

    /// Whether they may not have seen yet that what they typed in is gone.
    pub fn is_unaware(&self) -> bool {
        self.moved.is_some()
    }

    /// Whether they were writing over a card in the chat of `session`.
    pub fn wrote_on_card_of(&self, session: &str) -> bool {
        let here = |place: &Place| place.written && place.path.split('/').any(|part| part == foot_key(session));
        self.place.as_ref().is_some_and(here)
    }

    /// The person writes in a chat although the keyboard is on its card, so that is their place now.
    pub fn writes_in_chat(&mut self) {
        self.on_card = true;
    }
}

/// Whether the key is an Enter, or presses the button that has the keyboard.
fn presses(pressed: &KeyEvent, tx: &Tx) -> bool {
    let is_space = matches!(&pressed.key, Key::Text(words) if words == " ");
    pressed.key == Key::Enter || is_space && !tx.text_focused()
}

/// Notes that a menu, a dialog or a list is gone. A key that picked something there wasn't heard here.
fn notice_menu(s: &mut App, tx: &Tx) {
    let is_covered = covered(s) || ::text_box::is_open(&s.text_box.state);
    if std::mem::replace(&mut s.keyboard.covered, is_covered) && !is_covered {
        s.keyboard.presses = Some((String::new(), tx.clock()));
    }
}

/// Notes that a text box has the keyboard `since` then, if it got it from what they pressed.
fn notice_text_box(s: &mut App, since: Option<f64>, tx: &Tx) {
    let Some(path) = tx.focused_path().filter(|path| tx.text_focused() && !::approvals::is_card(path)) else { return };
    let in_foot = path.split('/').any(|part| part.starts_with(&foot_key("")));
    if in_foot && s.keyboard.presses.take_if(|(before, _)| before != path).is_some() {
        s.keyboard.pressed = since;
    }
}

/// They pressed something with a key, which gave the keyboard to the text box, and press Enter once more at once. It would send
/// what stands there.
fn hits_enter_again(s: &mut App, pressed: &KeyEvent, tx: &Tx) -> bool {
    // Between the first Enter and this one there may have been no look, because nothing else moved.
    notice_menu(s, tx);
    let since = s.keyboard.presses.as_ref().map(|(_, at)| *at);
    notice_text_box(s, since, tx);
    let Some(before) = s.keyboard.pressed.take() else { return false };
    let again = pressed.key == Key::Enter && tx.clock() - before < NOTICES;
    s.keyboard.pressed = again.then(|| tx.clock());
    again
}

/// Tab after a button that is gone, or a field on a page without a chat, goes on in what that stood in. Rune begins at the top
/// of the window then.
fn goes_on_from(s: &mut App, pressed: &KeyEvent, tx: &mut Tx) -> bool {
    let gone = (s.keyboard.waits_for_a_letter.is_some() || s.keyboard.is_gone) && tx.focused_path().is_none();
    if !gone || pressed.key != Key::Tab {
        return false;
    }
    let keys: Vec<String> = match &s.keyboard.last {
        Some((path, _)) => {
            let (within, _) = path.rsplit_once('/').unwrap_or_default();
            // Each field has a "value" inside, so that would lead to any other field.
            let has_key = |part: &&str| *part != "value" && (!part.starts_with('#') || part.starts_with("#!"));
            within.split('/').filter(has_key).map(key_of).collect()
        }
        None => s.keyboard.clicked_in.clone(),
    };
    // Never to what stands below the messages: the next Enter there could send a message.
    let keys = keys.into_iter().take_while(|key| !key.starts_with(&foot_key("")));
    // Backward, a chat would begin with its last button, which sends. The messages are what comes before that.
    let messages = |key: String| match s.chats().into_iter().find(|chat| key == beside_key(chat)) {
        Some(chat) => Some(::conversation::view_key(&chat)),
        None if key == ::projects::COLUMNS[0] => Some(::conversation::view_key(s.here())),
        None => Some(key).filter(|key| !["window", "columns", "chat"].contains(&&**key)),
    };
    let to_messages = pressed.mods.shift && s.page == Page::Talk;
    let keys = if to_messages { keys.filter_map(messages).collect() } else { keys.collect() };
    s.keyboard.looks = Some((keys, pressed.mods.shift));
    look_on(s, tx);
    true
}

/// The parts of the window that a click can be in, by their keys, the larger ones first.
fn parts(s: &App) -> Vec<String> {
    // Pages without a chat have a key of their own each. The window is there when nothing else is any more.
    let pages = ["window", "setup", "set-up", "accounts"].into_iter().filter(|_| s.page != Page::Talk);
    let columns = pages.chain(::projects::COLUMNS).map(str::to_owned);
    columns.chain(::display::parts(s)).collect()
}

/// Asks for the next button in the nearest thing that is still there. Whether there is one shows with the next frame.
fn look_on(s: &mut App, tx: &mut Tx) {
    let Some((mut keys, back)) = s.keyboard.looks.take() else { return };
    if tx.focused_path().is_some() {
        return;
    }
    let Some(key) = keys.pop() else { return };
    if back {
        tx.focus_previous_in(key, true)
    } else {
        tx.focus_next_in(key, true)
    }
    s.keyboard.looks = Some((keys, back));
    tx.wake_after(Duration::from_millis(16));
}

/// The key of an element, from its part of Rune's path. Rune marks one that has a slash, such as the name of a file.
fn key_of(part: &str) -> String {
    let marked = part.strip_prefix("#!").map(|key| key.replace("%2F", "/").replace("%25", "%"));
    marked.unwrap_or_else(|| part.to_owned())
}

/// They were typing something else, and may not have seen yet that it went away. An Enter that was meant for that sends no
/// message here, because a sent message can't be taken back. It makes a new line.
fn hits_enter_unaware(s: &mut App, pressed: &KeyEvent, tx: &Tx) -> bool {
    let Some(before) = s.keyboard.moved.take() else { return false };
    let moves = matches!(pressed.key, Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End);
    if moves || tx.clock() - before >= NOTICES {
        return false;
    }
    s.keyboard.moved = Some(tx.clock());
    let in_text_box = |chat: &String| tx.text_focused() && tx.focus_within(&foot_key(chat));
    let chat = match tx.focused_path() {
        Some(_) => s.chats().into_iter().find(in_text_box),
        // It is on its way there.
        None => Some(s.takes_words_for(s.talks_in()).to_owned()),
    };
    let Some(chat) = chat.filter(|_| pressed.key == Key::Enter) else { return false };
    s.text_box.state.draft_mut(&chat).is_some_and(|draft| {
        draft.edit.insert_user("\n");
        true
    })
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
    look_on(s, tx);
    notice_menu(s, tx);
    follow(s, tx);
    if s.keyboard.went > 0 {
        s.keyboard.went -= 1;
        s.keyboard.place = None;
    }
    hold(s, tx);
    if let Some(leaves) = ::display::leaves_keyboard(s) {
        stays_in_message(s, leaves);
    }
    if let Some(saw) = ::display::closed_over(s) {
        let in_message = s.keyboard.place.as_ref().and_then(message_of).is_some() && tx.text_focused();
        s.keyboard.closed = in_message.then(|| tx.clock() + ANSWERS);
        s.keyboard.saw = saw;
    }
    s.keyboard.closed.take_if(|until| tx.clock() >= *until);
    if (s.keyboard.waits_for_a_letter.is_some() || s.keyboard.closed.is_some())
        && ::display::writable(s).iter().any(|one| !s.keyboard.saw.contains(one))
    {
        // Something came to the front that may be what they type for, such as a page with its cursor in a field for a password.
        goes_nowhere(s, tx);
        (s.keyboard.waits_for_a_letter, s.keyboard.closed) = (None, None);
    }
    if ::display::is_opening(s) && !covered(s) {
        // What they opened gets it, and until then nothing else does.
        s.keyboard.opens = true;
        return false;
    }
    let lost = std::mem::take(&mut s.keyboard.lost) && tx.focused_path().is_none();
    s.keyboard.on_its_way = lost;
    let last = s.keyboard.last.clone();
    if let Some(path) = tx.focused_path() {
        s.keyboard.last = Some((path.to_owned(), is_place(path, tx)));
    }
    if s.page != Page::Talk {
        s.keyboard.is_gone |= lost && !covered(s);
        return false;
    }
    if s.keyboard.missed.take_if(|until| tx.clock() >= *until).is_some() {
        s.keyboard.says_other = true;
    }
    let opened = std::mem::take(&mut s.keyboard.opens);
    if opened && std::mem::take(&mut s.keyboard.too_early) && tx.focused_path().is_some_and(::display::is_page) {
        s.keyboard.told = false;
        s.keyboard.missed = Some(tx.clock() + SAYS);
        s.keyboard.says_other = true;
        tx.wake_after(Duration::from_secs_f64(SAYS));
    }
    // What they opened didn't take the keyboard.
    let opened_nothing = opened && tx.focused_path().is_none();
    // Whoever was in a message before the click on a button of the display goes on in that.
    let goes_on = s.keyboard.waits_for_a_letter.is_some();
    if !goes_on && (opened_nothing || lost && was_in_display(s, last.as_ref())) {
        goes_nowhere(s, tx);
    }
    if s.keyboard.was_on_display && tx.focused_path().is_none() {
        s.keyboard.on_its_way = false;
        return false;
    }
    if covered(s) || !lost && (swapped.is_empty() || stays(swapped, tx)) {
        return false;
    }
    // Where the person is, unless a narrow window doesn't draw that chat.
    // One that was deleted may still be there to say so.
    let (here, mut chats) = (s.talks_in().to_owned(), s.chats());
    chats.retain(|chat| s.text_box.state.draft(chat).is_some());
    let chat = if chats.contains(&here) { Some(here) } else { chats.into_iter().next() };
    let display = |place: &Place| !place.answers && ::projects::is_in_display(&place.path);
    let typed = s.keyboard.place.as_ref().is_some_and(display) && s.keyboard.clicked.is_none();
    if chat.is_none() && lost && typed {
        // A narrow window shows only the display, where what they typed in is gone.
        s.projects.canvas_first = false;
        surprises(s, tx);
        let here = s.here().to_owned();
        to_text_box(s, &here, tx);
        return true;
    }
    // They let go of the keyboard, and nothing changed where they would type.
    let idle = tx.focused_path().is_none() && !lost;
    let chat = chat.filter(|chat| !idle || swapped.contains(chat));
    if let Some(chat) = chat.as_ref().filter(|_| lost && was_a_button(s, last.as_ref())) {
        s.keyboard.place = None;
        // A request that stood there already has nothing to do with that button. Tab would lead to its first answer.
        if !(swapped.contains(chat) && to_card(s, chat, tx)) {
            s.keyboard.waits_for_a_letter = Some(chat.clone());
        }
        return true;
    }
    let goes = chat.is_some();
    chat.into_iter().for_each(|chat| hand_over(s, chat, tx));
    goes
}

/// Stands above the text box from the first letter that went nowhere, until something has the keyboard.
pub const NOWHERE: &str = "What you type goes nowhere. Click where you want to type.";

/// Whether they are in something on the display that isn't a chat there.
pub fn is_in_display(s: &App) -> bool {
    s.keyboard.was_on_display || was_in_display(s, s.keyboard.last.as_ref())
}

/// Whether what they type is for something on the display that is gone, also in the moment before the window noticed, or for
/// something that isn't there yet.
pub fn types_for_nobody(s: &App) -> bool {
    let keyboard = &s.keyboard;
    let just_gone = keyboard.lost && was_in_display(s, keyboard.last.as_ref());
    s.page == Page::Talk && (keyboard.was_on_display || keyboard.opens || ::display::is_opening(s) || just_gone)
}

/// Whether `last` had the keyboard and is on the display, and in no chat there. After a click that is what they clicked in.
fn was_in_display(s: &App, last: Option<&(String, bool)>) -> bool {
    match last {
        Some((path, _)) => {
            ::projects::is_in_display(path) && !path.split('/').any(|part| part.starts_with(&foot_key("")))
        }
        None => {
            let parts = &s.keyboard.clicked_in;
            s.keyboard.clicked == Some(false) && parts.iter().any(|part| part == ::projects::COLUMNS[1])
        }
    }
}

/// What they type on goes nowhere, because what they typed in on the display is gone.
pub fn goes_nowhere(s: &mut App, tx: &mut Tx) {
    tx.blur();
    // Nothing takes it by itself as soon as it is drawn again.
    ::display::unfocus(s, "");
    s.writing_mut().edit.focused = false;
    (s.keyboard.was_on_display, s.keyboard.is_gone, s.keyboard.place) = (true, true, None);
    s.keyboard.told = false;
    (s.keyboard.moved, s.keyboard.begins_a_line) = (None, false);
}

/// The user goes to a conversation, which gets the keyboard.
pub fn goes_on(s: &mut App) {
    // Where they were has nothing to do with what they type now.
    (s.keyboard.was_on_display, s.keyboard.place, s.keyboard.moved) = (false, None, None);
    (s.keyboard.went, s.keyboard.told) = (2, false);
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
    if writes && !to_card(s, &chat, tx) {
        to_text_box(s, &chat, tx);
    }
    writes
}

/// They pressed `ev` while something opens that they opened.
fn too_early(s: &mut App, ev: &KeyEvent) {
    let is_lost = approvals::types_words(ev);
    s.keyboard.told |= is_lost;
    s.keyboard.too_early |= is_lost && ::display::opens_page(s);
}

/// A key that nothing took. Of what is gone since the last look here, a word may still be on its way: it goes on in the
/// message that it was meant for.
pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if covered(s) {
        return false;
    }
    if ::display::press(s, ev, tx) {
        too_early(s, ev);
        return true;
    }
    if tx.focused_path().is_none() {
        // The window doesn't hear of it otherwise.
        (s.keyboard.presses, s.keyboard.looks) = (None, None);
    }
    if goes_on_from(s, ev, tx) {
        return true;
    }
    if s.page != Page::Talk {
        return false;
    }
    if types_for_nobody(s) && tx.focused_path().is_none() {
        let is_lost = ev.key == Key::Enter || approvals::types_words(ev);
        s.keyboard.told |= is_lost;
        return is_lost;
    }
    if wakes(s, ev, tx) {
        return true;
    }
    if let Some(thread) =
        s.keyboard.writes_on.clone().filter(|_| tx.focused_path().is_none() && approvals::types_words(ev))
    {
        return approvals::writes_on(s, &thread, ev);
    }
    if !(s.keyboard.lost || s.keyboard.on_its_way || s.keyboard.is_unaware()) {
        return false;
    }
    if let Some(place) = s.keyboard.place.as_ref().filter(|place| !place.answers)
        && ::approvals::answer_field(&place.path).is_some()
    {
        let path = place.path.clone();
        if !approvals::types_words(ev) || ::approvals::write_on(s, &path, ev) {
            return approvals::types_words(ev);
        }
        // The question is gone, and what was written before went into this message.
        let chat = s.takes_words_for(s.talks_in()).to_owned();
        return approvals::writes_on(s, &chat, ev);
    }
    let chat = match &s.keyboard.place {
        // Of a thread that has no text box any more, too: its words are kept.
        Some(place) if !place.answers => s.text_box.state.drafts().map(|draft| draft.session.clone()).find(|chat| {
            let foot = foot_key(chat);
            (place.written || !::approvals::is_card(&place.path)) && place.path.split('/').any(|part| part == foot)
        }),
        // A thread without a text box has no message, but the one above it got what was written before.
        _ if s.keyboard.is_unaware() => Some(s.takes_words_for(s.talks_in()).to_owned()),
        _ => Some(s.talks_in().to_owned()).filter(|chat| s.writes_in(chat)),
    };
    let Some(chat) = chat else { return false };
    if s.keyboard.begins_a_line && s.keyboard.is_unaware() && takes_back(ev) {
        return true;
    }
    if std::mem::take(&mut s.keyboard.begins_a_line) && matches!(ev.key, Key::Text(_)) {
        end_line(s, &chat);
    }
    approvals::writes_on(s, &chat, ev)
}

/// A text box that isn't drawn gets no keyboard while something else has it, such as one with a card in its place. It would
/// take it as soon as it is drawn.
fn unseen(s: &mut App, tx: &Tx) {
    if tx.focused_path().is_none() || covered(s) {
        return;
    }
    let mut chats = s.chats();
    // The person just went there from the display, and it is drawn next.
    chats.extend((!s.projects.canvas_first).then(|| s.here().to_owned()));
    let is_drawn = |chat: &String| chats.contains(chat) && approvals::card(s, chat).is_none();
    let drafts = s.text_box.state.drafts().filter(|draft| draft.edit.focused && !is_drawn(&draft.session));
    let gone: Vec<String> = drafts.map(|draft| draft.session.clone()).collect();
    for chat in gone {
        s.text_box.state.draft_mut(&chat).expect("it has a draft").edit.focused = false;
    }
    let path = tx.focused_path().unwrap_or_default();
    ::approvals::unfocus_answers(s, path);
    ::display::unfocus(s, path);
}

/// Agents leave alone what the person is in on the display.
fn hold(s: &mut App, tx: &mut Tx) {
    // Words that are written on a card go into the chat's message.
    let path = tx.focused_path().filter(|path| is_place(path, tx) || ::approvals::is_card(path)).map(str::to_owned);
    let writes = std::mem::take(&mut s.keyboard.writes);
    ::display::hold(s, path.as_deref(), writes, tx);
}

/// Stands there for so many seconds once the page has the keyboard.
pub const MISSED: &str = "The page is open now. What you typed before is missing.";
const SAYS: f64 = 5.0;

/// So many seconds the display may take to close a tab.
const ANSWERS: f64 = 3.0;

/// The chat in whose text box the keyboard is.
pub fn writes_to(tx: &Tx) -> Option<String> {
    let path = tx.focused_path().filter(|_| tx.text_focused())?.to_owned();
    message_of(&Place { path, answers: false, written: false })
}

/// The chat in whose message `place` is.
fn message_of(place: &Place) -> Option<String> {
    let is_message = !place.answers && !place.written && ::approvals::answer_field(&place.path).is_none();
    let mut parts = place.path.split('/').filter(|_| is_message);
    parts.find_map(|part| part.strip_prefix(&foot_key(""))).map(str::to_owned)
}

/// They looked at something else on the display, or closed it, in the middle of a message. They go on in that with the first
/// letter. An Enter before it may be for the button once more, and sends nothing.
fn stays_in_message(s: &mut App, leaves: ::display::Leaves) {
    let Some(chat) = s.keyboard.wrote_in.take() else { return };
    if s.chats().contains(&chat) && (leaves == ::display::Leaves::ToAnyChat || chat == s.here()) {
        s.keyboard.waits_for_a_letter = Some(chat);
    }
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

/// What the person types in goes away by itself, and the text box of another message gets the keyboard. A click that closed it
/// is no surprise.
pub fn surprises(s: &mut App, tx: &Tx) {
    // It can happen again before they notice, such as when the question goes first and its conversation after it.
    if (s.keyboard.place.is_some() || s.keyboard.is_unaware()) && s.keyboard.clicked.is_none() {
        s.keyboard.moved = Some(tx.clock());
        // Words for a question are in the message by then. Whoever closed the search goes on with their message.
        if let Some(place) = &s.keyboard.place {
            let answers = ::approvals::answer_field(&place.path).is_some();
            s.keyboard.begins_a_line = ::projects::is_in_display(&place.path) && !answers;
        }
    }
}

/// Whether they write in the chat of `session` on the display right now.
pub fn writes_beside(s: &App, session: &str) -> bool {
    let within = |place: &&Place| place.path.split('/').any(|part| part == beside_key(session));
    s.keyboard.place.as_ref().filter(within).is_some_and(|place| !place.answers)
}

/// The first key in a text box that got the keyboard by itself. A letter begins a line there. What takes a letter back was meant
/// for one that is gone, and changes nothing until they noticed. Returns whether the key is done with that.
fn begins_line(s: &mut App, pressed: &KeyEvent, tx: &Tx) -> bool {
    if !s.keyboard.begins_a_line {
        return false;
    }
    let in_foot = |chat: &String| tx.focus_within(&foot_key(chat));
    let chat = s.chats().into_iter().find(in_foot);
    if takes_back(pressed) && s.keyboard.is_unaware() {
        return chat.is_some();
    }
    s.keyboard.begins_a_line = false;
    if let Some(chat) = chat.filter(|_| matches!(pressed.key, Key::Text(_))) {
        end_line(s, &chat);
    }
    false
}

fn takes_back(pressed: &KeyEvent) -> bool {
    matches!(pressed.key, Key::Backspace | Key::Delete)
}

fn end_line(s: &mut App, chat: &str) {
    let Some(draft) = s.text_box.state.draft_mut(chat) else { return };
    let edit = &mut draft.edit;
    if !edit.text.is_empty() && !edit.text.ends_with('\n') {
        edit.set_caret(edit.text.len());
        edit.insert_user("\n");
    }
}

/// Gives the keyboard to what waits in `chat`, or else to where the person typed or read before they answered, or else to
/// the text box.
fn hand_over(s: &mut App, chat: String, tx: &mut Tx) {
    if to_answer(s, tx) {
        return;
    }
    // The text box of the same chat only makes way for a card and comes back, which takes nobody by surprise.
    let is_text_box = |place: &Place| {
        let here = place.path.split('/').any(|part| part == foot_key(&chat));
        here && ::approvals::answer_field(&place.path).is_none()
    };
    if s.keyboard.place.as_ref().is_some_and(|place| !place.answers && !is_text_box(place)) {
        surprises(s, tx);
    }
    if to_card(s, &chat, tx) {
        return;
    }
    if s.keyboard.place.as_ref().is_some_and(is_text_box) && !s.writes_in(&chat) {
        s.keyboard.writes_on = Some(chat.clone());
    }
    match s.keyboard.place.take_if(|place| place.answers) {
        Some(Place { path, written, .. }) => {
            let of_card = |chat: &String| path.split('/').any(|part| part == foot_key(chat));
            let there = s.chats().into_iter().find(of_card);
            // The card that they wrote on may have moved to its own chat, and another one stands in its place. What they wrote
            // is in the message under that.
            let has = there.as_ref().and_then(|chat| approvals::card(s, chat));
            let is_another = has.is_some_and(|card| !path.split('/').any(|part| key_of(part) == card));
            if let Some(chat) = there.as_ref().filter(|_| written && is_another) {
                to_card(s, chat, tx);
                return;
            }
            give_back(&path, tx);
            // Without the card that they wrote on, it is the text box of that chat.
            s.keyboard.given_back = Some(there.unwrap_or(chat));
        }
        None => to_text_box(s, &chat, tx),
    }
    // To see where the keyboard is then, also when nothing else moves.
    tx.wake_after(Duration::from_millis(16));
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
    tx.focus_in_path(within, key_of(last), false);
}

/// They leave the terminal with its key, for what had the keyboard before at Rune's path `path`, or the text box.
pub fn goes_back(s: &mut App, path: Option<&str>, tx: &mut Tx) {
    let here = s.talks_in().to_owned();
    s.projects.canvas_first = path.is_some_and(::projects::is_in_display);
    match path {
        Some(path) => {
            give_back(path, tx);
            s.keyboard.given_back = Some(here);
        }
        None => to_text_box(s, &here, tx),
    }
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
    notice_text_box(s, Some(tx.clock()), tx);
    let Some(path) = tx.focused_path() else {
        // A quick click on an answer isn't seen on the card: all that shows is that nothing has the keyboard.
        if !s.keyboard.lost {
            s.keyboard.place.take_if(|place| !place.answers);
        }
        return;
    };
    if !covered(s) {
        // A chat that was deleted doesn't say that they left it.
        s.display.keyboard.take_if(|chat| !path.split('/').any(|part| part == beside_key(chat)));
    }
    // Its chat may be gone already.
    let foot = path.split('/').find(|part| part.starts_with(&foot_key("")));
    let is_place = is_place(path, tx);
    // It was a click into this, and closed nothing.
    s.keyboard.clicked.take_if(|_| is_place);
    let written = std::mem::take(&mut s.keyboard.on_card) && !is_place;
    let place = &mut s.keyboard.place;
    if is_place || written || !::approvals::is_card(path) {
        *place = (is_place || written).then(|| Place { path: path.to_owned(), answers: false, written });
        return;
    }
    // The text box that the card stands for is no other place, and neither is a field on the card. They wrote on this one
    // before, or are on it to answer.
    let here = |place: &Place| foot.is_some_and(|foot| place.path.split('/').any(|part| part == foot));
    let on_itself = path.rsplit('/').next().is_some_and(::approvals::is_card);
    if let Some(place) =
        place.as_mut().filter(|place| here(place) && !place.written && !::approvals::is_card(&place.path))
        && on_itself
    {
        // The card came over the text box in which they were. No button on it was pressed, so their message goes on there.
        *place = Place { path: path.to_owned(), answers: false, written: true };
    }
    place.take_if(|place| here(place) && !place.written);
    place.iter_mut().filter(|place| !here(place)).for_each(|place| place.answers = true);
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
