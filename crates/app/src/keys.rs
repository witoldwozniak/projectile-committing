//! What the window does with its keys (`host::keys`) before and after what has the keyboard.

use host::keys::{self, Shortcut, Works};
use rune::{KeyEvent, Tx};

use crate::app::App;
use crate::keyboard::{covered, goes_back};
use crate::parts::projects;

/// A key that works everywhere, also in a terminal and on a web page. Returns whether it is one and did something: where it can't, it
/// is taken from nobody.
pub fn everywhere(s: &mut App, pressed: &KeyEvent, tx: &mut Tx) -> bool {
    let path = tx.focused_path().unwrap_or_default();
    if keys::CHANNELS.is(pressed, tx) && ::display::is_editor(path) {
        // It means bold there. The browser doesn't hand it to the page yet.
        return true;
    }
    // A page would print itself with it.
    let on_page = keys::GO_TO.is(pressed, tx) && ::display::is_page(path);
    match keys::pressed(Works::Everywhere, pressed, tx) {
        Some(keys::COMMANDS) => finds(s, pressed, tx),
        None if on_page => finds(s, pressed, tx),
        Some(key) => !covered(s) && on_display(s, key, tx),
        None => false,
    }
}

/// The palette and the search open over all but a dialog.
fn finds(s: &mut App, pressed: &KeyEvent, tx: &mut Tx) -> bool {
    (!covered(s) || ::projects::is_open(s)) && ::projects::key(s, pressed, tx)
}

/// A key that nothing took. A tab that isn't on screen is not closed.
pub fn otherwise(s: &mut App, pressed: &KeyEvent, tx: &mut Tx) -> bool {
    let closes = keys::CLOSE.is(pressed, tx) && !covered(s) && projects::has_display(s);
    closes && on_display(s, keys::CLOSE, tx)
}

pub fn on_display(s: &mut App, key: Shortcut, tx: &mut Tx) -> bool {
    let path = tx.focused_path().map(str::to_owned);
    match ::display::shortcut(s, key, path.as_deref(), tx) {
        ::display::Pressed::No => return false,
        ::display::Pressed::Done => {}
        ::display::Pressed::Back(path) => goes_back(s, path.as_deref(), tx),
    }
    true
}
